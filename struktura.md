# Struktura projektu Ejectra

Ejectra = ultra-nowoczesny odpowiednik USB Safely Remove, napisany w Rust.
Ten dokument jest mapą repozytorium: co gdzie leży, jak płynie komunikacja
i jakimi mechanizmami Windows naprawdę działa odłączanie, inspekcja blokad,
sterowniki oraz podpisywanie. (Porównanie z konkurencją: `porownania.md`.
Harmonogram: `plan-dzialania.md`. Zasady pracy: `AGENTS.md`.)

---

## 1. Drzewo repozytorium

```text
us/
├─ Cargo.toml                    # workspace + profile release + wersje zależności
├─ build.bat                     # Windows: instaluje brakujący Rust/VS Build Tools, buduje release EXE (z ikoną) do dist\ + ZIP
├─ README.md                     # start, funkcje, CLI, build
├─ AGENTS.md                     # instrukcje dla agentów/deweloperów
├─ struktura.md                  # TEN dokument
├─ porownania.md                 # analiza konkurencji (nazwa ASCII — bezpieczna na Windows)
├─ plan-dzialania.md             # fazy projektu z kryteriami wyjścia
├─ docs/
│  └─ podpisywanie.md            # Authenticode, Trusted Signing, sterowniki/WHQL
├─ scripts/
│  ├─ build-release.ps1          # cargo build --release + portable ZIP + SHA256
│  └─ sign.ps1                   # podpisywanie binariów (Local / Trusted Signing)
├─ .github/workflows/ci.yml      # test+build Windows; test core/CLI na Linuxie (mock)
├─ crates/
│  ├─ ejectra-core/              # LOGIKA (bez Windows)
│  │  ├─ src/lib.rs              # re-eksporty API crate'a
│  │  ├─ src/device.rs           # Device, Volume, LockOwner, EjectOptions, DeviceKind
│  │  ├─ src/provider.rs         # trait DeviceProvider (kontrakt!)
│  │  ├─ src/error.rs            # Error: NotFound/Vetoed/AccessDenied/Win32/...
│  │  ├─ src/service.rs          # find_device (litera/nazwa/etykieta/mountpoint), nadpisania
│  │  ├─ src/glob.rs             # dopasowanie wzorców `*` (semantyka USB Disk Ejector)
│  │  ├─ src/config.rs           # Config (TOML): hotkey, motyw, autorun, nazwy urządzeń
│  │  └─ src/mock.rs             # MockProvider: 3 demonstracyjne urządzenia + blokada
│  ├─ ejectra-windows/           # WIN32 (tylko tu mieszka FFI)
│  │  ├─ src/lib.rs              # create_provider(), provider_kind(), system_prefers_dark()
│  │  └─ src/platform.rs         # pełna implementacja: SetupAPI, cfgmgr32, IOCTL, RM, user32
│  └─ ejectra-cli/               # bin: ejectra-cli (list/eject/locks/return)
│     └─ src/main.rs
└─ apps/
   └─ ejectra/                   # bin: ejectra (GUI egui)
      ├─ build.rs                # osadza ikonę + wersję w exe (winres, tylko Windows)
      ├─ ejectra.ico             # ikona aplikacji 16–256 (scripts/generate_icon.py)
      ├─ src/main.rs             # aplikacja + worker + panele UI
      ├─ src/tray.rs             # ikona zasobnika (izolowany adapter tray-icon)
      ├─ src/hotkey.rs           # globalny gorący klawisz (izolowany adapter global-hotkey)
      └─ src/icon.rs             # proceduralne ikony RGBA (zasobnik + okno)
```

### Reguły granic (warstwowość)

```text
apps/ejectra (GUI) ─┐
                    ├─> ejectra-core (model+trait+config) <─ ejectra-windows (Win32 FFI)
crates/ejectra-cli ─┘        ▲
                             └─ GUI/CLI znają WYŁĄCZNIE trait DeviceProvider
```

* GUI i CLI **nigdy** nie wywołują Win32 bezpośrednio. Każda operacja systemowa idzie przez
  `DeviceProvider` — w GUI dodatkowo przez wątek workera (UI nie czeka na sterowniki).
* Poza Windows `ejectra-windows` zwraca `MockProvider`, więc GUI/CLI kompilują się
  i działają jako bezpieczne demo na Linuksie/macOS, a testy core chodzą wszędzie.

---

## 2. Model danych (ejectra-core)

