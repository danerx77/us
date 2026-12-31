//! Provider demonstracyjny: trzy przykładowe urządzenia (pendrive, czytnik kart, dysk zewnętrzny).
//!
//! Używany: (a) w testach jednostkowych, (b) na systemach bez Windows (Linux/macOS) jako bezpieczne
//! demo GUI/CLI, (c) w trybie `--mock` na Windows do treningu bez ryzyka dla danych.
//! Zachowanie odłączania jest wierne kontraktowi: po `eject` urządzenie znika z listy i trafia na
//! listę „zatrzymanych”, skąd `return_device` przywraca je do listy. Jedno urządzenie jest
//! demonstracyjnie „zablokowane” przez Notepad++ — blokadę zdejmuje delikatne zamknięcie.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use crate::device::{
    Device, DeviceId, DeviceKind, EjectOptions, EjectOutcome, LockOwner, LockSource, Volume,
};
use crate::error::{Error, Result};
use crate::provider::DeviceProvider;

/// Stan wewnętrzny mocka.
pub struct MockProvider {
    devices: Mutex<Vec<Device>>,
    stopped: Mutex<Vec<Device>>,
    locks: Mutex<HashMap<String, Vec<LockOwner>>>,
}

impl MockProvider {
    /// Tworzy provider z przykładowymi urządzeniami.
    pub fn new() -> Self {
        let sandisk = Device {
            id: DeviceId("USBSTOR\\DISK&VEN_SANDISK&PROD_ULTRA&REV_1.00\\4C53000123099811&0".into()),
            display_name: "SanDisk Ultra (USB)".into(),
            vendor: Some("SanDisk".into()),
            product: Some("Ultra".into()),
            serial: Some("4C53000123099811".into()),
            kind: DeviceKind::UsbDisk,
            instance_id: Some(
                "USBSTOR\\DISK&VEN_SANDISK&PROD_ULTRA&REV_1.00\\4C53000123099811&0".into(),
            ),
            disk_number: Some(2),
            volumes: vec![Volume {
                letter: Some('E'),
                mount_point: None,
                label: "SANDISK_PL".into(),
                filesystem: "exFAT".into(),
                total_bytes: 64 * 1024 * 1024 * 1024,
                free_bytes: 41 * 1024 * 1024 * 1024,
            }],
            removable: true,
            media_present: true,
        };

        let reader = Device {
            id: DeviceId("USBSTOR\\DISK&VEN_GENERIC&PROD_STORAGE_DEVICE&REV_9741\\000000000974&0".into()),
            display_name: "Generic Storage (czytnik kart)".into(),
            vendor: Some("Generic".into()),
            product: Some("Storage Device".into()),
            serial: Some("000000000974".into()),
            kind: DeviceKind::UsbCardReader,
            instance_id: Some(
                "USBSTOR\\DISK&VEN_GENERIC&PROD_STORAGE_DEVICE&REV_9741\\000000000974&0".into(),
            ),
            disk_number: Some(3),
            volumes: vec![Volume {
                letter: Some('F'),
                mount_point: None,
                label: String::new(),
                filesystem: "FAT32".into(),
                total_bytes: 32 * 1024 * 1024 * 1024,
                free_bytes: 31 * 1024 * 1024 * 1024,
            }],
            removable: true,
            media_present: true,
        };

        let wd = Device {
            id: DeviceId("USBSTOR\\DISK&VEN_WDC&PROD_WD_ELEMENTS_2621&REV_1021\\5758393141413030&0".into()),
            display_name: "WD Elements (USB)".into(),
            vendor: Some("WDC".into()),
            product: Some("WD Elements 2621".into()),
            serial: Some("5758393141413030".into()),
            kind: DeviceKind::UsbDisk,
            instance_id: Some(
                "USBSTOR\\DISK&VEN_WDC&PROD_WD_ELEMENTS_2621&REV_1021\\5758393141413030&0".into(),
            ),
            disk_number: Some(4),
            volumes: vec![
                Volume {
                    letter: Some('G'),
                    mount_point: None,
                    label: "Backup".into(),
                    filesystem: "NTFS".into(),
                    total_bytes: 2 * 1024 * 1024 * 1024 * 1024,
                    free_bytes: 1_200_000_000_000,
                },
                Volume {
                    letter: Some('H'),
                    mount_point: None,
                    label: "Archiwum".into(),
                    filesystem: "NTFS".into(),
                    total_bytes: 500 * 1024 * 1024 * 1024,
                    free_bytes: 480 * 1024 * 1024 * 1024,
                },
            ],
            removable: true,
            media_present: true,
        };

        let mut locks = HashMap::new();
        locks.insert(
            reader.id.0.clone(),
            vec![LockOwner {
                pid: 4212,
                process_name: "Notepad++.exe".into(),
                path: Some(PathBuf::from(r"F:\notatki\plan.txt")),
                source: LockSource::RestartManager,
                can_close_gracefully: true,
                process_started_at: Some(
                    SystemTime::now() - Duration::from_secs(60 * 60),
                ),
            }],
        );

        MockProvider {
            devices: Mutex::new(vec![sandisk, reader, wd]),
            stopped: Mutex::new(Vec::new()),
            locks: Mutex::new(locks),
        }
    }

