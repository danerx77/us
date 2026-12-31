//! Ejectra — graficzny odpowiednik USB Safely Remove (Windows, Rust, egui).
//!
//! UX świadomie naśladuje oryginał, z usprawnieniami Let Go:
//! * ikona w zasobniku; klik przełącza kompaktowy panel urządzeń,
//! * zamknięcie okna chowa aplikację do zasobnika (chyba że użytkownik wyłączy opcję),
//! * jedno urządzenie = jedna pozycja (partycje grupowane), z literami, pojemnością i paskiem zajętości,
//! * przy wecie panel „Co trzyma urządzenie” pokazuje procesy (Restart Manager) i pozwala je
//!   delikatnie zamknąć (`WM_CLOSE`) albo — po wyraźnym potwierdzeniu — zakończyć,
//! * odłączone urządzenia można przywrócić jednym kliknięciem (nadal siedzą w porcie),
//! * operacje systemowe wykonuje worker w osobnym wątku (UI nigdy nie czeka na sterownik),
//! * motyw podąża za Windows (jasny/ciemny), gorący klawisz otwiera panel globalnie.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod hotkey;
mod icon;
mod tray;

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

use ejectra_core::config::{default_config_path, Config, ThemePref};
use ejectra_core::service::visible_devices;
use ejectra_core::{Device, DeviceId, DeviceKind, DeviceProvider, EjectOptions, LockOwner};
use ejectra_windows::create_provider;

type EguiResult<T> = Result<T, Box<dyn std::error::Error>>;

// ---------------------------------------------------------------------------
// Worker: cała komunikacja z systemem poza wątkiem UI
// ---------------------------------------------------------------------------

enum Command {
    Refresh,
    Eject {
        id: DeviceId,
        opts: EjectOptions,
    },
    Return(DeviceId),
    Locks(DeviceId),
    SoftClose {
        device_id: DeviceId,
        owner: LockOwner,
    },
    Terminate {
        device_id: DeviceId,
        owner: LockOwner,
    },
}

enum Message {
    Snapshot(Vec<Device>),
    Stopped(Vec<Device>),
    Locks {
        id: DeviceId,
        owners: Vec<LockOwner>,
    },
    Notice(String),
    Failed(String),
}

fn refresh(provider: &dyn DeviceProvider, config: &Config, tx: &Sender<Message>) {
    match provider.discover() {
        Ok(devices) => {
            let _ = tx.send(Message::Snapshot(visible_devices(&devices, config)));
            let _ = tx.send(Message::Stopped(provider.stopped_devices()));
        }
        Err(err) => {
            let _ = tx.send(Message::Failed(format!("Wykrywanie urządzeń: {err}")));
        }
    }
}

fn send_locks(provider: &dyn DeviceProvider, id: &DeviceId, tx: &Sender<Message>) {
    match provider.locks(id) {
        Ok(owners) => {
            let _ = tx.send(Message::Locks {
                id: id.clone(),
                owners,
            });
        }
        Err(err) => {
            let _ = tx.send(Message::Failed(format!("Inspekcja blokad: {err}")));
        }
    }
}

