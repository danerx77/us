//! Konfiguracja Ejectry (plik TOML).
//!
//! Lokalizacja domyślna:
//! * Windows: `%APPDATA%\Ejectra\config.toml`
//! * Linux/macOS (dev): `$XDG_CONFIG_HOME/ejectra/config.toml` albo `~/.config/ejectra/config.toml`
//!
//! Tryb przenośny (jak USB Disk Ejector): jeśli obok exe leży plik `portable.txt`,
//! konfiguracja trafia obok exe. Zapis jest atomowy (plik tymczasowy + rename),
//! więc awaria zasilania nie uszkodzi ustawień.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::error::{Error, Result};

/// Motyw interfejsu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePref {
    /// Podążaj za ustawieniem Windows (jasny/ciemny) — domyślnie.
    #[default]
    System,
    Dark,
    Light,
}

/// Kiedy odpalić regułę autorun.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutorunEvent {
    /// Urządzenie zostało podłączone.
    Connected,
    /// Tuż przed odłączeniem (np. backup przed wyjęciem dysku — cecha Safely Remove).
    BeforeEject,
    /// Tuż po odłączeniu.
    AfterEject,
    /// Urządzenie zostało fizycznie odłączone (znikło z listy).
    Disconnected,
}

/// Reguła autorun: po zdarzeniu na urządzeniu uruchamia program użytkownika.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutorunRule {
    /// Wzorzec urządzenia (glob `*`, bez względu na wielkość liter):
    /// dopasowywany do numeru seryjnego, nazwy, etykiety i litery dysku — tak jak w Safely Remove,
    /// gdzie reguły wiąże się z konkretnym urządzeniem.
    pub device: String,
    /// Zdarzenie wyzwalające.
    pub event: AutorunEvent,
    /// Ścieżka programu (obsługiwane `%DRIVE%` w miejscu litery dysku głównego wolumenu).
    pub command: String,
    /// Argumenty; `%DRIVE%` jest podstawiane literą dysku (np. `backuptool.exe %DRIVE%`).
    #[serde(default)]
    pub args: Vec<String>,
    /// Ustaw katalog roboczy na korzeń dysku urządzenia (przydatne dla narzędzi portable).
    #[serde(default)]
    pub cwd_drive_root: bool,
}

fn default_hotkey() -> String {
    "Ctrl+Alt+E".to_owned()
}

fn default_refresh_secs() -> u64 {
    3
}

/// Pełna konfiguracja użytkownika.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Config {
    /// Gorący klawisz globalny (format `Ctrl+Alt+E`); pusty string = wyłączony.
    #[serde(default = "default_hotkey")]
    pub hotkey: String,
    /// Motyw GUI.
    #[serde(default)]
    pub theme: ThemePref,
    /// Pokazuj także urządzenia nieremovable (odpowiednik „Display all storage devices”):
    /// wewnętrzne dyski SATA itd. Domyślnie ukryte, żeby nie dało się przez pomyłkę
    /// odłączyć dysku systemowego z menu zasobnika.
    #[serde(default)]
    pub show_all_storage_devices: bool,
    /// Odcinaj zasilanie urządzenia przy odłączaniu (wymaga zwykle administratora).
    #[serde(default)]
    pub power_off_on_eject: bool,
    /// Zamykanie okna ma chować aplikację do zasobnika zamiast jej kończyć
    /// (domyślne zachowanie Safely Remove; menu zasobnika ma „Zakończ”).
    #[serde(default = "default_true")]
    pub minimize_to_tray: bool,
    /// Urządzenia ukryte przed menu zasobnika (po `DeviceId`). Nadal widać je w głównym oknie.
    #[serde(default)]
    pub hidden_device_ids: Vec<String>,
    /// Własne nazwy urządzeń (po `DeviceId` albo numerze seryjnym) — „rename a device”.
    #[serde(default)]
    pub custom_device_names: HashMap<String, String>,
    /// Odświeżanie listy w tle (sekundy). Windows wysyła też `WM_DEVICECHANGE`,
    /// więc polling jest tylko siatką bezpieczeństwa.
    #[serde(default = "default_refresh_secs")]
    pub refresh_interval_secs: u64,
    /// Reguły autorun (podłączanie/odłączanie urządzeń).
    #[serde(default)]
    pub autorun: Vec<AutorunRule>,
}

