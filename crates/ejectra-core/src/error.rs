//! Typy błędów rdzenia.
//!
//! Złote zasady (patrz AGENTS.md):
//! * Nigdy nie udajemy sukcesu — błąd od Windows (`CR_REMOVE_VETOED`, `ERROR_ACCESS_DENIED` itd.)
//!   jest przekazywany w górę wraz z kontekstem, a nie ukrywany.
//! * `Vetoed` jest informacją dla użytkownika („co blokuje urządzenie”), a nie awarią programu.

use thiserror::Error;

/// Wynik operacji w rdzeniu.
pub type Result<T> = std::result::Result<T, Error>;

/// Błędy tej warstwy są niezależne od platformy (brak `windows::*`).
#[derive(Debug, Error)]
pub enum Error {
    /// Nie znaleziono urządzenia pasującego do zapytania (litera / nazwa / etykieta / mountpoint).
    #[error("nie znaleziono urządzenia: {0}")]
    NotFound(String),

    /// Windows odmówił usunięcia urządzenia (drivery lub aplikacje nałożyły weto).
    /// To jest odpowiednik okna „The device cannot be stopped right now. Why?” z Safely Remove:
    /// polecenie `locks` / panel blokad pokazuje właścicieli.
    #[error("urządzenie jest używane i nie może zostać odłączone. Weto: typ={veto_type}, blokuje={veto_name}")]
    Vetoed {
        /// Czytelny typ weta z `PNP_VETO_TYPE` (vendor layer), np. `WindowsApp`, `OutstandingOpen`.
        veto_type: String,
        /// Nazwa zwrócona przez PnP (zwykle nazwa aplikacji lub drivera blokującego).
        veto_name: String,
    },

    /// Brak uprawnień — typowo: operacja wymaga administratora (np. wyłączanie urządzenia / power-off).
    /// Kod to Win32 `GetLastError()` albo kod `CR_*` z cfgmgr32, rozróżnialny po komunikacie.
    #[error("brak uprawnień (kod {code}); spróbuj uruchomić Ejectrę jako administrator")]
    AccessDenied {
        /// Kod błędu Win32 (`ERROR_ACCESS_DENIED` = 5) lub `CR_ACCESS_DENIED`.
        code: u32,
    },

    /// Operacja celowo zablokowana przez zabezpieczenie (np. zakończenie procesu bez potwierdzenia).
    #[error("operacja niedozwolona: {0}")]
    NotPermitted(String),

    /// Bieżąca platforma / urządzenie nie obsługuje tej operacji (np. mock na Linuksie).
    #[error("operacja nieobsługiwana: {0}")]
    Unsupported(String),

    /// Surowy błąd Win32/CR_* wraz z komunikatem systemowym.
    #[error("błąd Win32 {code}: {message}")]
    Win32 {
        /// `GetLastError()` albo kod konfiguracji (`CR_*`).
        code: u32,
        /// Komunikat z `FormatMessageW` (albo opis utworzony lokalnie dla kodów `CR_*`).
        message: String,
    },

    /// Błąd wejścia/wyjścia (np. zapis konfiguracji).
    #[error(transparent)]
    Io(#[from] std::io::Error),

    /// Inny błąd domenowy z gotowym komunikatem (CLI/GUI wyświetla go 1:1).
    #[error("{0}")]
    Other(String),
}

impl Error {
    /// Wygodny konstruktor błędu Win32 z kodu i komunikatu systemowego.
    pub fn win32(code: u32, message: impl Into<String>) -> Self {
        Error::Win32 {
            code,
            message: message.into(),
        }
    }
}
