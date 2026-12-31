# Ejectra — bezpieczne odłączanie USB w Rust (jak Safely Remove)

Ultra-nowoczesny odpowiednik **USB Safely Remove** napisany w Rust:
menu przy zasobniku z prawdziwymi nazwami urządzeń, jeden gorący klawisz,
bezpieczne odłączanie z pokazanymi blokadami (procesami), powrót urządzenia
bez przekładania wtyczki, reguły autorun i wygodne CLI do skryptów.

Działa przez publiczne API Windows (`CM_Request_Device_EjectW`, `IOCTL_STORAGE_*`,
Restart Manager) i sterowniki Microsoft/producentów — **bez własnego drivera jądrowego**.
Sukces odłączenia zgłasza tylko po potwierdzeniu przez system; przy wecie pokazuje,
jaki program trzyma pliki na dysku.

> **Status:** szkielet 0.1.0 (core + Windows + CLI + GUI) — zobacz `plan-dzialania.md`.
> Pierwszą kompilację wykonujesz na Windows (przykład poniżej); CI w `.github/workflows/ci.yml`
> robi to samo automatycznie. Dokumenty projektu: [`struktura.md`](struktura.md) ·
> [`porownania.md`](porownania.md) · [`plan-dzialania.md`](plan-dzialania.md) ·
> [`docs/podpisywanie.md`](docs/podpisywanie.md) · [`AGENTS.md`](AGENTS.md).

## Funkcje

| | |
|---|---|
| 🖴 | **Menu urządzeń jak w Safely Remove** — prawdziwe nazwy (producent/model), litery, ikony wg typu, grupowanie partycji jednego dysku w jedną pozycję |
| ⌨️ | **Gorący klawisz globalny** (domyślnie `Ctrl+Alt+E`, konfigurowalny) otwiera panel z dowolnej aplikacji |
| 🔒 | **Blokady z nazwy** — przy odmowie odłączenia panel pokazuje procesy trzymające pliki (Restart Manager), z delikatnym zamknięciem (`WM_CLOSE`) i — tylko po potwierdzeniu — zakończeniem procesu (z ochroną przed reuse PID) |
| ↩️ | **Powrót urządzenia** — odłączony, ale wciąż w porcie dysk wraca do systemu jednym kliknięciem |
| 💾 | **Czytniki kart** — domyślnie wysuwana jest karta, nie cały czytnik (jak `/EJECTCARD`) |
| ⚡ | **Power-off przy odłączaniu** (opcja, zwykle wymaga administratora) — odpowiednik „power off on stopping” |
| 🤖 | **Autorun** — programy na podłączenie i **przed** odłączeniem (np. backup); błąd reguły przed-odłączania przerywa wysunięcie dysku |
| 🖥️ | **CLI `ejectra-cli`** — odpowiednik `usr.exe`: selekcja po literze/nazwie glob/etykicie/mountpointcie/własnym dysku, kody wyjścia dla skryptów |
| 🌗 | **Motyw jasny/ciemny za Windows**, ikona w zasobniku, zamykanie okna chowa do zasobnika |
| 🧳 | **Tryb przenośny** (`portable.txt` obok exe → config obok exe); działa z własnego pendrive’a |

## Szybki start (Windows)

Wymagania: Windows 10 (1809+) / 11 x64, Rust stable (zestaw MSVC) — tylko do zbudowania.

```powershell
git clone https://github.com/danerx77/us.git
cd us

# Najprościej (Windows): build.bat SAM sprawdzi, co jest zainstalowane, i brakujące
# rzeczy zainstaluje za pierwszym razem (Rust + Visual Studio Build Tools z C++,
# kilka GB, ten drugi wymaga administratora). Potem buduje release'y z ikoną do dist\ i robi ZIP.
# build.bat test  -> najpierw cargo test --workspace
build.bat

# Ręcznie:
cargo test --workspace
cargo build --release -p ejectra -p ejectra-cli

# GUI (zasobnik + panel urządzeń)
.\target\release\ejectra.exe

# CLI
.\target\release\ejectra-cli.exe list
.\target\release\ejectra-cli.exe eject --letter E
.\target\release\ejectra-cli.exe locks --letter E
.\target\release\ejectra-cli.exe eject --name "*SANDISK*" --media-only
```

