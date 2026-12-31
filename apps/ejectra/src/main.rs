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
use std::time::{Duration, Instant};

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
    SetShowAll(bool),
    HideDevice(String),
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
    DeviceArrived { id: DeviceId, label: String },
    Failed(String),
}

fn refresh(provider: &dyn DeviceProvider, config: &Config, tx: &Sender<Message>) -> Vec<(String, String)> {
    match provider.discover() {
        Ok(devices) => {
            let visible = visible_devices(&devices, config);
            let label_of = |d: &Device| {
                let letters = d.letters_label();
                if letters.is_empty() {
                    d.display_name.clone()
                } else {
                    format!("{} ({letters})", d.display_name)
                }
            };
            let mut found: Vec<(String, String)> =
                visible.iter().map(|d| (d.id.0.clone(), label_of(d))).collect();
            let _ = tx.send(Message::Snapshot(visible));
            let stopped = provider.stopped_devices();
            found.extend(stopped.iter().map(|d| (d.id.0.clone(), label_of(d))));
            let _ = tx.send(Message::Stopped(stopped));
            found
        }
        Err(err) => {
            let _ = tx.send(Message::Failed(format!("Wykrywanie urządzeń: {err}")));
            Vec::new()
        }
    }
}

/// Powiadamia o urządzeniach, które pojawiły się od poprzedniego przebiegu
/// (pierwszy przebieg tylko "uczy" zestaw — bez powiadomień o już podłączonych).
/// Komunikat trafia do statusu GUI oraz jako dymek/tooltip ikony zasobnika.
fn notify_new_devices(
    found: Vec<(String, String)>,
    known: &mut HashSet<String>,
    primed: &mut bool,
    tx: &Sender<Message>,
) {
    if !*primed {
        known.extend(found.into_iter().map(|(id, _)| id));
        *primed = true;
        return;
    }
    let current: HashSet<String> = found.iter().map(|(id, _)| id.clone()).collect();
    for (id, label) in &found {
        if !known.contains(id) {
            let _ = tx.send(Message::DeviceArrived {
                id: DeviceId(id.clone()),
                label: label.clone(),
            });
        }
    }
    *known = current;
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
    mut provider: Box<dyn DeviceProvider>,
    mut config: Config,
    rx: Receiver<Command>,
    tx: Sender<Message>,
) {
    use std::sync::mpsc::RecvTimeoutError;
    let mut known_device_ids: HashSet<String> = HashSet::new();
    let mut primed = false;
    loop {
        let command = match rx.recv_timeout(Duration::from_secs(3)) {
            Ok(cmd) => cmd,
            Err(RecvTimeoutError::Timeout) => {
                let found = refresh(&*provider, &config, &tx);
                notify_new_devices(found, &mut known_device_ids, &mut primed, &tx);
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        };
        match command {
            Command::SetShowAll(show_all) => {
                provider.set_show_all_storage_devices(show_all);
                let found = refresh(&*provider, &config, &tx);
                notify_new_devices(found, &mut known_device_ids, &mut primed, &tx);
            }
            Command::HideDevice(id) => {
                if !config.hidden_device_ids.iter().any(|h| h == &id) {
                    config.hidden_device_ids.push(id);
                }
                let found = refresh(&*provider, &config, &tx);
                notify_new_devices(found, &mut known_device_ids, &mut primed, &tx);
            }
            Command::Refresh => {
                let found = refresh(&*provider, &config, &tx);
                notify_new_devices(found, &mut known_device_ids, &mut primed, &tx);
            }
            Command::Eject { id, opts } => match provider.eject(&id, &opts) {
                Ok(_) => {
                    let _ = tx.send(Message::Notice(
                        "Urządzenie bezpiecznie odłączone. Możesz je wyjąć.".into(),
                    ));
                    let found = refresh(&*provider, &config, &tx);
                    notify_new_devices(found, &mut known_device_ids, &mut primed, &tx);
                }
                Err(err) => {
                    let _ = tx.send(Message::Failed(format!("{err}")));
                    // Weto to normalny przepływ: od razu pokaż, kto blokuje urządzenie.
                    send_locks(&*provider, &id, &tx);
                    let found = refresh(&*provider, &config, &tx);
                    notify_new_devices(found, &mut known_device_ids, &mut primed, &tx);
                }
            },
            Command::Return(id) => match provider.return_device(&id) {
                Ok(()) => {
                    let _ = tx.send(Message::Notice("Urządzenie przywrócone do systemu.".into()));
                    let found = refresh(&*provider, &config, &tx);
                    notify_new_devices(found, &mut known_device_ids, &mut primed, &tx);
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
                let found = refresh(&*provider, &config, &tx);
                notify_new_devices(found, &mut known_device_ids, &mut primed, &tx);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Aplikacja
// ---------------------------------------------------------------------------

/// Mały dymek nowego urządzenia (osobny viewport egui, zawsze na wierzchu).
struct Toast {
    text: String,
    device_id: Option<DeviceId>,
    expires: Instant,
}

struct EjectraApp {
    cmd_tx: Sender<Command>,
    msg_rx: Receiver<Message>,
    config: Config,
    devices: Vec<Device>,
    stopped: Vec<Device>,
    demo_preview: bool,
    preview_devices: Vec<Device>,
    selected: Option<DeviceId>,
    locks: HashMap<DeviceId, Vec<LockOwner>>,
    /// PID-y właścicieli, dla których użytkownik zaznaczył świadomość ryzyka (przed force-kill).
    terminate_armed: HashSet<u32>,
    status: String,
    toast: Option<Toast>,
    busy: bool,
    window_visible: bool,
    /// Wymuszone wyjście z aplikacji (menu zasobnika / przycisk Zakończ): X nie chowa wtedy do zasobnika.
    force_quit: bool,
    /// Czy bieżący widok to ciemny popup przy zasobniku (wymuszony ciemny motyw).
    popup_dark: bool,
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
            demo_preview: false,
            preview_devices: ejectra_core::MockProvider::new().discover().unwrap_or_default(),
            selected: None,
            locks: HashMap::new(),
            terminate_armed: HashSet::new(),
            status,
            toast: None,
            busy: true,
            window_visible: true,
            force_quit: false,
            popup_dark: false,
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

    /// Ukrywa urządzenie z listy/popupu (odpowiednik „Hide device from the tray menu”).
    fn hide_device(&mut self, id: &DeviceId) {
        if !self.config.hidden_device_ids.iter().any(|h| h == &id.0) {
            self.config.hidden_device_ids.push(id.0.clone());
        }
        if let Err(err) = self.config.save(&default_config_path()) {
            self.status = format!("Nie udało się zapisać konfiguracji: {err}");
        }
        self.selected = None;
        self.send(Command::HideDevice(id.0.clone()));
    }
}

impl eframe::App for EjectraApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // --- Zdarzenia spoza egui: zasobnik i gorący klawisz ---
        // Akcje zasobnika wykonują handlery w tray.rs bezpośrednio na kontekście egui;
        // tutaj tylko odbieramy flagi: odświeżenie z menu i wymuszone wyjście.
        if tray::force_quit_requested() {
            self.force_quit = true;
        }
        if tray::take_refresh_requested() {
            self.window_visible = true;
            tray::set_window_visible(true);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            self.send(Command::Refresh);
        }
        // Popup przy zasobniku zawsze ciemny (jak Safely Remove/Zentimo), niezależnie
        // od motywu głównego okna; po ukryciu wracamy do motywu z konfiguracji.
        if tray::popup_mode() && !self.popup_dark {
            ctx.set_visuals(egui::Visuals::dark());
            self.popup_dark = true;
        } else if !tray::popup_mode() && self.popup_dark {
            apply_theme(ctx, self.config.theme);
            self.popup_dark = false;
        }
        if hotkey::poll_pressed() {
            self.window_visible = true;
            tray::set_window_visible(true);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            self.send(Command::Refresh);
        }

        // --- Zamknięcie okna = schowaj do zasobnika (domyślnie), nie kończ aplikacji.
        // Wyjątki: wymuszone wyjście (force_quit) oraz brak ikony zasobnika — wtedy X
        // zamyka aplikację normalnie, zamiast chować ją w miejsce bez powrotu. ---
        let close_requested = ctx.input(|i| i.viewport().close_requested());
        if close_requested
            && self.config.minimize_to_tray
            && self._tray.is_some()
            && !self.force_quit
            && !tray::force_quit_requested()
        {
            self.window_visible = false;
            tray::set_window_visible(false);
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
                Message::DeviceArrived { id, label } => {
                    let text = format!(
                        "Wykryto urządzenie: {label} — bezpieczne odłączenie dostępne w panelu."
                    );
                    self.status = text.clone();
                    self.busy = false;
                    if let Some(tray) = &self._tray {
                        tray.set_tooltip(&text);
                    }
                    self.toast = Some(Toast {
                        text: format!("Można bezpiecznie odłączyć:\n{label}"),
                        device_id: Some(id),
                        expires: Instant::now() + Duration::from_secs(10),
                    });
                }
                Message::Notice(text) => {
                    self.status = text.clone();
                    self.busy = false;
                    // Dymek przy ikonie zasobnika (m.in. powiadomienie o nowym urządzeniu USB).
                    if let Some(tray) = &self._tray {
                        tray.set_tooltip(&text);
                    }
                }
                Message::Failed(text) => {
                    self.status = text;
                    self.busy = false;
                }
            }
        }
        ctx.request_repaint_after(Duration::from_millis(250));

        // --- UI: nagłówek + akcje na górze, karty urządzeń w środku, stopka na dole ---
        let selected_id = self.selected.clone();
        let locks_for_selected = selected_id
            .as_ref()
            .and_then(|id| self.locks.get(id).cloned());
        let selected_is_reader = selected_id
            .as_ref()
            .and_then(|id| self.devices.iter().find(|d| &d.id == id))
            .map(|d| d.kind == DeviceKind::UsbCardReader)
            .unwrap_or(false);
        // Własne ramki paneli muszą brać kolor z motywu — goły Frame::new() jest
        // przezroczysty i pasek przebijał ciemnym tłem okna (ciemne na jasnym motywie).
        let panel_fill = ctx.style().visuals.panel_fill;

        // Stopka: provider, gorący klawisz i wybór motywu (etykieta PRZED listą rozwijaną).
        egui::TopBottomPanel::bottom("footer")
            .frame(egui::Frame::new().fill(panel_fill).inner_margin(egui::Margin::symmetric(12, 6)))
            .show(ctx, |ui| {
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "Provider: {}  •  Klawisz: {}  •  Zasobnik: {}",
                            ejectra_windows::provider_kind(),
                            if self.config.hotkey.is_empty() {
                                "wyłączony".to_owned()
                            } else {
                                self.config.hotkey.clone()
                            },
                            if self._tray.is_some() {
                                "aktywny"
                            } else {
                                "niedostępny"
                            }
                        ))
                        .weak()
                        .small(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let mut theme = self.config.theme;
                        egui::ComboBox::from_id_salt("theme")
                            .selected_text(theme_label(theme))
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut theme, ThemePref::System, "System (Windows)");
                                ui.selectable_value(&mut theme, ThemePref::Dark, "Ciemny");
                                ui.selectable_value(&mut theme, ThemePref::Light, "Jasny");
                            });
                        ui.label(egui::RichText::new("Motyw:").small());
                        if ui.button("Zakończ").clicked() {
                            self.force_quit = true;
                            self.window_visible = true;
                            tray::set_window_visible(true);
                            ui.ctx()
                                .send_viewport_cmd(egui::ViewportCommand::Visible(true));
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        if theme != self.config.theme {
                            self.config.theme = theme;
                            apply_theme(ui.ctx(), theme);
                            if let Err(err) = self.config.save(&default_config_path()) {
                                self.status = format!("Nie udało się zapisać konfiguracji: {err}");
                            }
                        }
                    });
                });
            });
        // --- Panel blokad wybranego urządzenia (odpowiednik okna unlockera) ---
        if let (Some(sel_id), Some(owners)) = (selected_id.clone(), locks_for_selected) {
            egui::TopBottomPanel::bottom("locks")
                .frame(
                    egui::Frame::new().fill(panel_fill).inner_margin(egui::Margin::same(12)),
                )
                .show(ctx, |ui| {
                    ui.strong("Co trzyma to urządzenie?");
                    if owners.is_empty() {
                        ui.label(
                            "Restart Manager nie wykrył blokujących procesów. \
                             Uwaga: pliki mapowane w pamięci i uchwyty jądrowe mogą pozostać niewidoczne.",
                        );
                    } else {
                        egui::ScrollArea::vertical()
                            .max_height(180.0)
                            .show(ui, |ui| {
                                for owner in &owners {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "{} (PID {})",
                                                owner.process_name, owner.pid
                                            ))
                                            .strong(),
                                        );
                                        ui.label(
                                            egui::RichText::new(owner.source.label_pl()).weak(),
                                        );
                                        if owner.can_close_gracefully && !self.busy && !self.demo_preview {
                                            if ui.button("Zamknij delikatnie").clicked() {
                                                self.send(Command::SoftClose {
                                                    device_id: sel_id.clone(),
                                                    owner: owner.clone(),
                                                });
                                            }
                                        }
                                    });
                                    if let Some(path) = &owner.path {
                                        ui.label(
                                            egui::RichText::new(format!("plik: {}", path.display()))
                                                .weak()
                                                .small(),
                                        );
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
                                    if armed && !self.busy && !self.demo_preview {
                                        if ui
                                            .add(colored_button(
                                                &format!("Zakończ proces {}", owner.process_name),
                                                egui::Color32::from_rgb(180, 40, 40),
                                                true,
                                            ))
                                            .clicked()
                                        {
                                            self.send(Command::Terminate {
                                                device_id: sel_id.clone(),
                                                owner: owner.clone(),
                                            });
                                        }
                                    }
                                    ui.separator();
                                }
                            });
                    }
                });
        }

        // --- Nagłówek: ikona + tytuł, pasek akcji i linia statusu ---
        egui::TopBottomPanel::top("header")
            .frame(egui::Frame::new().fill(panel_fill).inner_margin(egui::Margin::symmetric(12, 10)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    drive_icon(ui, DeviceKind::UsbDisk, 40.0, true);
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new("Ejectra").size(19.0).strong());
                        ui.label(
                            egui::RichText::new("Bezpieczne odłączanie napędów USB")
                                .weak()
                                .small(),
                        );
                    });
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Odśwież").clicked() {
                        self.send(Command::Refresh);
                    }
                    let can_eject =
                        self.selected.is_some() && !self.busy && !self.demo_preview;
                    let label = if selected_is_reader {
                        "Wysuń kartę"
                    } else {
                        "Bezpiecznie odłącz"
                    };
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add_enabled(can_eject, primary_button(label, can_eject)).clicked() {
                            if let Some(id) = self.selected.clone() {
                                self.send_eject(id);
                            }
                        }
                    });
                });
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    if self.busy {
                        ui.spinner();
                    }
                    ui.label(egui::RichText::new(&self.status).weak().small());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let mut show_all = self.config.show_all_storage_devices;
                        let response = ui
                            .checkbox(&mut show_all, "Wszystkie dyski")
                            .on_hover_text(
                                "Pokaż także dyski stacjonarne (SATA/NVMe) i dyski fizyczne \
                                 bez litery — odpowiednik Display all storage devices z Safely Remove.",
                            );
                        if response.changed() {
                            self.config.show_all_storage_devices = show_all;
                            if let Err(err) = self.config.save(&default_config_path()) {
                                self.status =
                                    format!("Nie udało się zapisać konfiguracji: {err}");
                            }
                            self.send(Command::SetShowAll(show_all));
                            self.send(Command::Refresh);
                        }
                    });
                });
            });

        // --- Lista urządzeń: karty jak w menu Safely Remove ---
        egui::CentralPanel::default().show(ctx, |ui| {
            // Klonujemy na potrzeby borrow-checkera — lista jest mała.
            let devices = if self.demo_preview {
                self.preview_devices.clone()
            } else {
                self.devices.clone()
            };
            let stopped = self.stopped.clone();
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                ui.add_space(4.0);

                if self.demo_preview {
                    egui::Frame::new()
                        .fill(ui.visuals().faint_bg_color)
                        .corner_radius(egui::CornerRadius::same(8))
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(
                                        "Podgląd demonstracyjny (mock) — przyciski akcji są wyłączone.",
                                    )
                                    .small(),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.button("Pokaż prawdziwe urządzenia").clicked() {
                                            self.demo_preview = false;
                                            self.selected = None;
                                        }
                                    },
                                );
                            });
                        });
                }

                if devices.is_empty() && !self.demo_preview {
                    ui.vertical_centered(|ui| {
                        ui.add_space(30.0);
                        drive_icon(ui, DeviceKind::Unknown, 72.0, false);
                        ui.add_space(12.0);
                        ui.label(
                            egui::RichText::new("Brak podłączonych napędów")
                                .size(17.0)
                                .strong(),
                        );
                        ui.add_space(4.0);
                        ui.label("Podłącz pamięć USB, kartę pamięci albo dysk zewnętrzny.");
                        ui.label(
                            egui::RichText::new(
                                "Urządzenie pojawi się tutaj automatycznie po podłączeniu.",
                            )
                            .weak(),
                        );
                        ui.add_space(10.0);
                        if ui.button("Pokaż podgląd demonstracyjny").clicked() {
                            self.demo_preview = true;
                        }
                    });
                }

                for device in &devices {
                    let is_selected = self.selected.as_ref() == Some(&device.id);
                    let fill = if is_selected {
                        ui.visuals().selection.bg_fill
                    } else {
                        ui.visuals().faint_bg_color
                    };
                    let card = egui::Frame::new()
                        .fill(fill)
                        .corner_radius(egui::CornerRadius::same(8))
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                drive_icon(ui, device.kind, 38.0, device.media_present);
                                ui.vertical(|ui| {
                                    if ui
                                        .selectable_label(
                                            is_selected,
                                            egui::RichText::new(&device.display_name)
                                                .strong()
                                                .size(15.0),
                                        )
                                        .clicked()
                                    {
                                        self.selected = Some(device.id.clone());
                                    }
                                    let letters = device.letters_label();
                                    let vol_label = device
                                        .primary_volume()
                                        .map(|v| v.label.trim())
                                        .filter(|l| !l.is_empty())
                                        .unwrap_or_default();
                                    let has_letters = !letters.is_empty();
                                    let has_vol_label = !vol_label.is_empty();
                                    ui.horizontal(|ui| {
                                        if has_letters {
                                            ui.label(egui::RichText::new(letters).strong());
                                        }
                                        if has_vol_label {
                                            ui.label(
                                                egui::RichText::new(format!("[{vol_label}]"))
                                                    .weak(),
                                            );
                                        }
                                        if !has_letters && !has_vol_label {
                                            ui.label(
                                                egui::RichText::new(device.kind.label_pl())
                                                    .weak()
                                                    .small(),
                                            );
                                        }
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if device.total_bytes() > 0 {
                                                    ui.label(
                                                        egui::RichText::new(format_size(
                                                            device.total_bytes(),
                                                        ))
                                                        .weak(),
                                                    );
                                                }
                                            },
                                        );
                                    });
                                    if !device.media_present {
                                        ui.label(
                                            egui::RichText::new("Brak nośnika w czytniku")
                                                .small()
                                                .color(egui::Color32::from_rgb(200, 90, 40)),
                                        );
                                    }
                                });
                            });
                            // Wiersze wolumenów (tylko przy wielu partycjach — pojedynczy
                            // wolumen opisują już litera/etykieta/rozmiar powyżej).
                            if device.volumes.len() > 1 {
                            for volume in &device.volumes {
                                let place = volume
                                    .letter
                                    .map(|c| format!("{c}:"))
                                    .or_else(|| {
                                        volume
                                            .mount_point
                                            .as_ref()
                                            .map(|path| path.display().to_string())
                                    })
                                    .unwrap_or_default();
                                let detail = if place.is_empty() {
                                    format!(
                                        "{} • {} wolne z {}",
                                        volume.filesystem,
                                        format_size(volume.free_bytes),
                                        format_size(volume.total_bytes)
                                    )
                                } else {
                                    format!(
                                        "{} • {} • {} wolne z {}",
                                        place,
                                        volume.filesystem,
                                        format_size(volume.free_bytes),
                                        format_size(volume.total_bytes)
                                    )
                                };
                                ui.label(egui::RichText::new(detail).small().weak());
                            }
                            }
                            if device.total_bytes() > 0 {
                                let frac = device_used_fraction(device);
                                let percent = (frac * 100.0).round() as u32;
                                let bar_color = if percent >= 90 {
                                    egui::Color32::from_rgb(215, 60, 50)
                                } else if percent >= 75 {
                                    egui::Color32::from_rgb(240, 160, 40)
                                } else {
                                    egui::Color32::from_rgb(46, 160, 90)
                                };
                                ui.add(
                                    egui::ProgressBar::new(frac)
                                        .desired_width(ui.available_width())
                                        .desired_height(6.0)
                                        .fill(bar_color),
                                );
                            }
                            if is_selected {
                                ui.add_space(2.0);
                                ui.horizontal(|ui| {
                                    let can_act = !self.busy && !self.demo_preview;
                                    let label = Self::eject_button_label(device);
                                    if ui
                                        .add_enabled(can_act, primary_button(label, can_act))
                                        .clicked()
                                    {
                                        let id = device.id.clone();
                                        self.send_eject(id);
                                    }
                                    if can_act
                                        && ui.button("Otwórz w Eksploratorze").clicked()
                                    {
                                        if let Some(root) =
                                            device.primary_volume().and_then(|v| v.root_path())
                                        {
                                            open_in_file_manager(&root);
                                        }
                                    }
                                    if can_act && ui.button("Pokaż blokady").clicked() {
                                        let id = device.id.clone();
                                        self.send(Command::Locks(id));
                                    }
                                });
                            }
                        });
                    // Menu prawego przycisku na urządzeniu (jak w Safely Remove).
                    card.response.context_menu(|ui| {
                        let can_act = !self.busy && !self.demo_preview;
                        if ui
                            .add_enabled(can_act, egui::Button::new("Bezpiecznie odłącz"))
                            .clicked()
                        {
                            let id = device.id.clone();
                            self.send_eject(id);
                            ui.close_kind(egui::UiKind::Menu);
                        }
                        if can_act
                            && device.primary_volume().and_then(|v| v.root_path()).is_some()
                            && ui.button("Otwórz urządzenie").clicked()
                        {
                            if let Some(root) =
                                device.primary_volume().and_then(|v| v.root_path())
                            {
                                open_in_file_manager(&root);
                            }
                            ui.close_kind(egui::UiKind::Menu);
                        }
                        if can_act && ui.button("Pokaż blokady").clicked() {
                            let id = device.id.clone();
                            self.send(Command::Locks(id));
                            ui.close_kind(egui::UiKind::Menu);
                        }
                        ui.separator();
                        if !self.demo_preview
                            && ui.button("Ukryj z menu zasobnika").clicked()
                        {
                            let id = device.id.clone();
                            self.hide_device(&id);
                            ui.close_kind(egui::UiKind::Menu);
                        }
                        if ui.button("Właściwości...").clicked() {
                            self.status = format!(
                                "{} • producent: {} • model: {} • serial: {} • typ: {}",
                                device.display_name,
                                device.vendor.as_deref().unwrap_or("-"),
                                device.product.as_deref().unwrap_or("-"),
                                device.serial.as_deref().unwrap_or("-"),
                                device.kind.label_pl()
                            );
                            ui.close_kind(egui::UiKind::Menu);
                        }
                    });
                }

                if !stopped.is_empty() && !self.demo_preview {
                    ui.separator();
                    ui.label(
                        egui::RichText::new("Odłączone, ale nadal w porcie — możesz przywrócić:")
                            .strong(),
                    );
                    for device in &stopped {
                        egui::Frame::new()
                            .fill(ui.visuals().faint_bg_color)
                            .corner_radius(egui::CornerRadius::same(8))
                            .inner_margin(egui::Margin::same(10))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    drive_icon(ui, device.kind, 30.0, device.media_present);
                                    ui.vertical(|ui| {
                                        ui.label(
                                            egui::RichText::new(&device.display_name).strong(),
                                        );
                                        let letters = device.letters_label();
                                        if !letters.is_empty() {
                                            ui.label(
                                                egui::RichText::new(letters).weak().small(),
                                            );
                                        }
                                    });
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if !self.busy
                                                && ui.button("Przywróć urządzenie").clicked()
                                            {
                                                let id = device.id.clone();
                                                self.send(Command::Return(id));
                                            }
                                        },
                                    );
                                });
                            });
                    }
                }
                ui.add_space(6.0);
            });
        });

        // --- Dymek nowego urządzenia: znika sam po 10 s albo po kliknięciu przycisku ---
        if self.toast.as_ref().is_some_and(|t| t.expires <= Instant::now()) {
            self.toast = None;
        }
        if let Some(toast) = &self.toast {
            let toast_text = toast.text.clone();
            let toast_id = toast.device_id.clone();
            let mut eject_clicked = false;
            let mut close_clicked = false;
            let builder = egui::ViewportBuilder::default()
                .with_title("Ejectra")
                .with_inner_size([340.0, 118.0])
                .with_decorations(false)
                .with_resizable(false)
                .with_always_on_top();
            let builder = match ctx.input(|i| i.viewport().outer_rect) {
                Some(rect) => builder.with_position(egui::pos2(
                    (rect.max.x - 352.0).max(0.0),
                    (rect.max.y - 170.0).max(0.0),
                )),
                None => builder,
            };
            ctx.show_viewport_immediate(
                egui::ViewportId::from_hash_of("ejectra-toast"),
                builder,
                |ctx, _class| {
                    egui::CentralPanel::default()
                        .frame(
                            egui::Frame::new()
                                .fill(egui::Color32::from_rgb(30, 30, 30))
                                .corner_radius(egui::CornerRadius::same(10))
                                .inner_margin(egui::Margin::same(12))
                                .stroke(egui::Stroke::new(
                                    1.0_f32,
                                    egui::Color32::from_gray(90),
                                )),
                        )
                        .show(ctx, |ui| {
                        ui.add_space(2.0);
                        ui.label(
                            egui::RichText::new(toast_text.clone())
                                .strong()
                                .color(egui::Color32::from_rgb(170, 255, 190)),
                        );
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if toast_id.is_some()
                                && ui
                                    .add(primary_button("Bezpiecznie odłącz", true))
                                    .clicked()
                            {
                                eject_clicked = true;
                            }
                            if ui.button("Zamknij").clicked() {
                                close_clicked = true;
                            }
                        });
                    });
                },
            );
            if eject_clicked {
                if let Some(id) = toast_id.clone() {
                    self.send_eject(id);
                }
                self.toast = None;
            } else if close_clicked {
                self.toast = None;
            }
        }
    }
}