    fn take_device(&self, id: &DeviceId) -> Option<Device> {
        let mut devices = self.devices.lock().unwrap();
        let pos = devices.iter().position(|d| &d.id == id)?;
        Some(devices.remove(pos))
    }
}

impl Default for MockProvider {
    fn default() -> Self {
        MockProvider::new()
    }
}

impl DeviceProvider for MockProvider {
    fn discover(&self) -> Result<Vec<Device>> {
        Ok(self.devices.lock().unwrap().clone())
    }

    fn eject(&self, id: &DeviceId, _opts: &EjectOptions) -> Result<EjectOutcome> {
        // W mocku blokada czytnika kart jest udawana do czasu jej zdjęcia (patrz close_locking_app):
        // odwzorowuje to prawdziwy przepływ „weto → pokaż właścicieli → zamknij → ponów”.
        let blocked = self
            .locks
            .lock()
            .unwrap()
            .get(&id.0)
            .is_some_and(|v| !v.is_empty());
        if blocked {
            return Err(Error::Vetoed {
                veto_type: "WindowsApp".into(),
                veto_name: "Notepad++.exe".into(),
            });
        }
        match self.take_device(id) {
            Some(device) => {
                self.stopped.lock().unwrap().push(device);
                Ok(EjectOutcome { device_id: id.clone() })
            }
            None => Err(Error::NotFound(id.to_string())),
        }
    }

    fn return_device(&self, id: &DeviceId) -> Result<()> {
        let mut stopped = self.stopped.lock().unwrap();
        let pos = stopped
            .iter()
            .position(|d| &d.id == id)
            .ok_or_else(|| Error::NotFound(id.to_string()))?;
        let device = stopped.remove(pos);
        drop(stopped);
        self.devices.lock().unwrap().push(device);
        Ok(())
    }

    fn locks(&self, id: &DeviceId) -> Result<Vec<LockOwner>> {
        Ok(self
            .locks
            .lock()
            .unwrap()
            .get(&id.0)
            .cloned()
            .unwrap_or_default())
    }

    fn close_locking_app(&self, owner: &LockOwner) -> Result<()> {
        for owners in self.locks.lock().unwrap().values_mut() {
            owners.retain(|o| !(o.pid == owner.pid && o.process_name == owner.process_name));
        }
        Ok(())
    }

    fn terminate_owner(&self, owner: &LockOwner, confirmed: bool) -> Result<()> {
        if !confirmed {
            return Err(Error::NotPermitted(
                "zakończenie procesu wymaga potwierdzenia użytkownika".into(),
            ));
        }
        self.close_locking_app(owner)
    }

    fn stopped_devices(&self) -> Vec<Device> {
        self.stopped.lock().unwrap().clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eject_then_return_restores_device() {
        let provider = MockProvider::new();
        let devices = provider.discover().unwrap();
        let sandisk = devices[0].id.clone();

        provider.eject(&sandisk, &EjectOptions::default()).unwrap();
        assert!(provider.discover().unwrap().iter().all(|d| d.id != sandisk));
        assert_eq!(provider.stopped_devices().len(), 1);

        provider.return_device(&sandisk).unwrap();
        assert!(provider.discover().unwrap().iter().any(|d| d.id == sandisk));
        assert!(provider.stopped_devices().is_empty());
    }

    #[test]
    fn blocked_device_reports_veto_until_lock_released() {
        let provider = MockProvider::new();
        let reader = provider
            .discover()
            .unwrap()
            .into_iter()
            .find(|d| d.kind == DeviceKind::UsbCardReader)
            .unwrap();
        let err = provider.eject(&reader.id, &EjectOptions::default()).unwrap_err();
        assert!(matches!(err, Error::Vetoed { .. }), "było: {err:?}");

        let owners = provider.locks(&reader.id).unwrap();
        assert_eq!(owners.len(), 1);
        provider.close_locking_app(&owners[0]).unwrap();
        assert!(provider.eject(&reader.id, &EjectOptions::default()).is_ok());
    }

    #[test]
    fn terminate_requires_confirmation() {
        let provider = MockProvider::new();
        let owner = LockOwner {
            pid: 4212,
            process_name: "Notepad++.exe".into(),
            path: None,
            source: LockSource::RestartManager,
            can_close_gracefully: true,
            process_started_at: None,
        };
        assert!(matches!(
            provider.terminate_owner(&owner, false),
            Err(Error::NotPermitted(_))
        ));
    }
}
