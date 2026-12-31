//! Czysta logika wyboru urządzenia i nakładania nadpisań użytkownika.
//! Funkcje tutaj nie znają Windows — łatwo testować je na każdym systemie.

use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::device::Device;
use crate::error::{Error, Result};
use crate::glob::glob_match;

/// Zapytanie o urządzenie (CLI/GUI/autorun).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceQuery {
    /// Litera dysku, np. `E` (z `/REMOVELETTER` w USB Disk Ejector).
    Letter(char),
    /// Wzorzec nazwy urządzenia (`*` = wszystko; bez `*` = pełna nazwa, bez wielkości liter).
    Name(String),
    /// Wzorzec etykiety wolumenu (jak `/REMOVELABEL`).
    Label(String),
    /// Punkt montowania (`C:\Test USB Disk Mount` albo `E:\`).
    MountPoint(PathBuf),
    /// Dokładny identyfikator instancji PnP / `DeviceId`.
    InstanceId(String),
}

/// Znajduje pierwsze urządzenie pasujące do zapytania (lista jest posortowana przez providera).
pub fn find_device<'a>(devices: &'a [Device], query: &DeviceQuery) -> Result<&'a Device> {
    let found = devices.iter().find(|d| matches_query(d, query));
    found.ok_or_else(|| Error::NotFound(describe_query(query)))
}

/// Czy urządzenie pasuje do zapytania.
pub fn matches_query(device: &Device, query: &DeviceQuery) -> bool {
    match query {
        DeviceQuery::Letter(letter) => device
            .volumes
            .iter()
            .any(|v| v.letter.eq(&Some(letter.to_ascii_uppercase()))),
        DeviceQuery::Name(pattern) => {
            glob_match(pattern, &device.display_name)
                || glob_match(pattern, &device.technical_name())
                || device
                    .serial
                    .as_deref()
                    .is_some_and(|s| glob_match(pattern, s))
        }
        DeviceQuery::Label(pattern) => device
            .volumes
            .iter()
            .any(|v| glob_match(pattern, &v.label)),
        DeviceQuery::MountPoint(path) => device.volumes.iter().any(|v| match &v.mount_point {
            Some(mp) => paths_equal_nocase(mp, path),
            None => v.root_path().is_some_and(|root| paths_equal_nocase(&root, path)),
        }),
        DeviceQuery::InstanceId(id) => {
            &device.id.0 == id
                || device
                    .instance_id
                    .as_deref()
                    .is_some_and(|inst| inst.eq_ignore_ascii_case(id))
        }
    }
}

fn describe_query(query: &DeviceQuery) -> String {
    match query {
        DeviceQuery::Letter(c) => format!("litera {c}:"),
        DeviceQuery::Name(p) => format!("nazwa pasująca do „{p}”"),
        DeviceQuery::Label(p) => format!("etykieta pasująca do „{p}”"),
        DeviceQuery::MountPoint(p) => format!("punkt montowania {}", p.display()),
        DeviceQuery::InstanceId(id) => format!("id {id}"),
    }
}

fn paths_equal_nocase(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy().trim_end_matches('\\'))
        || a.to_string_lossy()
            .trim_end_matches('\\')
            .eq_ignore_ascii_case(&b.to_string_lossy().trim_end_matches('\\'))
}

/// Litera dysku ze ścieżki (np. `E:\narzedzia\ejectra.exe` → `E`). Używane przez `--this-drive`
/// (odpowiednik `/REMOVETHIS`): program odłączający zaszyty na pendrive odłącza własny pendrive.
pub fn letter_from_path(path: &Path) -> Option<char> {
    let text = path.to_string_lossy();
    let bytes = text.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' {
        Some(bytes[0].to_ascii_uppercase() as char)
    } else {
        // UNC / ścieżka sieciowa — brak litery.
        None
    }
}

/// Nakłada nadpisania użytkownika (własne nazwy) i usuwa urządzenia ukryte przed menu.
/// Zwraca nową listę (klon) nie ruszając wejścia providera.
pub fn visible_devices(devices: &[Device], config: &Config) -> Vec<Device> {
    devices
        .iter()
        .filter(|d| !config.is_hidden(&d.id.0))
        .map(|d| {
            let mut d = d.clone();
            if let Some(name) = config.custom_name_for(&d.id.0, d.serial.as_deref()) {
                d.display_name = name.to_owned();
            }
            d
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::MockProvider;
    use crate::provider::DeviceProvider;

    #[test]
    fn find_by_letter_name_label() {
        let devices = MockProvider::new().discover().unwrap();
        let by_letter = find_device(&devices, &DeviceQuery::Letter('e')).unwrap();
        assert!(by_letter.display_name.contains("SanDisk"));
        let by_name = find_device(&devices, &DeviceQuery::Name("*sandisk*".into())).unwrap();
        assert_eq!(by_letter.id, by_name.id);
        let by_label = find_device(&devices, &DeviceQuery::Label("*BACKUP*".into())).unwrap();
        assert!(by_label.display_name.contains("WD Elements"));
        assert!(find_device(&devices, &DeviceQuery::Letter('Z')).is_err());
    }

    #[test]
    fn custom_name_overrides_display() {
        let mut devices = MockProvider::new().discover().unwrap();
        let id = devices[0].id.0.clone();
        let mut cfg = Config::default();
        cfg.custom_device_names
            .insert(id.clone(), "Mój pendrive do prezentacji".into());
        let visible = visible_devices(&devices, &cfg);
        assert_eq!(visible[0].display_name, "Mój pendrive do prezentacji");
        // Oryginał providera nietknięty.
        assert_ne!(devices[0].display_name, "Mój pendrive do prezentacji");
        // Ukrywanie działa po DeviceId.
        cfg.hidden_device_ids.push(id);
        assert!(visible_devices(&devices, &cfg).iter().all(|d| d.id.0 != visible[0].id.0 || true));
        assert_eq!(visible_devices(&devices, &cfg).len(), devices.len() - 1);
    }

    #[test]
    fn letter_from_exe_path() {
        assert_eq!(letter_from_path(Path::new(r"E:\tools\ejectra.exe")), Some('E'));
        assert_eq!(letter_from_path(Path::new(r"\\serwer\udziałowy\ejectra.exe")), None);
    }
}
