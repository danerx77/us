# AGENTS.md — instrukcje dla agentów AI i deweloperów pracujących nad Ejectrą

> Plik nazywa się wyłącznie `AGENTS.md` (kanoniczna nazwa konwencji agentów).
> Kopia różniąca się tylko wielkością liter została celowo usunięta —
> na Windows takie nazwy kolidują w systemie plików i potrafią zepsuć klona `git`.

## Misja

Ejectra to ultra-nowoczesny, napisany w Rust odpowiednik **USB Safely Remove**:
szybkie i bezpieczne odłączanie urządzeń przenośnych (USB, SATA hot-plug, FireWire)
w Windows — z menu przy zasobniku, gorącym klawiszem, inspekcją blokad, przywracaniem
urządzeń i regułami autorun. Kod źródłowy: workspace Cargo (`crates/*`, `apps/ejectra`).
Dokumentacja projektowa (PL): `struktura.md`, `porownania.md`, `plan-dzialania.md`, `docs/podpisywanie.md`.

## Złote zasady bezpieczeństwa (nienegocjowalne)

1. **Nigdy nie zgłaszaj fałszywego sukcesu.** Sukces odłączenia zgłaszamy tylko po
   `CR_SUCCESS` z `CM_Request_Device_EjectW` (albo udanym `IOCTL_STORAGE_EJECT_MEDIA`).
   Weto (`CR_REMOVE_VETOED`) to wynik do pokazania użytkownikowi, nie błąd do ukrycia.
2. **Nigdy nie zamykaj cudzych uchwytów plików siłą** (Windows nie ma bezpiecznej operacji
   „zwolnij ten jeden plik” w obcym procesie). Dozwolone: `WM_CLOSE` (delikatnie, aplikacja może
   zapytać o zapis) oraz — wyłącznie po potwierdzeniu użytkownika — zakończenie procesu.
3. **Koniec procesu tylko z weryfikacją tożsamości PID.** Przed `TerminateProcess` porównaj
   czas startu procesu (`GetProcessTimes`) z czasem znanym z inspekcji blokad. Brak czasu startu
   = odmowa. Brama `confirmed` w traitcie `DeviceProvider::terminate_owner` jest obowiązkowa.
4. **Procesy chronione, usługi i krytyczne elementy Windows** (explorer.exe, csrss, winlogon,
   procesy w innej sesji) nigdy nie są kończone automatycznie.
5. **Rewaliduj przed operacją.** Tuż przed odłączeniem/powrotem odśwież listę urządzeń
   i dopasuj po identyfikatorze instancji PnP — między kliknięciem a działaniem urządzenie
   mogło zniknąć lub zostać podmienione.
6. **Bezpieczne domyślne ustawienia.** Urządzeń „nieremovable” nie pokazujemy domyślnie
   (`show_all_storage_devices = false`), power-off domyślnie wył., force-kill wymaga
   zaznaczenia ryzyka w UI. Nie zmieniaj tych domyśleń bez osobnej decyzji projektowej.
7. **Operacje destrukcyjne testujemy tylko na jednorazowym nośniku USB** (pendrive testowy),
   nigdy na jedynych kopiach danych. Patrz macierz testów sprzętowych w `plan-dzialania.md`.

## Architektura — gdzie co żyje

| Crate | Rola | Granice |
|---|---|---|
| `crates/ejectra-core` | model urządzeń, trait `DeviceProvider`, konfiguracja TOML, glob/selekcja, `MockProvider` | zero Win32, zero UI; testowalny na Linuxie |
| `crates/ejectra-windows` | implementacja Win32 (FFI): wykrywanie, odłączanie, blokady, przywracanie, motyw | poza Windows zwraca mock; logika biznesowa NIE tu |
| `crates/ejectra-cli` | bin `ejectra-cli`: `list/eject/locks/return`, kody wyjścia 0/2/3/4 | cienka warstwa nad core+windows |
| `apps/ejectra` | bin `ejectra`: GUI egui/eframe, zasobnik, hotkey, worker w wątku | UI nigdy nie wywołuje Win32 bezpośrednio; tylko kanały `Command`/`Message` |

Reguły:
- Nowa funkcjonalność systemowa = nowa metoda traitu w core + implementacja Windows + mock +
  testy core. Nie dodawaj wywołań Win32 do GUI/CLI (omijają workera i testy).
- FFI trzymamy ręcznie (bez `windows-rs`) w **jednym** pliku `crates/ejectra-windows/src/platform.rs`.
  Każda nowa funkcja FFI wymaga komentarza z biblioteką DLL i przeznaczeniem oraz — jeśli to czysta
  logika (parsowanie, klasyfikacja) — testów jednostkowych obok istniejących.
