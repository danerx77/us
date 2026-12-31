//! Ejectra CLI — odpowiednik `usr.exe` z USB Safely Remove oraz przełączników
//! `/REMOVELETTER`, `/REMOVENAME`, `/REMOVELABEL`, `/REMOVEMOUNTPOINT`, `/EJECTCARD`
//! z USB Disk Ejector, ale w jednym nowoczesnym interfejsie.
//!
//! Kody wyjścia (ważne dla skryptów/autorun):
//! * `0` — sukces,
//! * `2` — nie znaleziono urządzenia / błędne wywołanie,
//! * `3` — urządzenie jest używane (weto) — właściciele są wypisywani na stdout/stderr,
//! * `4` — brak uprawnień (uruchom jako administrator),
//! * `1` — inny błąd.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use clap::{Args, Parser, Subcommand};

use ejectra_core::config::{default_config_path, Config};
use ejectra_core::service::{find_device, letter_from_path, visible_devices, DeviceQuery};
use ejectra_core::{Device, EjectOptions, Error};
use ejectra_windows::create_provider;

#[derive(Parser)]
#[command(
    name = "ejectra-cli",
    version,
    about = "Bezpieczne odłączanie urządzeń przenośnych (USB/SATA/FireWire) — odpowiednik usr.exe z USB Safely Remove",
    long_about = "Lista urządzeń, bezpieczne odłączanie, inspekcja blokad i przywracanie urządzeń.\n\
                  Przykłady:\n  \
                  ejectra-cli list\n  \
                  ejectra-cli eject --letter E\n  \
                  ejectra-cli eject --name \"*SANDISK*\" --media-only\n  \
                  ejectra-cli locks --letter E\n  \
                  ejectra-cli return --letter E"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Lista urządzeń przenośnych.
    List {
        /// Wyjście JSON (dla skryptów).
        #[arg(long)]
        json: bool,
    },
    /// Bezpiecznie odłącz urządzenie.
    Eject {
        #[command(flatten)]
        target: TargetArgs,
        /// Odłącz zasilanie urządzenia (power-off; zwykle wymaga administratora).
        #[arg(long)]
        power_off: bool,
        /// Wysuń tylko nośnik (karta), zostaw czytnik w systemie.
        #[arg(long)]
        media_only: bool,
        /// Odłącz całe urządzenie także wtedy, gdy jest czytnikiem kart.
        #[arg(long)]
        entire_device: bool,
        /// Przy wecie: spróbuj delikatnie zamknąć blokujące aplikacje i ponów raz.
        #[arg(long)]
        unlock_soft: bool,
    },
    /// Pokaż procesy blokujące odłączenie urządzenia.
    Locks {
        #[command(flatten)]
        target: TargetArgs,
    },
    /// Przywróć poprzednio odłączone urządzenie (nadal w porcie).
    Return {
        #[command(flatten)]
        target: TargetArgs,
    },
}

/// Wybór urządzenia — dokładnie jeden selektor jest wymagany.
#[derive(Args, Debug)]
#[group(required = true, multiple = false)]
struct TargetArgs {
    /// Litera dysku, np. `E` (odpowiednik `/REMOVELETTER`).
    #[arg(long, value_name = "LITERA")]
    letter: Option<char>,
    /// Wzorzec nazwy urządzenia; `*` = dowolny ciąg (np. `"*SANDISK*"`).
    #[arg(long, value_name = "WZORZEC")]
    name: Option<String>,
    /// Wzorzec etykiety wolumenu.
    #[arg(long, value_name = "WZORZEC")]
    label: Option<String>,
    /// Punkt montowania, np. `E:\` albo `C:\Pendrive`.
    #[arg(long, value_name = "ŚCIEŻKA")]
    mountpoint: Option<PathBuf>,
    /// Odłącz nośnik, z którego działa ten program (odpowiednik `/REMOVETHIS`).
    #[arg(long)]
    this_drive: bool,
}

