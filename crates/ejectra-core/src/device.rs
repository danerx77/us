//! Model domenowy: urządzenia przenośne, ich wolumeny oraz procesy blokujące.
//!
//! Zasady nazewnictwa i stabilności:
//! * `DeviceId` jest stabilny w obrębie instalacji: preferujemy identyfikator instancji PnP
//!   (np. `USBSTOR\DISK&VEN_SANDISK&PROD_ULTRA&REV_1.00\<serial>&0`),
//!   w drugiej kolejności kompozycję producent/model/serial. Numer dysku (`disk_number`)
//!   jest stabilny tylko w obrębie bieżącej sesji (wg dokumentacji Microsoft dla
//!   `STORAGE_DEVICE_NUMBER`) — służy do grupowania partycji, nigdy jako trwały klucz zapisu.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::PathBuf;
use std::time::SystemTime;

/// Trwały identyfikator urządzenia (patrz uwagi modułu).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DeviceId(pub String);

impl fmt::Display for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<String> for DeviceId {
    fn from(value: String) -> Self {
        DeviceId(value)
    }
}

impl From<&str> for DeviceId {
    fn from(value: &str) -> Self {
        DeviceId(value.to_owned())
    }
}

/// Rodzaj urządzenia przenośnego — wpływa na ikonę i domyślną strategię odłączania.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeviceKind {
    /// Pamięć USB / dysk USB zgłaszany jako dysk.
    UsbDisk,
    /// Czytnik kart: wysuwamy nośnik (`IOCTL_STORAGE_EJECT_MEDIA`), a nie czytnik.
    UsbCardReader,
    /// Dysk SATA/eSATA (hot-plug) — bez USB.
    SataDisk,
    /// FireWire (IEEE 1394) — historycznie obsługiwany przez Safely Remove / Zentimo.
    FirewireDisk,
    /// Napęd optyczny — poza zakresem v1 (świadoma decyzja; patrz porownania.md).
    Optical,
    /// Nie rozpoznano magistrali; liczy się flaga `removable`.
    Unknown,
}

impl DeviceKind {
    /// Etykieta po polsku (UI PL jest językiem głównym projektu).
    pub fn label_pl(&self) -> &'static str {
        match self {
            DeviceKind::UsbDisk => "Dysk USB",
            DeviceKind::UsbCardReader => "Czytnik kart",
            DeviceKind::SataDisk => "Dysk SATA/eSATA",
            DeviceKind::FirewireDisk => "Dysk FireWire",
            DeviceKind::Optical => "Napęd optyczny",
            DeviceKind::Unknown => "Urządzenie przenośne",
        }
    }

    /// Znak ikoniczny używany w prostym UI (bez zewnętrznych zasobów graficznych w v1).
    pub fn glyph(&self) -> &'static str {
        match self {
            DeviceKind::UsbDisk | DeviceKind::SataDisk | DeviceKind::FirewireDisk => "🖴",
            DeviceKind::UsbCardReader => "💾",
            DeviceKind::Optical => "💿",
            DeviceKind::Unknown => "▣",
        }
    }
}

/// Jeden wolumen (partycja) urządzenia: litera dysku lub punkt montowania w folderze.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Volume {
    /// Litera dysku (`E`) albo `None` dla wolumenu bez litery / zamontowanego w folderze.
    pub letter: Option<char>,
    /// Ścieżka montowania, np. `C:\USB\pendrive` (gdy brak litery).
    pub mount_point: Option<PathBuf>,
    /// Etykieta wolumenu (z `GetVolumeInformationW`), może być pusta.
    pub label: String,
    /// System plików: NTFS / exFAT / FAT32…
    pub filesystem: String,
    /// Pojemność całkowita w bajtach (0 = nieznana / brak nośnika).
    pub total_bytes: u64,
    /// Wolne miejsce w bajtach.
    pub free_bytes: u64,
}