```text
Device
 ├─ id: DeviceId            // stabilny: instance ID PnP > vendor-product-serial > disk-N (sesyjny)
 ├─ display_name            // nazwa użytkownika (nadpisywalna w configu: custom_device_names)
 ├─ vendor / product / serial
 ├─ kind: UsbDisk | UsbCardReader | SataDisk | FirewireDisk | Optical | Unknown
 ├─ instance_id: Option<String>   // PnP (Windows) — klucz do CM_*
 ├─ disk_number: Option<u32>      // tylko grupowanie w sesji; NIE trwały identyfikator
 ├─ volumes: Vec<Volume>          // partycje: litera | mountpoint, etykieta, FS, pojemność
 ├─ removable: bool               // STORAGE_DEVICE_REMOVABLE_PROPERTY / typ dysku
 └─ media_present: bool           // czytnik bez karty = false (v1: taki wolumen pomijamy — patrz faza 2)

Volume { letter, mount_point, label, filesystem, total_bytes, free_bytes }

LockOwner { pid, process_name, path?, source: RestartManager|NativeHandleTable|ExplorerWindow,
            can_close_gracefully, process_started_at? }   // started_at broni przed reuse PID

Config (TOML) { hotkey, theme: System|Dark|Light, show_all_storage_devices,
                power_off_on_eject, minimize_to_tray, refresh_interval_secs,
                hidden_device_ids[], custom_device_names{}, autorun[] }
```

Identyfikacja urządzenia (kolejność trwałości):

1. **Instance ID PnP** (`USBSTOR\DISK&VEN_…\…`) — stabilne między restartami, potrzebne do `CM_*`.
2. **Kompozycja vendor-product-serial** — gdy brak instance ID.
3. **Numer dysku** — Microsoft dokumentuje go jako stabilny tylko do restartu/odpięcia;
   używamy go wyłącznie do grupowania partycji w bieżącej sesji, nigdy jako klucza w konfiguracji.

---

## 3. Wykrywanie urządzeń (WindowsProvider::discover)

```
dla każdej litery A–Z:
  GetDriveTypeW(X:\) == DRIVE_REMOVABLE(2) lub DRIVE_FIXED(3)
    (sieciowe(4)/optyczne(5) poza zakresem v1)
  └─ otwórz \\.\X:  (GENERIC_READ|WRITE → fallback READ → FILE_READ_ATTRIBUTES)
       ├─ IOCTL_STORAGE_QUERY_PROPERTY(StorageDeviceRemovableProperty) → removable?
       │    nie i show_all == false → pomiń (chroni dysk systemowy przed menu zasobnika)
       ├─ IOCTL_STORAGE_QUERY_PROPERTY(StorageDeviceProperty) → deskryptor:
       │    VendorId/ProductId/SerialNumber/DeviceType (parsowany ręcznie, czysta funkcja)
       ├─ GetVolumeInformationW → etykieta, FS, serial wolumenu
       ├─ GetDiskFreeSpaceExW   → pojemność / wolne miejsce
       └─ IOCTL_STORAGE_GET_DEVICE_NUMBER → numer dysku fizycznego

równolegle (raz na przebieg): SetupAPI/GUID_DEVINTERFACE_DISK
  dla każdego interfejsu dysku: ścieżka → IOCTL_STORAGE_GET_DEVICE_NUMBER
  → mapa { numer dysku → instance ID }   (SetupDiGetDeviceInstanceIdW)

grupowanie: wolumeny o tym samym numerze dysku = JEDNO urządzenie (jedna pozycja menu)
klasyfikacja kind: heurystyka nazwy (CARD/READER/„Generic Storage Device”+USBSTOR → czytnik;
  dysk USB z instance USBSTOR → UsbDisk; inaczej Unknown)
```

Ograniczenie v1 (świadome): pusty czytnik kart bez nośnika nie otwiera wolumenu → nie pojawia się
na liście. Pełna enumeracja czytników przez sam SetupAPI (bez wolumenu) to faza 2 planu.

Kody IOCTL nie są wpisywane „z palca” — liczy je `ctl_code()` dokładnie jak `CTL_CODE`
z `winioctl.h`: `GET_DEVICE_NUMBER = 0x2D1080`, `QUERY_PROPERTY = 0x2D1400`,
`EJECT_MEDIA = 0x2D4808`, `FSCTL_LOCK_VOLUME = 0x90018` itd. (test jednostkowy pilnuje wartości).

---

## 4. Odłączanie urządzenia (eject) — serce programu