/// Pętla workera: komendy po żądanie + okresowy rescan (na wypadek zgubionego WM_DEVICECHANGE).
fn worker_loop(
    provider: Box<dyn DeviceProvider>,
    config: Config,
    rx: Receiver<Command>,
    tx: Sender<Message>,
) {
    use std::sync::mpsc::RecvTimeoutError;
    loop {
        let command = match rx.recv_timeout(Duration::from_secs(3)) {
            Ok(cmd) => cmd,
            Err(RecvTimeoutError::Timeout) => {
                refresh(&*provider, &config, &tx);
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        };
        match command {
            Command::Refresh => refresh(&*provider, &config, &tx),
            Command::Eject { id, opts } => match provider.eject(&id, &opts) {
                Ok(_) => {
                    let _ = tx.send(Message::Notice(
                        "Urządzenie bezpiecznie odłączone. Możesz je wyjąć.".into(),
                    ));
                    refresh(&*provider, &config, &tx);
                }
                Err(err) => {
                    let _ = tx.send(Message::Failed(format!("{err}")));
                    // Weto to normalny przepływ: od razu pokaż, kto blokuje urządzenie.
                    send_locks(&*provider, &id, &tx);
                    refresh(&*provider, &config, &tx);
                }
            },
            Command::Return(id) => match provider.return_device(&id) {
                Ok(()) => {
                    let _ = tx.send(Message::Notice("Urządzenie przywrócone do systemu.".into()));
                    refresh(&*provider, &config, &tx);
                }
                Err(err) => {
                    let _ = tx.send(Message::Failed(format!("Przywracanie urządzenia: {err}")));
                }
            },
            Command::Locks(id) => send_locks(&*provider, &id, &tx),
            Command::SoftClose { device_id, owner } => {
                match provider.close_locking_app(&owner) {
                    Ok(()) => {
                        let _ = tx.send(Message::Notice(format!(
                            "Poproszono program {} o zamknięcie (może pokazać dialog zapisu).",
                            owner.process_name
                        )));
                    }
                    Err(err) => {
                        let _ = tx.send(Message::Failed(format!(
                            "Nie udało się zamknąć {}: {err}",
                            owner.process_name
                        )));
                    }
                }
                send_locks(&*provider, &device_id, &tx);
            }
            Command::Terminate { device_id, owner } => {
                match provider.terminate_owner(&owner, true) {
                    Ok(()) => {
                        let _ = tx.send(Message::Notice(format!(
                            "Program {} został zakończony.",
                            owner.process_name
                        )));
                    }
                    Err(err) => {
                        let _ = tx.send(Message::Failed(format!(
                            "Nie udało się zakończyć {}: {err}",
                            owner.process_name
                        )));
                    }
                }
                send_locks(&*provider, &device_id, &tx);
                refresh(&*provider, &config, &tx);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Aplikacja
// ---------------------------------------------------------------------------

struct EjectraApp {
    cmd_tx: Sender<Command>,
    msg_rx: Receiver<Message>,
    config: Config,
    devices: Vec<Device>,
    stopped: Vec<Device>,
    selected: Option<DeviceId>,
    locks: HashMap<DeviceId, Vec<LockOwner>>,
    /// PID-y właścicieli, dla których użytkownik zaznaczył świadomość ryzyka (przed force-kill).
    terminate_armed: HashSet<u32>,
    status: String,
    busy: bool,
    window_visible: bool,
    _tray: Option<tray::Tray>,
    _hotkey_registration: Option<hotkey::HotkeyRegistration>,
}

impl EjectraApp {
    fn new(
        cc: &eframe::CreationContext<'_>,
        config: Config,
        cmd_tx: Sender<Command>,
        msg_rx: Receiver<Message>,
        tray_icon: Option<tray::Tray>,
    ) -> Self {
        apply_theme(&cc.egui_ctx, config.theme);
        let hotkey_registration = if config.hotkey.trim().is_empty() {
            None
        } else {
            hotkey::install(&config.hotkey)
        };
        let status = if config.hotkey.trim().is_empty() {
            "Gotowy.".to_owned()
        } else if hotkey_registration.is_some() {
            format!("Gotowy. Gorący klawisz: {}.", config.hotkey)
        } else {
            format!(
                "Gotowy (nie udało się zarejestrować klawisza {} — może być zajęty przez inną aplikację).",
                config.hotkey
            )
        };
        let app = EjectraApp {
            cmd_tx,
            msg_rx,
            config,
            devices: Vec::new(),
            stopped: Vec::new(),
            selected: None,
            locks: HashMap::new(),
            terminate_armed: HashSet::new(),
            status,
            busy: true,
            window_visible: true,
            _tray: tray_icon,
            _hotkey_registration: hotkey_registration,
        };
        let _ = app.cmd_tx.send(Command::Refresh);
        app
    }

    fn send(&mut self, cmd: Command) {
        self.busy = true;
        let _ = self.cmd_tx.send(cmd);
    }

    fn send_eject(&mut self, id: DeviceId) {
        let opts = EjectOptions {
            power_off: self.config.power_off_on_eject,
            eject_media_only: false,
            eject_entire_device: false,
        };
        self.send(Command::Eject { id, opts });
    }

    fn eject_button_label(device: &Device) -> &'static str {
        if device.kind == DeviceKind::UsbCardReader {
            "Wysuń kartę"
        } else {
            "Bezpiecznie odłącz"
        }
    }
}

impl eframe::App for EjectraApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // --- Zdarzenia spoza egui: zasobnik i gorący klawisz ---
        if tray::poll_click() {
            self.window_visible = !self.window_visible;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(self.window_visible));
        }
        if hotkey::poll_pressed() {
            self.window_visible = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            self.send(Command::Refresh);
        }

        // --- Zamknięcie okna = schowaj do zasobnika (domyślnie), nie kończ aplikacji ---
        let close_requested = ctx.input(|i| i.viewport().close_requested());
        if close_requested && self.config.minimize_to_tray {
            self.window_visible = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }

        // --- Wyniki workera ---
        while let Ok(message) = self.msg_rx.try_recv() {
            match message {
                Message::Snapshot(devices) => {
                    // Snapshot kończy też zwykłe odświeżanie (przycisk/hotkey) — inaczej
                    // spinner „busy” zostałby włączony na zawsze.
                    self.busy = false;
                    // Utrzymaj zaznaczenie, jeśli urządzenie nadal istnieje.
                    if let Some(selected) = &self.selected {
                        if !devices.iter().any(|d| &d.id == selected) {
                            self.selected = None;
                        }
                    }
                    self.devices = devices;
                }
                Message::Stopped(stopped) => self.stopped = stopped,
                Message::Locks { id, owners } => {
                    self.locks.insert(id, owners);
                    self.busy = false;
                }
                Message::Notice(text) => {
                    self.status = text;
                    self.busy = false;
                }
                Message::Failed(text) => {
                    self.status = text;
                    self.busy = false;
                }
            }
        }
        ctx.request_repaint_after(Duration::from_millis(250));

        // --- UI ---
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Ejectra");
            ui.label("Bezpieczne odłączanie USB — znajdź urządzenie, odłącz jednym kliknięciem. Blokady pokażemy z nazwy.");
            if self.busy {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(&self.status);
                });
            } else if !self.status.is_empty() {
                ui.label(&self.status);
            }

            ui.horizontal(|ui| {
                if ui.button("Odśwież").clicked() {
                    self.send(Command::Refresh);
                }
                let can_eject = self.selected.is_some() && !self.busy;
                if ui
                    .add_enabled(can_eject, egui::Button::new("Bezpiecznie odłącz zaznaczone"))
                    .clicked()
                {
                    if let Some(id) = self.selected.clone() {
                        self.send_eject(id);
                    }
                }
            });
            ui.separator();

            // Lista urządzeń (klonujemy na potrzeby borrow-checkera — lista jest mała).
            let devices = self.devices.clone();
            let stopped = self.stopped.clone();
            egui::ScrollArea::vertical().show(ui, |ui| {
                if devices.is_empty() {
                    ui.label("Brak urządzeń przenośnych.");
                    ui.label(
                        "Podłącz pamięć USB lub dysk zewnętrzny. W trybie demonstracyjnym (mock) \
                         powyższa lista pojawi się od razu.",
                    );
                }
                for device in &devices {
                    let is_selected = self.selected.as_ref() == Some(&device.id);
                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(device.kind.glyph()).size(20.0));
                            if ui
                                .selectable_label(
                                    is_selected,
                                    egui::RichText::new(&device.display_name).strong(),
                                )
                                .clicked()
                            {
                                self.selected = Some(device.id.clone());
                            }
                            ui.label(device.kind.label_pl());
                            ui.label(egui::RichText::new(device.letters_label()).strong());
                        });
                        let fs = device
                            .primary_volume()
                            .map(|v| v.filesystem.as_str())
                            .unwrap_or("?");
                        ui.label(format!(
                            "{} • {} • zajętość wolumenu głównego: {}%",
                            fs,
                            format_size(device.total_bytes()),
                            (device
                                .primary_volume()
                                .map(|v| v.used_fraction() * 100.0)
                                .unwrap_or(0.0)) as u32
                        ));
                        if let Some(volume) = device.primary_volume() {
                            if volume.total_bytes > 0 {
                                ui.add(egui::ProgressBar::new(volume.used_fraction()));
                            }
                        }
                        if is_selected {
                            ui.horizontal(|ui| {
                                let label = Self::eject_button_label(device);
                                if !self.busy
                                    && ui.button(label).clicked()
                                {
                                    let id = device.id.clone();
                                    self.send_eject(id);
                                }
                                if !self.busy
                                    && ui.button("Otwórz w Eksploratorze").clicked()
                                {
                                    if let Some(root) =
                                        device.primary_volume().and_then(|v| v.root_path())
                                    {
                                        open_in_file_manager(&root);
                                    }
                                }
                                if !self.busy && ui.button("Pokaż blokady").clicked() {
                                    let id = device.id.clone();
                                    self.send(Command::Locks(id));
                                }
                                // Podpowiedź jak w Safely Remove: ukrywanie z menu zasobnika.
                                ui.label(
                                    egui::RichText::new("(ukrywanie urządzeń: config.toml)")
                                        .weak(),
                                );
                            });
                        }
                    });
                }

                if !stopped.is_empty() {
                    ui.separator();
                    ui.strong("Zatrzymane, ale nadal w porcie — możesz przywrócić:");
                    for device in &stopped {
                        ui.horizontal(|ui| {
                            ui.label(format!(
                                "{} {} {}",
                                device.kind.glyph(),
                                device.display_name,
                                device.letters_label()
                            ));
                            if !self.busy && ui.button("Przywróć urządzenie").clicked() {
                                let id = device.id.clone();
                                self.send(Command::Return(id));
                            }
                        });
                    }
                }
            });

            // --- Panel blokad wybranego urządzenia (odpowiednik okna unlockera) ---
            if let Some(selected_id) = self.selected.clone() {
                if let Some(owners) = self.locks.get(&selected_id).cloned() {
                    ui.separator();
                    ui.strong("Co trzyma to urządzenie?");
                    if owners.is_empty() {
                        ui.label(
                            "Restart Manager nie wykrył blokujących procesów. \
                             Uwaga: pliki mapowane w pamięci i uchwyty jądrowe mogą pozostać niewidoczne.",
                        );
                    } else {
                        for owner in &owners {
                            ui.horizontal(|ui| {
                                ui.label(format!(
                                    "{} (PID {})",
                                    owner.process_name, owner.pid
                                ));
                                ui.label(egui::RichText::new(owner.source.label_pl()).weak());
                                if owner.can_close_gracefully && !self.busy {
                                    if ui.button("Zamknij delikatnie").clicked() {
                                        self.send(Command::SoftClose {
                                            device_id: selected_id.clone(),
                                            owner: owner.clone(),
                                        });
                                    }
                                }
                            });
                            if let Some(path) = &owner.path {
                                ui.label(format!("   plik: {}", path.display()));
                            }
                            // Force-kill WYŁĄCZNIE po świadomym zaznaczeniu ryzyka.
                            let mut armed = self.terminate_armed.contains(&owner.pid);
                            if ui
                                .checkbox(
                                    &mut armed,
                                    format!(
                                        "Rozumiem ryzyko: zakończenie {} może utracić niezapisane dane",
                                        owner.process_name
                                    ),
                                )
                                .changed()
                            {
                                if armed {
                                    self.terminate_armed.insert(owner.pid);
                                } else {
                                    self.terminate_armed.remove(&owner.pid);
                                }
                            }
                            if armed && !self.busy {
                                if ui.button(format!("Zakończ proces {}", owner.process_name)).clicked() {
                                    self.send(Command::Terminate {
                                        device_id: selected_id.clone(),
                                        owner: owner.clone(),
                                    });
                                }
                            }
                        }
                    }
                }
            }

            ui.separator();
            ui.horizontal(|ui| {
                ui.label(format!(
                    "Provider: {} • klawisz: {}",
                    ejectra_windows::provider_kind(),
                    if self.config.hotkey.is_empty() {
                        "wyłączony".to_owned()
                    } else {
                        self.config.hotkey.clone()
                    }
                ));
                // Zmiana motywu — zapisujemy do konfiguracji od razu.
                let mut theme = self.config.theme;
                egui::ComboBox::from_label("Motyw")
                    .selected_text(theme_label(theme))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut theme, ThemePref::System, "System (Windows)");
                        ui.selectable_value(&mut theme, ThemePref::Dark, "Ciemny");
                        ui.selectable_value(&mut theme, ThemePref::Light, "Jasny");
                    });
                if theme != self.config.theme {
                    self.config.theme = theme;
                    apply_theme(ui.ctx(), theme);
                    if let Err(err) = self.config.save(&default_config_path()) {
                        self.status = format!("Nie udało się zapisać konfiguracji: {err}");
                    }
                }
            });
        });
    }
}