impl Volume {
    /// Ścieżka korzenia do otwarcia w Eksploratorze / przekazania Restart Managerowi.
    pub fn root_path(&self) -> Option<PathBuf> {
        if let Some(letter) = self.letter {
            return Some(PathBuf::from(format!(r"{letter}:\")));
        }
        self.mount_point.clone()
    }

    /// Udział zajętego miejsca 0.0..=1.0 (0.0 gdy pojemność nieznana).
    pub fn used_fraction(&self) -> f32 {
        if self.total_bytes == 0 {
            return 0.0;
        }
        let used = self.total_bytes.saturating_sub(self.free_bytes);
        (used as f32) / (self.total_bytes as f32)
    }
}

/// Urządzenie przenośne (dysk fizyczny z partycjami grupowanymi w jedną pozycję menu —
/// dokładnie tak, jak robią to Safely Remove i USB Disk Ejector przy wielu partycjach).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    /// Stabilny identyfikator (PnP instance id albo kompozycja producent/model/serial).
    pub id: DeviceId,
    /// Nazwa wyświetlana użytkownikowi (po zastosowaniu nadpisań z konfiguracji).
    /// Domyślnie: etykieta wolumenu → produkt → producent → „USB Mass Storage Device”.
    pub display_name: String,
    /// Producent z deskryptora `STORAGE_DEVICE_DESCRIPTOR` (VendorId).
    pub vendor: Option<String>,
    /// Model z deskryptora (ProductId).
    pub product: Option<String>,
    /// Numer seryjny urządzenia (jeśli deskryptor go udostępnia).
    pub serial: Option<String>,
    /// Rodzaj urządzenia (ikona + strategia wysuwania).
    pub kind: DeviceKind,
    /// Identyfikator instancji PnP (Windows) — potrzebny do `CM_Request_Device_EjectW`
    /// i powrotu urządzenia. `None` poza Windows / dla mocka bez instancji.
    pub instance_id: Option<String>,
    /// Numer dysku fizycznego (z `STORAGE_DEVICE_NUMBER`). Stabilny tylko w sesji;
    /// używany do grupowania partycji tego samego dysku. Nigdy nie zapisujemy go jako klucza trwałego.
    pub disk_number: Option<u32>,
    /// Wolumeny (partycje) tego urządzenia.
    pub volumes: Vec<Volume>,
    /// Czy sterownik zgłasza urządzenie jako wymienne (`STORAGE_DEVICE_REMOVABLE_PROPERTY`).
    pub removable: bool,
    /// Czy nośnik jest obecny (dla czytników kart bez karty = `false`; pozycja pokazywana szaro).
    pub media_present: bool,
}

impl Device {
    /// Litery dysków jako czytelny napis, np. `E:` albo `E:, F:`.
    pub fn letters_label(&self) -> String {
        let letters: Vec<String> = self
            .volumes
            .iter()
            .filter_map(|v| v.letter)
            .map(|c| format!("{c}:"))
            .collect();
        if letters.is_empty() {
            self.volumes
                .iter()
                .find_map(|v| v.mount_point.as_ref())
                .map(|p| p.display().to_string())
                .unwrap_or_default()
        } else {
            letters.join(", ")
        }
    }

    /// Suma pojemności wszystkich wolumenów.
    pub fn total_bytes(&self) -> u64 {
        self.volumes.iter().map(|v| v.total_bytes).sum()
    }

    /// Pierwszy wolumen z literą (do otwarcia Eksploratora / komunikatów).
    pub fn primary_volume(&self) -> Option<&Volume> {
        self.volumes
            .iter()
            .find(|v| v.letter.is_some())
            .or_else(|| self.volumes.first())
    }

    /// Nazwa „techniczna” bez nadpisań użytkownika: model producenta albo etykieta.
    pub fn technical_name(&self) -> String {
        match (&self.vendor, &self.product) {
            (Some(v), Some(p)) if !p.trim().is_empty() => format!("{v} {p}").trim().to_owned(),
            (_, Some(p)) if !p.trim().is_empty() => p.clone(),
            (Some(v), _) if !v.trim().is_empty() => v.clone(),
            _ => self
                .primary_volume()
                .map(|v| v.label.clone())
                .filter(|l| !l.trim().is_empty())
                .unwrap_or_else(|| "USB Mass Storage Device".to_owned()),
        }
    }
}

/// Skąd wiemy o blokadzie (wpływa na opis UI i pewność wyniku).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LockSource {
    /// Restart Manager (`RmGetList`) — publiczne, zalecane API.
    RestartManager,
    /// Natywna tabela uchwytów (`SystemExtendedHandleInformation`) — nieudokumentowany układ,
    /// zawsze raportowany jako wynik „best effort” (patrz AGENTS.md).
    NativeHandleTable,
    /// Okno Eksploratora przypisane do wolumenu.
    ExplorerWindow,
}

impl LockSource {
    /// Etykieta PL do UI.
    pub fn label_pl(&self) -> &'static str {
        match self {
            LockSource::RestartManager => "Restart Manager",
            LockSource::NativeHandleTable => "tabela uchwytów (best effort)",
            LockSource::ExplorerWindow => "okno Eksploratora",
        }
    }
}

/// Proces (albo okno Eksploratora) trzymający otwarty plik na urządzeniu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockOwner {
    /// PID właściciela (0 dla okna Eksploratora bez procesu — w praktyce explorer.exe ma PID).
    pub pid: u32,
    /// Nazwa aplikacji (z Restart Managera: `strAppName`; inaczej nazwa procesu).
    pub process_name: String,
    /// Ścieżka otwartego pliku, jeśli znana (Restart Manager jej nie zwraca — jest `None`).
    pub path: Option<PathBuf>,
    /// Źródło informacji.
    pub source: LockSource,
    /// Czy właściciel ma główne okno i można do niego wysłać `WM_CLOSE` (delikatne zamknięcie).
    pub can_close_gracefully: bool,
    /// Moment startu procesu — broni przed „ponownym użyciem PID” przy kończeniu procesu
    /// (PID mógł zostać przydzielony innemu programowi między skanowaniem a działaniem).
    /// `None` = nieznany (Restart Manager go podaje; nieznany PID = zakaz force-kill w GUI).
    pub process_started_at: Option<SystemTime>,
}

/// Opcje wysuwania urządzenia.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EjectOptions {
    /// Po wysunięciu odciąć zasilanie portu / wyłączyć devnode (jak „Power off drives on stopping”
    /// w Safely Remove). Wymaga zwykle administratora i wsparcia drivera — domyślnie wyłączone.
    pub power_off: bool,
    /// Wysuń tylko nośnik (karty pamięci), nie całe urządzenie (czytnik zostaje w systemie).
    pub eject_media_only: bool,
    /// Wysuń całe urządzenie nawet dla czytnika kart (domyślnie czytnik wysuwa tylko kartę,
    /// jak `/EJECTCARD` w USB Disk Ejector). Ma sens tylko przy `eject_media_only == false`.
    pub eject_entire_device: bool,
}

/// Wynik udanego odłączenia. Sukces zwracamy wyłącznie po `CR_SUCCESS` z
/// `CM_Request_Device_EjectW` (albo udanym `IOCTL_STORAGE_EJECT_MEDIA`) — nigdy „na oko”.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EjectOutcome {
    /// Odłączone urządzenie.
    pub device_id: DeviceId,
}