fn default_true() -> bool {
    true
}

impl Default for Config {
    fn default() -> Self {
        Config {
            hotkey: default_hotkey(),
            theme: ThemePref::System,
            show_all_storage_devices: false,
            power_off_on_eject: false,
            minimize_to_tray: true,
            hidden_device_ids: Vec::new(),
            custom_device_names: HashMap::new(),
            refresh_interval_secs: default_refresh_secs(),
            autorun: Vec::new(),
        }
    }
}

impl Config {
    /// Wczytuje konfigurację; brak pliku = konfiguracja domyślna (bez błędu).
    pub fn load(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                toml::from_str(&text).map_err(|e| Error::Other(format!("config.toml: {e}")))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(Error::Io(e)),
        }
    }

    /// Atomowy zapis: najpierw plik tymczasowy w tym samym katalogu, potem rename.
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("toml.tmp");
        let text = toml::to_string_pretty(self)
            .map_err(|e| Error::Other(format!("serializacja config.toml: {e}")))?;
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    /// Własna nazwa urządzenia, jeśli użytkownik ją ustawił (klucz: DeviceId lub serial).
    pub fn custom_name_for(&self, device_id: &str, serial: Option<&str>) -> Option<&str> {
        if let Some(name) = self.custom_device_names.get(device_id) {
            return Some(name.as_str());
        }
        serial.and_then(|s| self.custom_device_names.get(s).map(String::as_str))
    }

    /// Czy urządzenie jest ukryte przed menu zasobnika.
    pub fn is_hidden(&self, device_id: &str) -> bool {
        self.hidden_device_ids.iter().any(|h| h == device_id)
    }
}

/// Domyślna ścieżka pliku konfiguracji dla bieżącego użytkownika.
pub fn default_config_path() -> PathBuf {
    if let Some(path) = portable_config_path() {
        return path;
    }
    #[cfg(windows)]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            return PathBuf::from(appdata).join("Ejectra").join("config.toml");
        }
    }
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("ejectra").join("config.toml");
        }
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".config").join("ejectra").join("config.toml")
}

/// Tryb przenośny: `portable.txt` obok exe → konfiguracja obok exe (jak USB Disk Ejector).
fn portable_config_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    if dir.join("portable.txt").exists() {
        Some(dir.join("config.toml"))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_safe() {
        let c = Config::default();
        assert_eq!(c.hotkey, "Ctrl+Alt+E");
        assert!(!c.show_all_storage_devices);
        assert!(!c.power_off_on_eject, "power-off wymaga zgody operatora");
        assert!(c.minimize_to_tray);
    }

    #[test]
    fn toml_roundtrip() {
        let cfg = Config {
            hotkey: "Win+S".to_owned(),
            autorun: vec![AutorunRule {
                device: "*SANDISK*".to_owned(),
                event: AutorunEvent::BeforeEject,
                command: r"%DRIVE%backup.exe".to_owned(),
                args: vec!["/sync".to_owned()],
                cwd_drive_root: true,
            }],
            ..Config::default()
        };
        let text = toml::to_string_pretty(&cfg).expect("serializacja");
        let back: Config = toml::from_str(&text).expect("deserializacja");
        assert_eq!(cfg, back);
    }

    #[test]
    fn missing_file_gives_defaults() {
        let p = std::env::temp_dir().join("ejectra-nie-ma-takiego-pliku.toml");
        let _ = std::fs::remove_file(&p);
        assert_eq!(Config::load(&p).unwrap(), Config::default());
    }
}
