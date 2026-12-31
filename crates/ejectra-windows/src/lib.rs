//! Ejectra Windows — implementacja providera oparta o publiczne API Win32.
//!
//! Świadomie BEZ crate `windows-rs` i BEZ własnego drivera jądrowego:
//! * cała powierzchnia FFI to kilkanaście funkcji z `kernel32`/`setupapi`/`cfgmgr32`/
//!   `rstrtmgr`/`user32`/`advapi32`, zadeklarowanych ręcznie i audytowalnie (moduł `platform`),
//! * wysuwanie robi sam Windows (`CM_Request_Device_EjectW` — ta sama ścieżka, którą używa
//!   natywne „Bezpieczne usuwanie sprzętu”), więc działają podpisane sterowniki producentów
//!   (disk.sys, storport.sys, usbhub.sys, uaspstor.sys…) bez żadnego dodatkowego drivera z naszej strony,
//! * brak `.sys` = brak wymogu certyfikatu EV/WHQL dla sterownika (podpisujemy tylko `.exe`;
//!   szczegóły w plan-dzialania.md, faza 7).
//!
//! Poza Windows (`#[cfg(not(windows))]`) crate zwraca `MockProvider`, dzięki czemu CLI i GUI
//! kompilują się i działają jako bezpieczne demo na Linuksie/macOS.

use ejectra_core::{Config, DeviceProvider};

#[cfg(windows)]
mod platform;

/// Nazwa aktywnej implementacji (do paska statusu GUI / diagnostyki CLI).
pub fn provider_kind() -> &'static str {
    #[cfg(windows)]
    {
        "windows"
    }
    #[cfg(not(windows))]
    {
        "mock"
    }
}

/// Tworzy providera zgodnego z konfiguracją użytkownika (m.in. `show_all_storage_devices`).
pub fn create_provider(config: &Config) -> Box<dyn DeviceProvider> {
    #[cfg(windows)]
    {
        Box::new(platform::WindowsProvider::new(
            config.show_all_storage_devices,
        ))
    }
    #[cfg(not(windows))]
    {
        let _ = config;
        Box::new(ejectra_core::MockProvider::new())
    }
}

/// Czy Windows jest ustawiony na motyw ciemny (GUI podąża za systemem, jak Let Go).
/// Poza Windows zwraca `true` (ciemny motyw demonstracyjny).
pub fn system_prefers_dark() -> bool {
    #[cfg(windows)]
    {
        platform::system_prefers_dark()
    }
    #[cfg(not(windows))]
    {
        true
    }
}