/// Główny przycisk akcji (zielony, jak „Bezpiecznie odłącz” w Safely Remove).
fn primary_button(label: &str, enabled: bool) -> egui::Button<'static> {
    colored_button(label, egui::Color32::from_rgb(26, 140, 72), enabled)
}

/// Przycisk z tłem kolorowym i białym napisem.
fn colored_button(label: &str, fill: egui::Color32, enabled: bool) -> egui::Button<'static> {
    let button = egui::Button::new(
        egui::RichText::new(label.to_owned())
            .strong()
            .color(egui::Color32::WHITE),
    )
    .corner_radius(egui::CornerRadius::same(6));
    if enabled {
        button.fill(fill)
    } else {
        button
    }
}

/// Kolor ikony napędu zależnie od rodzaju magistrali.
fn kind_color(kind: DeviceKind, media_present: bool) -> egui::Color32 {
    if !media_present {
        return egui::Color32::from_gray(150);
    }
    match kind {
        DeviceKind::UsbDisk => egui::Color32::from_rgb(32, 150, 92),
        DeviceKind::SataDisk => egui::Color32::from_rgb(52, 110, 190),
        DeviceKind::FirewireDisk => egui::Color32::from_rgb(126, 87, 194),
        DeviceKind::UsbCardReader => egui::Color32::from_rgb(230, 126, 34),
        DeviceKind::Optical => egui::Color32::from_gray(120),
        DeviceKind::Unknown => egui::Color32::from_gray(110),
    }
}