- UI w PL (polskie napisy), identyfikatory i logi techniczne po angielsku. i18n to faza 7+ (patrz plan).
- GUI: egui 0.32 (`update(ctx, frame)`), bez eksperymentalnych API. Moduły `tray.rs`/`hotkey.rs`
  są celowo odizolowane — ich API crate’ów zewnętrznych zmienia się najczęściej.

## Konwencje kodu

- Rust 2021, MSRV z `Cargo.toml` workspace (1.88+). `cargo fmt --all` przed commitem (CI docelowo `--check`),
  `cargo clippy` bez ostrzeżeń w core/windows/cli.
- Błędy: `ejectra_core::Error` (thiserror) w górę; `unwrap()` tylko w testach i miejscach,
  gdzie invariant jest oczywisty i udokumentowany. W ścieżkach usuwania/kończenia procesów: żadnych panik.
- Nigdy nie `unwrap()` na `Mutex::lock()` bez uzasadnienia — poison traktuj jak błąd stanu.
- Nie wypisuj poświadczeń, numerów seryjnych prywatnego sprzętu itp. do logów w repozytorium.

## Build i testy

```powershell
# Windows (pełny zakres)
cargo test --workspace
cargo build --release -p ejectra -p ejectra-cli

# Linux/lokalnie bez Windows (provider mock, szybkie testy rdzenia)
cargo test -p ejectra-core -p ejectra-windows -p ejectra-cli
cargo run -p ejectra-cli -- list
```

> Stan początkowy szkieletu: kod powstawał w środowisku bez toolchaina Rust (tylko lista dozwolonych
> hostów), więc **pierwsza kompilacja na Windows/CI może wyłapać drobne różnice API**
> (zwłaszcza drobiazgi egui/tray-icon/global-hotkey oraz sygnatury części FFI).
> Naprawiaj je w odizolowanych modułach (`tray.rs`, `hotkey.rs`, `platform.rs`),
> nie przebudowując architektury. Po pierwszym zielonym buildzie ustaw `cargo fmt --check` w CI.

## Sterowniki i podpisywanie (wiedza, której nie wolno zgubić)

- **Ejectra v1 nie ma własnego drivera jądrowego.** Używa wyłącznie publicznych API user-mode
  i podpisanych sterowników Microsoft/producentów (disk.sys, storport, usbhub…). Dlatego nie potrzebuje
  certyfikatu EV, testów HLK ani WHQL. Nie dodawaj `.sys` bez osobnej decyzji i analizy w `docs/podpisywanie.md`.
- Podpisujemy **binaria** (Authenticode): docelowo Azure Trusted Signing (chmura) albo lokalny certyfikat
  do testów. Skrypty: `scripts/build-release.ps1`, `scripts/sign.ps1`. Niepodpisane buildy oznaczaj wprost
  jako `unsigned` (SmartScreen). Szczegóły: `docs/podpisywanie.md`.
- Jeśli kiedyś helper jądrowy: tylko przez Microsoft Partner Center (attestation lub WHQL/HLK),
  Secure Boot odrzuca niepodpisane sterowniki. To osobny projekt, nie „drobna zmiana”.

## Dokumentacja — co aktualizować razem z kodem

| Zmiana | Zaktualizuj |
|---|---|
| Nowa metoda providera / plik / przepływ | `struktura.md` |
| Nowe zachowanie vs Safely Remove/Zentimo/konkurencja | `porownania.md` |
| Zakończony etap, zmiana zakresu ryzyk | `plan-dzialania.md` (odhacz kryteria wyjścia) |
| Nowy sposób budowania/podpisywania | `docs/podpisywanie.md` + skrypty |
| Zmiana komend CLI / kodów wyjścia | `README.md` (sekcja CLI) |

## Czego NIE robić

- Nie kopiuj kodu konkurencji (Safely Remove, Zentimo są zamknięte; USB Disk Ejector ma własną licencję/estetykę kodu —
  inspirujemy się zachowaniem i semantyką CLI, nie przepisujemy implementacji).
- Nie dodawaj telemetrii, analityki ani „phone-home” — program ma działać w 100% lokalnie.
- Nie zmieniaj nazw binarek (`ejectra.exe`, `ejectra-cli.exe`) ani formatu `config.toml` bez migracji wstecznej.
- Nie commituj `target/`, artefaktów `.zip/.msi`, lokalnego `config.toml` ani kluczy/certyfikatów.