```
eject(id, opts):
  device = fresh_device(id)          // rewalidacja: świeże discover + dopasowanie po instance ID
  │
  ├─ opts.power_off ─────────────────► CM_Disable_DevNode(devnode, CM_DISABLE_ABSOLUTE)
  │                                      (odpowiednik „power off on stopping”; zwykle admin)
  ├─ czytnik kart (domyślnie) ───────► eject_media():
  │     FSCTL_LOCK_VOLUME → FSCTL_DISMOUNT_VOLUME → IOCTL_STORAGE_EJECT_MEDIA
  │     (niepowodzenie → FSCTL_UNLOCK_VOLUME + błąd systemowy; czytnik zostaje w systemie)
  └─ dysk z instance ID ─────────────► eject_via_pnp():
        devnode = CM_Locate_DevNodeW(instance_id)
        CM_Request_Device_EjectW(devnode, &veto_type, veto_name[260], 260, 0)
          ├─ CR_SUCCESS (0)        → sukces (dopiero teraz raportujemy „możesz wyjąć”)
          ├─ CR_REMOVE_VETOED      → Error::Vetoed { typ PNP_VETO_*, nazwa z bufora }
          │    (WindowsApp / OutstandingOpen / WindowsService / Driver / ...)
          └─ inny CR_*             → Error::Win32 / AccessDenied (CR_ACCESS_DENIED)
  na sukcesie: migawka urządzenia → lista „stopped” (do return_device)
```

Dlaczego `CM_Request_Device_EjectW`? To ta sama, „klasowa” ścieżka PnP, której używa natywne
*Bezpieczne usuwanie sprzętu* i statusu z drivera (storport/usbhub/uasp…) — dzięki temu:

* działają **podpisane sterowniki producentów** bez żadnego dodatkowego sterownika z naszej strony;
* drivery mogą **zawetować** usunięcie (otwarte uchwyty, trwający zapis) i dostajemy powód;
* nie zgadujemy: sukces = `CR_SUCCESS`, wszystko inne = komunikat z kontekstem.

**Decyzja „usuń” vs „wyłącz” (planowana — faza 3, lekcja Zentimo/SATA):** część kontrolerów SATA
hot-plug nie wspiera safe-removal i `CM_Request_Device_EjectW` jest odrzucane mimo braku blokad plików.
Dla takich urządzeń jedyną drogą jest wyłączenie devnode (`CM_Disable_DevNode` + `CM_DISABLE_ABSOLUTE`,
jak przy power-off) z automatycznym włączeniem przy następnym podłączeniu. Strategia ma być wykrywana
per urządzenie i raportowana uczciwie (wyłączenie ≠ wysunięcie) — nigdy nie zgłaszamy sukcesu zwykłego
ejecta, gdy zadziałał fallback.

Tryb nieinteraktywny/zdalny może wymagać przywileju `SeLoadDriverPrivilege` — wtedy zwracamy
`AccessDenied` (CLI kod wyjścia 4, GUI podpowiedź „uruchom jako administrator”).
Odłączanie przez PnP jest **synchroniczne** (sterownik może flushować zapis) — dlatego GUI wykonuje
je w workerze, a CLI po prostu blokująco czeka (poprawnie, kosztem czasu).

### Przywracanie urządzenia (return)

Urządzenie odłączone, ale wciąż fizycznie w porcie, jest w PnP „phantom”. Przywracamy je:

```
CM_Locate_DevNodeW(instance_id, flags normalny→phantom)
  → CM_Enable_DevNode(devnode)
  → plan B: CM_Get_Parent + CM_Reenumerate_DevNode(parent)  (urządzenie zgłasza się od nowa)
```

### Wysuwanie karty vs całego urządzenia

* Domyślnie czytnik kart wysuwa **nośnik** (`--media-only` / typ czytnika), czytnik zostaje.
  Odpowiednik `/EJECTCARD` z USB Disk Ejector.
* `--entire-device` wysuwa cały devnode czytnika (zniknie do replug). Opcja świadoma.

---

## 5. Inspekcja blokad (locks) i zamykanie

```
locks(id):
  ścieżki korzeni wolumenów (E:\, …)
  → RmStartSession → RmRegisterResources(ścieżki) → RmGetList (2 przebiegi: liczba, dane)
  → LockOwner[] (nazwa aplikacji, PID, czas startu procesu; BEZ ścieżki pliku — RM jej nie zwraca)
  → filtr: własny PID pomijany; typy aplikacji 1/2/4 (MainWindow/OtherWindow/Explorer) = can_close
```