Listę urządzeń możesz też podejrzeć bez kompilacji na innych systemach (provider demonstracyjny):

```bash
cargo run -p ejectra-cli -- list            # Linux/macOS: mock z przykładowymi urządzeniami
```

## CLI — składnia i kody wyjścia

```text
ejectra-cli list [--json]
ejectra-cli eject (--letter E | --name WZORZEC | --label WZORZEC | --mountpoint ŚCIEŻKA | --this-drive)
                  [--power-off] [--media-only] [--entire-device] [--unlock-soft]
ejectra-cli locks <selekcja jak wyżej>
ejectra-cli return <selekcja>      # działa dla urządzeń odłączonych w bieżącej sesji GUI (patrz plan, faza 6)
```

| Kod | Znaczenie |
|---|---|
| `0` | sukces |
| `2` | nie znaleziono urządzenia / złe wywołanie |
| `3` | urządzenie jest używane (weto) — właściciele blokad wypisani |
| `4` | brak uprawnień (uruchom jako administrator) |
| `1` | inny błąd |

Wzorce nazw/etykiet używają `*` jako „dowolny ciąg” (bez względu na wielkość liter),
jak `/REMOVENAME "*SANDISK*"` w USB Disk Ejector. `--unlock-soft` przy wecie delikatnie
zamyka blokujące aplikacje i ponawia odłączenie raz (nigdy nie zabija procesów).

## Konfiguracja

Domyślnie: `%APPDATA%\Ejectra\config.toml`. Tryb przenośny: połóż pusty `portable.txt`
obok `ejectra.exe`, a konfiguracja będzie tam obok (jak USB Disk Ejector).

Najważniejsze opcje: `hotkey`, `theme` (`system|dark|light`), `power_off_on_eject`,
`minimize_to_tray`, `show_all_storage_devices`, własne nazwy urządzeń, ukrywanie urządzeń
z menu, reguły `autorun` — pełny schemat z przykładem: [`struktura.md`](struktura.md) §8.

## Build i wydanie

```bat
build.bat                        # auto-instalacja brakow (1. raz) + build release -> dist\ + ZIP;
                                 # przebieg zapisywany do build.log, okno nie zamyka sie po cichu
```

```powershell
.\scripts\build-release.ps1     # testy + build release + portable ZIP + SHA256 (build NIEPODPISANY)
.\scripts\sign.ps1 -Mode Local -Thumbprint <TWÓJ_CERT>   # podpis + timestamp + weryfikacja (patrz docs/podpisywanie.md)
```

Niepodpisane buildy działają, ale Windows SmartScreen pokaże „nieznany wydawca”.
Docelowe wydanie 1.0 podpisujemy przez Azure Trusted Signing — procedura i uzasadnienie
braku własnego sterownika: [`docs/podpisywanie.md`](docs/podpisywanie.md).

## Bezpieczeństwo użycia

* Odłączaj tylko urządzenia, na których nie masz jedynych kopii danych — program nie zastąpi kopii zapasowej.
* „Zakończ proces” w panelu blokad może utracić niezapisane dane w tym programie — aplikacja zawsze pyta
  (checkbox ryzyka) i weryfikuje, że PID nadal należy do tego samego procesu.
* Brak wykrytych blokad nie jest gwarancją (pliki mapowane w pamięci / uchwyty jądrowe mogą być niewidoczne) —
  zwracanie uwagi na to jest częścią interfejsu, nie przypisem.

## Licencja

MIT OR Apache-2.0 (do wyboru — patrz `Cargo.toml`). Nazwy USB Safely Remove / Zentimo / Windows
należą do ich właścicieli; Ejectra jest niezależnym projektem inspirowanym ich sposobem działania
(analiza: [`porownania.md`](porownania.md)).