impl TargetArgs {
    fn to_query(&self) -> Result<DeviceQuery, Error> {
        if let Some(letter) = self.letter {
            Ok(DeviceQuery::Letter(letter.to_ascii_uppercase()))
        } else if let Some(name) = &self.name {
            Ok(DeviceQuery::Name(name.clone()))
        } else if let Some(label) = &self.label {
            Ok(DeviceQuery::Label(label.clone()))
        } else if let Some(mountpoint) = &self.mountpoint {
            Ok(DeviceQuery::MountPoint(mountpoint.clone()))
        } else if self.this_drive {
            let exe = std::env::current_exe()
                .map_err(|e| Error::Other(format!("nie mogę ustalić ścieżki exe: {e}")))?;
            letter_from_path(&exe)
                .map(DeviceQuery::Letter)
                .ok_or_else(|| {
                    Error::NotFound(
                        "program nie działa z litery dysku (brak dysku lokalnego)".into(),
                    )
                })
        } else {
            // clap wymusza grupę required — gałąź obronna.
            Err(Error::NotFound("nie podano urządzenia".into()))
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli.command) {
        Ok(()) => ExitCode::from(0),
        Err(err) => {
            eprintln!("Błąd: {err}");
            ExitCode::from(exit_code_for(&err))
        }
    }
}

fn exit_code_for(err: &Error) -> u8 {
    match err {
        Error::NotFound(_) => 2,
        Error::Vetoed { .. } => 3,
        Error::AccessDenied { .. } => 4,
        _ => 1,
    }
}

fn load_config() -> Config {
    Config::load(&default_config_path()).unwrap_or_default()
}

fn run(command: Option<Commands>) -> Result<(), Error> {
    let config = load_config();
    let provider = create_provider(&config);

    match command {
        None => {
            println!("Ejectra CLI — bez podkomendy pokazuję listę urządzeń.");
            println!("Pełna pomoc: ejectra-cli --help");
            println!("Interfejs graficzny: uruchom ejectra.exe (osobny binarny plik GUI).\n");
            let devices = devices_with_overrides(&*provider, &config)?;
            print_devices(&devices);
            Ok(())
        }
        Some(Commands::List { json }) => {
            let devices = devices_with_overrides(&*provider, &config)?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&devices)
                        .map_err(|e| Error::Other(format!("JSON: {e}")))?
                );
            } else {
                print_devices(&devices);
            }
            maybe_run_autorun_stub(&config);
            Ok(())
        }
        Some(Commands::Eject {
            target,
            power_off,
            media_only,
            entire_device,
            unlock_soft,
        }) => {
            let devices = devices_with_overrides(&*provider, &config)?;
            let device = find_device(&devices, &target.to_query()?)?.clone();
            let opts = EjectOptions {
                power_off: power_off || config.power_off_on_eject,
                eject_media_only: media_only,
                eject_entire_device: entire_device,
            };
            run_autorun_before_eject(&config, &device)?;
            match provider.eject(&device.id, &opts) {
                Ok(_) => {
                    success_ejected(&device);
                    Ok(())
                }
                Err(veto @ Error::Vetoed { .. }) if unlock_soft => {
                    eprintln!("{veto}");
                    eprintln!("Próbuję delikatnie zamknąć blokujące aplikacje (WM_CLOSE)...");
                    let owners = provider.locks(&device.id).unwrap_or_default();
                    let mut closed_any = false;
                    for owner in &owners {
                        if owner.can_close_gracefully {
                            match provider.close_locking_app(owner) {
                                Ok(()) => {
                                    closed_any = true;
                                    println!(
                                        "  poproszono o zamknięcie: {} (PID {})",
                                        owner.process_name, owner.pid
                                    );
                                }
                                Err(e) => eprintln!("  nie udało się zamknąć {}: {e}", owner.process_name),
                            }
                        }
                    }
                    if closed_any {
                        std::thread::sleep(Duration::from_millis(700));
                        match provider.eject(&device.id, &opts) {
                            Ok(_) => {
                                success_ejected(&device);
                                return Ok(());
                            }
                            Err(e2) => {
                                print_lock_report(&*provider, &device.id);
                                return Err(e2);
                            }
                        }
                    }
                    print_lock_report(&*provider, &device.id);
                    Err(veto)
                }
                Err(e) => {
                    if matches!(e, Error::Vetoed { .. }) {
                        eprintln!("{e}");
                        print_lock_report(&*provider, &device.id);
                    }
                    Err(e)
                }
            }
        }
        Some(Commands::Locks { target }) => {
            let devices = devices_with_overrides(&*provider, &config)?;
            let device = find_device(&devices, &target.to_query()?)?;
            print_lock_report_clone(&*provider, device);
            Ok(())
        }
        Some(Commands::Return { target }) => {
            // Przywracanie dotyczy urządzeń zatrzymanych w tej sesji — szukamy najpierw tam,
            // bo po odłączeniu urządzenia nie ma na liście discover().
            let stopped = provider.stopped_devices();
            let candidates: Vec<Device> = if stopped.is_empty() {
                devices_with_overrides(&*provider, &config)?
            } else {
                stopped
            };
            let device = find_device(&candidates, &target.to_query()?)?;
            provider.return_device(&device.id)?;
            println!(
                "Przywrócono urządzenie {} ({}).",
                device.display_name,
                device.letters_label()
            );
            Ok(())
        }
    }
}

fn devices_with_overrides(
    provider: &dyn ejectra_core::DeviceProvider,
    config: &Config,
) -> Result<Vec<Device>, Error> {
    let raw = provider.discover()?;
    Ok(visible_devices(&raw, config))
}

fn print_devices(devices: &[Device]) {
    if devices.is_empty() {
        println!("Brak urządzeń przenośnych. Podłącz pamięć USB / dysk i spróbuj ponownie.");
        println!("(Tryb przenośny bez odkrytych urządzeń sieciowych/optycznych — patrz struktura.md.)");
        return;
    }
    println!("{:<4} {:<34} {:<10} {}", "Litera", "Nazwa urządzenia", "Rozmiar", "Etykieta / FS");
    println!("{}", "-".repeat(84));
    for d in devices {
        let letters = d.letters_label();
        let size = format_size(d.total_bytes());
        let details: Vec<String> = d
            .volumes
            .iter()
            .map(|v| {
                let label = if v.label.is_empty() { "—".to_string() } else { v.label.clone() };
                format!("{label} ({})", v.filesystem)
            })
            .collect();
        println!(
            "{:<4} {:<34} {:<10} {} [{}]",
            if letters.is_empty() { "—" } else { &letters },
            truncate(&d.display_name, 33),
            size,
            d.kind.label_pl(),
            details.join(", ")
        );
        if let Some(serial) = &d.serial {
            println!("     serial: {serial}   id: {}", d.id.0);
        }
    }
}