Dwa poziomy reakcji (model znany m.in. z Let Go — „soft/hard unlink”):

| Poziom | Mechanizm | Skutek dla danych użytkownika |
|---|---|---|
| **Delikatne** (`WM_CLOSE`) | `EnumWindows` → główne okno PID → `PostMessageW(WM_CLOSE)`; odczekaj; ponów eject | Aplikacja może pokazać „Zapisać zmiany?” — chronimy niezapisaną pracę |
| **Zakończenie procesu** | `OpenProcess` + weryfikacja czasu startu (`GetProcessTimes` == znany start) → `TerminateProcess` | **Może utracić niezapisane dane** — tylko po zaznaczeniu ryzyka w UI / `--force` w CLI (faza 5) |

Czego **nie** robimy: nie zamykamy uchwytów w cudzych procesach (brak bezpiecznej operacji w Win32),
nie kończymy procesów chronionych/serwisowych/innej sesji, nie kończymy bez czasu startu (reuse PID).

Faza 2 (opcjonalna, `native-handles`): natywna tabela uchwytów
(`NtQuerySystemInformation/SystemExtendedHandleInformation`) dałaby ścieżki plików,
ale układ struktur jest nieudokumentowany i różni się między buildami Windows —
wynik zawsze etykietujemy jako *best effort* z możliwą niekompletnością inspekcji.

---

## 6. GUI (apps/ejectra) — przepływ

```text
[zasobnik / hotkey] ──toggle──► okno egui (wątku UI)
        ▲                            │  Command (kanał mpsc)
        │                            ▼
        └──── Message (Snapshot/Stopped/Locks/Notice/Failed) ── worker (wątek)
                                                             │ DeviceProvider
                                                             ▼
                                                    ejectra-windows (Win32)
```

* Worker co kilka sekund (timeout kanału; docelowo: `refresh_interval_secs` z configu
  oraz `WM_DEVICECHANGE`) robi `discover()` —
  siatka bezpieczeństwa obok (docelowo) `WM_DEVICECHANGE` z `RegisterDeviceNotificationW`.
* Zamknięcie okna (`close_requested`) + `minimize_to_tray` → `Visible(false)` + `CancelClose`;
  aplikacja żyje w zasobniku. Klik ikony przełącza widoczność; hotkey globalny pokazuje panel.
* Motyw: `ThemePref::System` czyta rejestr `…\Themes\Personalize\AppsUseLightTheme`
  (fallback: jasny) i reaguje na zmianę w ustawieniach (przy okazji reaplikacji — faza 5 dopina nasłuch).
* Lista urządzeń grupuje partycje; zaznaczenie pokazuje akcje: odłącz / otwórz (Eksplorator) / blokady;
  osobna sekcja „Zatrzymane” z przyciskiem przywracania. Panel blokad ma osobny checkbox ryzyka
  **per proces** przed przyciskiem zakończenia.

## 7. CLI (ejectra-cli)

| Komenda | Odpowiednik | Wyjście |
|---|---|---|
| `list [--json]` | menu Safely Remove | tabela PL lub JSON |
| `eject --letter/--name/--label/--mountpoint/--this-drive [--power-off] [--media-only] [--entire-device] [--unlock-soft]` | `usr.exe`, `/REMOVELETTER` itd. | komunikat PL; przy wecie lista blokad |
| `locks <selekcja>` | okno unlockera Safely Remove | właściciele z PID |
| `return <selekcja>` | „Return device back” | po odłączeniu, w tej samej sesji procesu GUI; dla CLI — faza 6 (helper sesji) |

Kody wyjścia: `0` sukces · `2` nie znaleziono · `3` weto/blokada · `4` brak uprawnień · `1` inny błąd.
`--unlock-soft`: przy wecie wykonuje delikatne zamykanie (`WM_CLOSE`), czeka ~0,7 s i ponawia raz —
nigdy nie zabija procesów w trybie skryptowym bez jawnego `--force` (faza 5).

## 8. Konfiguracja

Domyślnie `%APPDATA%\Ejectra\config.toml` (Windows). Tryb przenośny: plik `portable.txt` obok exe →
`config.toml` obok exe (jak USB Disk Ejector: program działa z pendrive’a i odłącza własny nośnik
przez `--this-drive`). Zapis atomowy (tmp + rename).

Przykładowy wycinek:

