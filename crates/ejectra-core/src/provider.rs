//! Kontrakt providera urządzeń — jedyny punkt styku logiki z systemem operacyjnym.
//!
//! Implementacje: `ejectra-windows` (Win32 FFI) oraz `MockProvider` (testy, demo, inne systemy).
//! GUI i CLI znają wyłącznie ten trait; cała „magia” Win32 jest schowana za nim.

use crate::device::{Device, DeviceId, EjectOptions, EjectOutcome, LockOwner};
use crate::error::Result;

/// Wykrywanie, odłączanie, przywracanie oraz inspekcja blokad urządzeń przenośnych.
pub trait DeviceProvider: Send + Sync {
    /// Aktualna lista urządzeń przenośnych (z grupowaniem partycji jednego dysku).
    fn discover(&self) -> Result<Vec<Device>>;

    /// Bezpiecznie odłącza urządzenie. Sukces tylko po potwierdzeniu przez system
    /// (`CR_SUCCESS` / udany `IOCTL_STORAGE_EJECT_MEDIA`); weto drivera/aplikacji
    /// wraca jako [`crate::Error::Vetoed`], a nie jako pozorny sukces.
    fn eject(&self, id: &DeviceId, opts: &EjectOptions) -> Result<EjectOutcome>;

    /// Przywraca urządzenie poprzednio odłączone przez tę instancję programu
    /// („Return device back” z Safely Remove): urządzenie wciąż tkwi w porcie,
    /// więc wraca do systemu bez fizycznego przekładania wtyczki.
    fn return_device(&self, id: &DeviceId) -> Result<()>;

    /// Procesy blokujące odłączenie (Restart Manager w v1).
    /// Pusta lista znaczy „nic nie wykryto”, a nie „gwarantujemy, że nic nie blokuje”
    /// (pliki mapowane w pamięci i uchwyty jądrowe mogą być niewidoczne — patrz AGENTS.md).
    fn locks(&self, id: &DeviceId) -> Result<Vec<LockOwner>>;

    /// Delikatnie prosi aplikację o zamknięcie (`WM_CLOSE` do głównego okna).
    /// Nigdy nie zabija procesu ani nie zamyka cudzych uchwytów na siłę.
    fn close_locking_app(&self, owner: &LockOwner) -> Result<()> {
        let _ = owner;
        Err(crate::Error::Unsupported(
            "delikatne zamykanie nie jest obsługiwane przez tego providera".into(),
        ))
    }

    /// Kończy proces blokujący — wyłącznie po jednoznacznym potwierdzeniu użytkownika
    /// oraz weryfikacji tożsamości PID (czas startu procesu; implementacja Win32).
    /// `confirmed == false` zawsze kończy się błędem `NotPermitted` (brama bezpieczeństwa w kodzie,
    /// niezależna od tego, co zrobi GUI).
    fn terminate_owner(&self, owner: &LockOwner, confirmed: bool) -> Result<()> {
        let _ = owner;
        if !confirmed {
            return Err(crate::Error::NotPermitted(
                "zakończenie procesu wymaga potwierdzenia użytkownika".into(),
            ));
        }
        Err(crate::Error::Unsupported(
            "kończenie procesów nie jest obsługiwane przez tego providera".into(),
        ))
    }

    /// Przełącza w locie opcję „pokaż wszystkie urządzenia magazynowe”
    /// (także stacjonarne dyski SATA/NVMe). Implementacje bez tej opcji ignorują wywołanie.
    fn set_show_all_storage_devices(&mut self, _show_all: bool) {}

    /// Urządzenia odłączone w tej sesji, które można przywrócić (`return_device`).
    fn stopped_devices(&self) -> Vec<Device> {
        Vec::new()
    }
}