fn print_lock_report(provider: &dyn ejectra_core::DeviceProvider, id: &ejectra_core::DeviceId) {
    // Wersja przez id — CLI wypisuje ją przy wecie po odłączaniu.
    match provider.locks(id) {
        Ok(owners) if owners.is_empty() => {
            println!("Blokady: Restart Manager nie wykrył procesów trzymających pliki na tym urządzeniu.");
            println!("Uwaga: brak wykrytych blokad nie jest gwarancją — pliki mapowane w pamięci (mmap) i uchwyty jądrowe mogą być niewidoczne (patrz AGENTS.md).");
        }
        Ok(owners) => {
            println!("Urządzenie jest używane przez:");
            for o in &owners {
                let path = o
                    .path
                    .as_ref()
                    .map(|p| format!(" — {}", p.display()))
                    .unwrap_or_default();
                println!(
                    "  {} (PID {}{}) [{}]",
                    o.process_name,
                    o.pid,
                    path,
                    o.source.label_pl()
                );
            }
            println!("Zamknij te aplikacje (albo użyj --unlock-soft) i spróbuj ponownie.");
        }
        Err(e) => eprintln!("Nie udało się ustalić blokad: {e}"),
    }
}

fn print_lock_report_clone(provider: &dyn ejectra_core::DeviceProvider, device: &Device) {
    println!(
        "Blokady urządzenia {} ({}):",
        device.display_name,
        device.letters_label()
    );
    print_lock_report(provider, &device.id);
}

fn success_ejected(device: &Device) {
    println!(
        "Urządzenie {} ({}) zostało bezpiecznie odłączone. Możesz je teraz wyjąć.",
        device.display_name,
        device.letters_label()
    );
}

/// Reguły autorun „przed odłączeniem” (np. backup): wykonujemy synchronicznie
/// i traktujemy błąd reguły jako błąd komendy — użytkownik musi wiedzieć, że backup się nie udał.
fn run_autorun_before_eject(config: &Config, device: &Device) -> Result<(), Error> {
    use ejectra_core::config::AutorunEvent;
    for rule in &config.autorun {
        if rule.event != AutorunEvent::BeforeEject {
            continue;
        }
        if !autorun_matches(rule, device) {
            continue;
        }
        let (command, args, cwd) = autorun_command(rule, device);
        println!("Autorun (przed odłączeniem): {command} {}", args.join(" "));
        let status = std::process::Command::new(&command)
            .args(&args)
            .current_dir(&cwd)
            .status()
            .map_err(|e| Error::Other(format!("autorun {command}: {e}")))?;
        if !status.success() {
            return Err(Error::Other(format!(
                "reguła autorun przed odłączeniem zakończyła się kodem {status}; odłączanie przerwane"
            )));
        }
    }
    Ok(())
}

fn maybe_run_autorun_stub(_config: &Config) {
    // Reguły Connected/Disconnected obsługuje pętla nasłuchiwania w GUI (faza 6);
    // CLI list/eject świadomie nie odpala reguł po fakcie.
}

fn autorun_matches(rule: &ejectra_core::config::AutorunRule, device: &Device) -> bool {
    use ejectra_core::glob::glob_match;
    glob_match(&rule.device, &device.display_name)
        || glob_match(&rule.device, &device.technical_name())
        || device.serial.as_deref().is_some_and(|s| glob_match(&rule.device, s))
        || device.volumes.iter().any(|v| glob_match(&rule.device, &v.label))
}

fn autorun_command(
    rule: &ejectra_core::config::AutorunRule,
    device: &Device,
) -> (String, Vec<String>, PathBuf) {
    let root = device
        .primary_volume()
        .and_then(|v| v.root_path())
        .unwrap_or_else(|| PathBuf::from("."));
    let drive_letter = root
        .to_string_lossy()
        .chars()
        .next()
        .map(|c| c.to_string())
        .unwrap_or_default();
    let substitute = |s: &str| s.replace("%DRIVE%", &format!("{drive_letter}"));
    let command = substitute(&rule.command);
    let args: Vec<String> = rule.args.iter().map(|a| substitute(a)).collect();
    let cwd = if rule.cwd_drive_root { root.clone() } else { PathBuf::from(".") };
    (command, args, cwd)
}

fn truncate(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let taken: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{taken}…")
    } else {
        taken
    }
}

/// Czytelny rozmiar (B/KiB/MiB/GiB/TiB), bez zależności od crate'ów formatujących.
fn format_size(mut bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
    let mut unit = 0;
    while bytes >= 1024 && unit < UNITS.len() - 1 {
        bytes /= 1024;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{bytes} {}", UNITS[unit])
    }
}