```toml
hotkey = "Ctrl+Alt+E"
theme = "system"                 # system | dark | light
show_all_storage_devices = false
power_off_on_eject = false
minimize_to_tray = true
refresh_interval_secs = 3

[custom_device_names]
"USBSTOR\\DISK&VEN_SANDISK&…" = "Mój pendrive do prezentacji"

[[autorun]]
device = "*SANDISK*"
event = "before_eject"           # connected | before_eject | after_eject | disconnected
command = "%DRIVE%backup.exe"
args = ["/sync"]
cwd_drive_root = true
```

Reguły autorun: dopasowanie globem do nazwy/seriala/etykiety; `%DRIVE%` podstawiane literą głównego
wolumenu. Błąd reguły `before_eject` **przerywa** odłączanie (backup nieudany = nie wysuwamy dysku) —
to cecha celowo mocniejsza niż „zrób cokolwiek” w tle.

## 9. Sterowniki i podpisywanie — jak to działa naprawdę

| Warstwa | Kto podpisuje | Co robi Ejectra |
|---|---|---|
| Kod binarny `.exe` (user-mode) | **My** — Authenticode (Azure Trusted Signing / cert. lokalny) | podpis + timestamp (RFC 3161), weryfikacja `signtool verify` w skryptach/CI |
| Sterowniki magazynu (disk.sys, storport.sys, usbhub.sys, uaspstor.sys, sterowniki producenta czytników/dysków) | **Microsoft / producent sprzętu** (WHQL) | niczego nie instalujemy; wywołujemy ich publiczne IOCTL/CM_* |
| Własny driver jądrowy `.sys` | **nie występuje w v1** | brak potrzeby: wszystko da się zrobić w user-mode |
| Ewentualny helper jądrowy (faza odległa) | partner Center: attestation lub WHQL (HLK), tylko z cert. EV organizacji | osobny projekt; Secure Boot odrzuca niepodpisane `.sys` |

Konsekwencje praktyczne:

* Niepodpisany build działa, ale SmartScreen pokazuje „nieznany wydawca” — dlatego artefakty CI są
  oznaczone `unsigned`, a publikacja wymaga `scripts/sign.ps1` (patrz `docs/podpisywanie.md`).
* Brak manifestu `requireAdministrator`: aplikacja startuje bez ADM; operacje wymagające uprawnień
  (power-off, czasem weto w sesji zdalnej) zwracają `AccessDenied` z czytelnym komunikatem.
  Docelowa poprawa UX: przycisk „Powtórz jako administrator” przez `ShellExecute(runas)` dla tej operacji.
* Brak drivera = brak ryzyka BSOD z naszego kodu, mniejszy audyt, instalacja = rozpakowanie ZIP.

## 10. Powłoka (powiadomienia, autostart)

* Autostart: skrót w `shell:startup` wskazujący `ejectra.exe` (bez wymuszania usługi) —
  docelowo opcja w GUI zapisująca wpis autostartu; usunięcie skrótu wyłącza.
* Powiadomienia toast (WinRT) — faza 7: tylko przy zdarzeniach (podłączono/odłączono/blokada),
  konfigurowalne; v1 używa własnego panelu i statusów w oknie.
* Brak telemetrii. Program nie łączy się z siecią.

## 11. Testy

| Warstwa | Co | Gdzie |
|---|---|---|
| core | glob, selekcja urządzeń, nadpisania, config round-trip, mock eject/return/veto | `cargo test -p ejectra-core` (też Linux) |
| windows (czyste fns) | kody IOCTL, parser deskryptora STORAGE, klasyfikacja kind, FILETIME, etykiety wet | `#[cfg(test)]` w `platform.rs` (Windows CI) |
| windows (integracja) | prawdziwy pendrive: lista, eject, weto z otwartym plikiem, return | ręczna macierz sprzętowa — `plan-dzialania.md` (celowo nieautomatyzowana na dowolnym sprzęcie) |
| CLI | `--help`, kody wyjścia, `list --json` na mocku | CI Linux job |
| GUI | hotkey/tray/egui API — smoke po buildzie | CI Windows (`cargo build`), ręcznie |

> Uwaga o stanie szkieletu: pierwszy build na Windows/CI może ujawnić drobne różnice API
> w modułach `tray.rs`/`hotkey.rs`/`main.rs` (egui 0.32) i sygnatur FFI. To oczekiwany,
> zamknięty w tych plikach etap integracji — patrz `plan-dzialania.md` (faza 0/1 exit criteria).