fn apply_theme(ctx: &egui::Context, pref: ThemePref) {
    let dark = match pref {
        ThemePref::Dark => true,
        ThemePref::Light => false,
        ThemePref::System => ejectra_windows::system_prefers_dark(),
    };
    ctx.set_visuals(if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    });
}

fn theme_label(pref: ThemePref) -> &'static str {
    match pref {
        ThemePref::System => "System (Windows)",
        ThemePref::Dark => "Ciemny",
        ThemePref::Light => "Jasny",
    }
}

fn open_in_file_manager(path: &Path) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer.exe").arg(path).spawn();
    }
    #[cfg(not(windows))]
    {
        // Linux (demo): xdg-open; macOS wymagałoby `open` — poza zakresem demonstracji.
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }
}

fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

fn main() -> EguiResult<()> {
    let config = Config::load(&default_config_path()).unwrap_or_default();
    let provider = create_provider(&config);

    let (cmd_tx, cmd_rx) = channel::<Command>();
    let (msg_tx, msg_rx) = channel::<Message>();
    let worker_config = config.clone();
    std::thread::spawn(move || {
        worker_loop(provider, worker_config, cmd_rx, msg_tx);
    });

    // Ikona zasobnika powstaje przed pierwszą klatką i żywa jest do końca aplikacji.
    let tray_icon = tray::install();

    let (rgba, width, height) = icon::window_icon_rgba();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([440.0, 620.0])
            .with_min_inner_size([340.0, 460.0])
            .with_title("Ejectra")
            .with_icon(egui::IconData {
                rgba,
                width,
                height,
            }),
        ..Default::default()
    };

    eframe::run_native(
        "Ejectra",
        options,
        Box::new(move |cc| {
            Ok(Box::new(EjectraApp::new(
                cc,
                config,
                cmd_tx,
                msg_rx,
                tray_icon,
            )))
        }),
    )
    .map_err(|err| -> Box<dyn std::error::Error> { Box::new(err) })
}
