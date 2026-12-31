//! Ejectra Core — logika domenowa bezpiecznego odłączania urządzeń przenośnych.
//!
//! Warstwa jest w pełni niezależna od systemu operacyjnego: model urządzeń, wybór po
//! literze/nazwie/etykicie, konfiguracja TOML, provider mock. Prawdziwe Win32 żyje w crate
//! `ejectra-windows` i wpina się przez trait [`DeviceProvider`].
//!
//! Filozofia (to samo co najlepsze wzorce z Safely Remove i Let Go):
//! * sukces odłączania zgłaszamy tylko, gdy system potwierdzi (`CR_SUCCESS`),
//! * przy wecie pokazujemy właścicieli blokad zamiast komunikatu „nie da się”,
//! * nigdy nie zamykamy cudzych uchwytów ani nie zabijamy procesów bez potwierdzenia.

pub mod config;
pub mod device;
pub mod error;
pub mod glob;
pub mod mock;
pub mod provider;
pub mod service;

// Najczęściej używane typy wygodnie pod korzeniem crate.
pub use config::{Config, ThemePref};
pub use device::{
    Device, DeviceId, DeviceKind, EjectOptions, EjectOutcome, LockOwner, LockSource, Volume,
};
pub use error::{Error, Result};
pub use mock::MockProvider;
pub use provider::DeviceProvider;
pub use service::{find_device, matches_query, visible_devices, DeviceQuery};