/// Mała ikona napędu rysowana kształtami egui (bez zewnętrznych zasobów):
/// korpus w kolorze magistrali, złącze na górze, biała etykieta i dioda LED.
fn drive_icon(ui: &mut egui::Ui, kind: DeviceKind, size_px: f32, media_present: bool) {
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(size_px, size_px), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    let main = kind_color(kind, media_present);
    if kind == DeviceKind::Optical {
        painter.circle_filled(rect.center(), size_px * 0.42, egui::Color32::from_gray(205));
        painter.circle_filled(rect.center(), size_px * 0.30, egui::Color32::from_gray(175));
        painter.circle_filled(rect.center(), size_px * 0.13, main);
        return;
    }
    painter.rect_filled(
        rect.shrink(size_px * 0.05),
        egui::CornerRadius::same((size_px * 0.16).round() as u8),
        main,
    );
    // Złącze (góra, środek).
    let connector = egui::Rect::from_min_size(
        egui::pos2(
            rect.center().x - size_px * 0.16,
            rect.min.y + size_px * 0.01,
        ),
        egui::vec2(size_px * 0.32, size_px * 0.15),
    );
    painter.rect_filled(
        connector,
        egui::CornerRadius::same((size_px * 0.04).round() as u8),
        egui::Color32::from_gray(190),
    );
    // Biała etykieta.
    let label = egui::Rect::from_min_size(
        egui::pos2(
            rect.center().x - size_px * 0.31,
            rect.min.y + size_px * 0.34,
        ),
        egui::vec2(size_px * 0.62, size_px * 0.28),
    );
    painter.rect_filled(
        label,
        egui::CornerRadius::same((size_px * 0.08).round() as u8),
        egui::Color32::WHITE,
    );
    if kind == DeviceKind::UsbCardReader {
        // Szczelina czytnika na etykiecie.
        let slot = egui::Rect::from_min_size(
            egui::pos2(
                rect.center().x - size_px * 0.24,
                rect.min.y + size_px * 0.45,
            ),
            egui::vec2(size_px * 0.48, size_px * 0.07),
        );
        painter.rect_filled(slot, egui::CornerRadius::same((size_px * 0.03).round() as u8), main);
    }
    // Dioda LED w prawym dolnym rogu.
    painter.circle_filled(
        egui::pos2(
            rect.max.x - size_px * 0.20,
            rect.max.y - size_px * 0.20,
        ),
        size_px * 0.07,
        egui::Color32::WHITE,
    );
}

/// Udział zajętego miejsca liczony po wszystkich wolumenach urządzenia.
fn device_used_fraction(device: &Device) -> f32 {
    let total = device.total_bytes();
    if total == 0 {
        return 0.0;
    }
    let free: u64 = device.volumes.iter().map(|v| v.free_bytes).sum();
    (total.saturating_sub(free) as f32) / (total as f32)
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
        format!("{} {}", format!("{value:.1}").replace('.', ","), UNITS[unit])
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

    let (rgba, width, height) = icon::window_icon_rgba();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([420.0, 560.0])
            .with_min_inner_size([350.0, 470.0])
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
            // Ikona zasobnika powstaje dopiero TUTAJ: tray-icon/Win32 wymaga działającej
            // pętli zdarzeń na tym wątku (tworzenie przed run_native dawało niewidzialną ikonę).
            let tray_icon = tray::install(&cc.egui_ctx);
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
