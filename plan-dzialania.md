# Plan działania — Ejectra (Rust, odpowiednik USB Safely Remove)

Dokument wykonawczy: fazy od szkieletu do podpisanego wydania 1.0.
Każda faza ma **kryteria wyjścia** (definition of done) — nie przechodzimy dalej
z czerwonymi kryteriami. Szacunki są orientacyjne dla jednej osoby (dev+testy),
przy dostępnym sprzęcie testowym (pendrive + czytnik kart + dysk USB).

> Kontekst: szkielet (faza 0) powstał od razu z kodem core/CLI/GUI/Windows,
> bo środowisko tworzenia repo nie miało dostępu do toolchaina Rust ani do Windows.
> Dlatego fazy 1–2 zaczynają się od „pierwszy zielony build i testy na Windows”.

---

## Faza 0 — Fundament i dokumentacja ✅ (szkielet)

**Cel:** repo, architektura, zasady bezpieczeństwa i plan — tak, by dało się bezpiecznie pracować dalej.

- [x] Workspace Cargo: `ejectra-core`, `ejectra-windows`, `ejectra-cli`, `apps/ejectra`
- [x] `AGENTS.md`, `struktura.md`, `porownania.md`, ten plan, `docs/podpisywanie.md`
      (duplikaty nazw różniących się wielkością/spacją diakrytyczną usunięte — kolizja na Windows)
- [x] Kontrakt `DeviceProvider`, model danych, mock z demonstracyjnymi urządzeniami i blokadą
- [x] Skrypty `build-release.ps1` / `sign.ps1`, workflow CI (Windows build/test + Linux mock testy)
- [x] Statyczna weryfikacja kodu w sandboxie: bilans nawiasów/lexer OK, wartości stałych IOCTL/FILETIME
  przeliczone niezależnie (Python) — **bez kompilacji** (brak Rust/hostów spoza allowlisty)

**Kryterium wyjścia:** ✅ dokumenty kompletne; ⏳ kod czeka na pierwszą kompilację (faza 1).

## Faza 1 — Zielony build rdzenia i CLI (Windows + Linux mock)

**Cel:** `cargo test` zielony dla core; CLI działa na mocku i wypisuje poprawne kody wyjścia.

- [ ] Zainstaluj Rust stable (MSVC) na Windows; `cargo build` workspace — napraw drobne różnice API
  w kolejności: core → windows(lib, mock na Linuxie) → cli → gui (moduły `tray.rs`/`hotkey.rs` osobno).
- [ ] `cargo fmt --all` i dopnij `cargo fmt --check` + `-D warnings` clippy do CI (najpierw core/cli/windows).
- [ ] Testy jednostkowe core: glob (`*SANDISK*`), selekcja po literze/nazwie/etykicie, config round-trip,
  mock: eject→return, weto do zdjęcia blokady, gate potwierdzenia przy terminate.
- [ ] CLI smoke na Linuxie: `list` pokazuje 3 urządzenia mock; `eject --letter F` kończy się weto (kod 3)
  z listą blokad; `locks --letter F` pokazuje Notepad++ (PID 4212); `eject --unlock-soft` zdejmuje blokadę
  miękko i ponawia ze skutkiem.
- [ ] Uzupełnij `Cargo.lock` w repo (powtarzalność buildów aplikacji).

**Kryterium wyjścia:** CI zielone na obu jobach; `ejectra-cli list` (mock) zgodny z powyższymi oczekiwaniami.

## Faza 2 — Prawdziwe wykrywanie urządzeń na Windows

**Cel:** `discover()` zwraca prawdziwe pendrive’-y/dyski USB czytnikami z grupowaniem partycji.

- [ ] Zweryfikuj enumerację na sprzęcie: pendrive USB, dysk USB (NTFS/exFAT), czytnik z kartą SD,
  dysk SATA wewnętrzny **niewidoczny** domyślnie, `show_all_storage_devices=true` go pokazuje.
- [ ] Nazwy: vendor+product z deskryptora; popraw heurystykę czytnika (`Generic Storage Device` itp.)
  na realnych danych; etykieta wolumenu jako fallback.
- [ ] **Pusty czytnik kart**: dodaj enumerację z samego SetupAPI dla interfejsów dysków
  bez wolumenu (`media_present=false`, szara pozycja) — dziś pomijany (wolumen się nie otwiera).
- [ ] Mountpointy w folderach (NTFS junction): enumeracja wolumenów `GetVolumeInformationW`
  dla ścieżek z `GetLogicalDriveStrings` to za mało — dodaj `FindFirstVolume/FindNextVolume`
  + `GetVolumePathNamesForVolumeNameW` i scalaj z literami (faza 3 CLI już je obsługuje po stronie selekcji).
- [ ] `WM_DEVICECHANGE` (`RegisterDeviceNotification` na oknie GUI / pomocnicze okno w core-windows)
  zamiast samego pollingu; polling 3 s zostaje jako siatka bezpieczeństwa.

**Kryterium wyjścia:** lista zgadza się z Menedżerem dysków na maszynie testowej (w tym wolne sloty
czytnika oznaczone), brak wycieku uchwytów po wielokrotnym odświeżeniu (test pętli 50× discover).

## Faza 3 — Odłączanie, wysuwanie karty, powrót, power-off

**Cel:** kompletna ścieżka PnP dokładnie jak natywne Safe Remove, ale z nazwami i wetami.

- [ ] `eject` na pendrive bezczynnym: sukces tylko po `CR_SUCCESS`; urządzenie znika z systemu
  (i z Explorera), dioda zwykle gaśnie. Zablokuj plik w edytorze → weto z nazwą procesu → kod CLI 3.
- [ ] Karta SD w czytniku: domyślnie wysuwa kartę (czytnik zostaje, litera znika);
  `--entire-device` wysuwa czytnik; `--media-only` jawnie.
- [ ] Dysk z dwiema partycjami: jedno odłączenie usuwa obie; komunikat wymienia litery grupowe.
- [ ] `return`: po odłączeniu (jeszcze w porcie) przywraca urządzenie bez fizycznego replug;
  `CM_Enable_DevNode` oraz plan B re-enumeracji zweryfikowane na pendrivie i dysku USB.
- [ ] `power_off`: na koncie administratora wyłącza devnode (LED gaśnie, urządzenie „phantom”);
- [ ] **Strategia usuń-vs-wyłącz (lekcja Zentimo/SATA):** część dysków SATA na kontrolerach bez wsparcia
  safe-removal nie da się wysunąć przez `CM_Request_Device_EjectW` (sterownik odrzuca eject mimo braku
  blokad plików). Dla takich urządzeń drogą jest wyłączenie devnode (ten sam mechanizm co power_off)
  z **automatycznym włączeniem przy następnym podłączeniu**. Dodaj wykrywanie potrzeby tej strategii
  i fallback disable w GUI/CLI — z uczciwym komunikatem, że zadziałało wyłączenie, a nie wysunięcie.
  bez uprawnień: czytelny `AccessDenied`, CLI kod 4. Udokumentuj różnice między hubami (część portów
  i tak zostawia zasilanie — to sprzęt, nie błąd programu).
- [ ] Urządzenie wyjęte fizycznie w trakcie operacji → `NotFound`/błąd CR, bez paniki i bez fałszywego sukcesu.

**Kryterium wyjścia:** macierz sprzętowa fazy 3 (poniżej) odhaczona na min. 2 różnych pendrive’ach
i 1 dysku USB; brak utraty danych testowych (pliki kontrolne porównane checksumą przed/po).

## Faza 4 — Blokady: Restart Manager + miękkie zamykanie

**Cel:** unlocker odpowiadający Safely Remove, z twardymi zasadami Let Go.

- [ ] `locks` na żywym systemie: otwarty plik w Notepadzie/Wordzie (ścieżka `E:\…`) → właściciel z PID,
  czasem startu; własny proces GUI/CLI odfiltrowany; wielu właścicieli naraz.
- [ ] `close_locking_app`: `WM_CLOSE` do głównego okna; aplikacja z niezapisanymi zmianami pokazuje
  dialog zapisu i **nie** zostaje wymuszenie zamknięta; po zamknięciu ponowny eject działa.
- [ ] CLI `--unlock-soft` end-to-end (weto → soft close → 0,7 s → sukces), oraz odmowa dla procesów
  bez okna (serwis/konsola) z czytelnym komunikatem.
- [ ] Ograniczenia RM (brak ścieżek plików, niewidoczne mmap/uchwyty jądra) są wypisywane
  **w UI panelu blokad**, a nie tylko w dokumentacji.
- [ ] (opcjonalnie, feature `native-handles`) prototyp tabeli uchwytów za flagą (jak Let Go:
  rozszerzona tabela z `NtQuerySystemInformation`, duplikowanie uchwytów, ścieżki przez
  `GetFinalPathNameByHandle` bez chodzenia po drzewie plików), z etykietą „best effort” i testami
  porównawczymi RM vs NT — włączyć tylko, jeśli wnosi ścieżki plików bez zauważalnej niestabilności
  na Win10 22H2 + Win11.
- [ ] Zasady workera z Let Go: budżety czasu na wykrywanie/inspekcję z wynikami częściowymi,
  odczyty anulowane przed rozpoczęciem ejecta, sam eject **bez sztucznego deadline'u anulowania**,
  po 2 s licznik upływu czasu w UI zamiast udawanego zakończenia.

**Kryterium wyjścia:** scenariusz „Word trzyma plik na pendrive” rozwiązywany miękko w GUI i CLI;
proces chroniony/serwisowy nigdy nie jest celem zamykania; brak ścieżki w RM jest jawnie zakomunikowany.

## Faza 5 — GUI: zasobnik, panel, hotkey, zakończenia procesów

**Cel:** produkt klasy Safely Remove: klik zasobnika → panel urządzeń w <1 klatce z cache.

- [ ] Panel przy zasobniku (pozycjonowanie okna nad ikoną tray na Windows; egui viewport + tray click),
  cache’owana lista, odświeżanie w workerze; spinner + status operacji (PnP może trwać).
- [ ] Globalny hotkey z configu (domyślnie Ctrl+Alt+E): pokazuje panel z dowolnej aplikacji;
  konflikt rejestracji widoczny w statusie (nie cichy brak).
- [ ] Panel blokad: właściciele, miękkie zamykanie, **osobny checkbox ryzyka per proces** przed
  zakończeniem; backend dokłada weryfikację czasu startu (anty-reuse-PID) — podwójna bramka.
- [ ] Ustawienia w GUI: motyw (System za Windows — dopnij nasłuch zmiany `AppsUseLightTheme`/
  `WM_SETTINGCHANGE`), minimize-to-tray, autostart (skrót shell:startup), power-off, ukrywanie
  urządzeń i własne nazwy (zapis do configu od razu, atomowo).
- [x] Ikona `.ico` (16–256 px, generowana przez `scripts/generate_icon.py` z tego samego motywu
  co `icon.rs`) osadzona w `ejectra.exe` przez `build.rs`/winres, wraz z FileVersion/ProductName;
  `build.bat` buduje całość jednym kliknięciem.
- [ ] Warianty ikony zasobnika jasna/ciemna (dopieszczenie wyglądu w zasobniku).
- [ ] Dostępność: nawigacja klawiaturą listy (strzałki+Enter jak Safely Remove), widoczny fokus,
  etykiety PL spójne z CLI.
- [ ] Dopieszczenie wg Let Go: dialog zakończenia procesu z **fokusem domyślnie na „Anuluj”**,
  warianty ikony zasobnika wg motywu paska zadań (`SystemUsesLightTheme` niezależnie od motywu aplikacji)
  oraz smoke-podglądy panelu w stanach gotowy/pusty/sprawdzanie/częściowy/wiele urządzeń
  (bez dotykania sprzętu, możliwie ze skalowaniem 96 DPI i motywem jasnym).

**Kryterium wyjścia:** nowy użytkownik bez czytania docs: hotkey/podświetlenie → odłączenie w ≤3 klikach;
force-kill niemożliwy bez zaznaczenia ryzyka; każde okno da się zamknąć do zasobnika i wrócić zasobnikiem.

## Faza 6 — Autorun, powrót z CLI, zarządzanie literami (wybrane)

**Cel:** automatyka klasy Safely Remove/Zentimo, bez psucia systemu.

- [ ] Reguły autorun w GUI (edytor: urządzenie, zdarzenie incl. **before_eject**, komenda, `%DRIVE%`,
  katalog roboczy) + nasłuch connected/disconnected w workerze (diff kolejnych `discover()`).
  Błąd `before_eject` przerywa operację i pokazuje błąd reguły (już w CLI — przenieś do GUI).
- [ ] Powrót urządzenia z CLI jako osobny proces: dziś migawka „stopped” żyje w procesie GUI.
  Rozwiązania: (a) GUI wystawia lokalny named-pipe/IPC `return`, albo (b) CLI odnajduje devnode
  phantom po instance ID z argumentu `--instance`. Wybierz (a) dla spójności z GUI; CLI bez GUI zwraca
  czytelny błąd „uruchom GUI / użyj --instance”.
- [ ] DLM etap 1 (tylko odczyt+ukrywanie): ukrywanie liter pustych slotów czytników z menu Ejectry
  (nie z systemu; Zentimo ukrywa systemowo — patrz etap 2). DLM etap 2 (przypinanie liter / zakaz liter): **osobna decyzja** — wymaga zapisu
  `HKLM\SYSTEM\CurrentControlSet\Control\Volume` z backupem, uprawnień administratora i testów
  na maszynie disposable. Domyślnie wyłączone. W etapie 2 też **montowanie urządzeń jako folderu NTFS**
  (przypisanie mountpointu, odpowiednik DLM w Zentimo) — z tymi samymi zabezpieczeniami.
- [x] Opcja „Wszystkie dyski” w GUI (checkbox w nagłówku, odpowiednik „Display all storage
  devices” z Safely Remove): przełącza provider w locie (Command::SetShowAll), zapisuje do configu
  i pokazuje też dyski stacjonarne SATA/NVMe; dodatkowo enumeracja dokłada dyski fizyczne bez
  wolumenu z literą (nieformatowane USB, puste czytniki) z interfejsów GUID_DEVINTERFACE_DISK;
  dysk systemowy (katalog Windows) jest zawsze wykluczony z listy odłączania.

**Kryterium wyjścia:** reguła „backup przed odłączeniem dysku Backup” działa w GUI i CLI;
nieudany backup blokuje wysunięcie z wyjaśnieniem; return z CLI odtwarza scenariusz z `usr.exe`.

## Faza 7 — Wydanie 1.0: podpisywanie, instalator/przenośny pakiet, powiadomienia

**Cel:** publikowalny, podpisany pakiet bez SmartScreen-piekła. Szczegóły: `docs/podpisywanie.md`.

- [ ] **Podpis binariów:** produkcyjnie Azure Trusted Signing (konto/identyfikator w Partner Center,
  profil certyfikatu, integracja CI przez workload identity — sekrety tylko w CI, nigdy w repo);
  lokalnie certyfikat testowy wyłącznie do weryfikacji pipeline’u. `sign.ps1` najpierw podpisuje,
  potem `signtool verify /pa` dla każdego pliku; timestamp RFC 3161.
- [ ] Pakiet przenośny ZIP (exe+cli+README+licencje) + sumy SHA256 publikowane obok;
  opcjonalnie MSI (WiX) z podpisem instalatora, naprawą i odinstalowaniem (bez sterownika → odinstalowanie trivial).
- [ ] Powiadomienia Windows (toast WinRT) dla podłączono/odłączono/zablokowano — konfigurowalne,
  bez sieci/telemetrii.
- [ ] i18n: PL domyślnie; EN jako drugi język (`fluent`/prostym plikiem stringów — decyzja przy wdrożeniu),
  stringi wyodrębnione z GUI/CLI (dziś PL hard-coded).
- [ ] Release 1.0.0: changelog, znane ograniczenia (pusty czytnik jeśli nieukończony, RM bez ścieżek),
  testy regresji faz 2–5 na czystej maszynie Win10+Win11.

**Kryterium wyjścia:** czysty Windows pokazuje wydawcę Ejectry przy pierwszym uruchomieniu;
`signtool verify -pa` zielony; ZIP/MSI checksumy zgodne z publikacją; instalacja/odinstalowanie czyste.

## Faza 8 / v2 — dodatki (po stabilnym 1.0)

* Test prędkości dysku w stylu Zentimo: odczyt/zapis plików **32 KB, 3 MB i 100 MB** (małe pliki
  decydują o realnej wydajności) + średnia; na plik tymczasowy, z ostrzeżeniem o zajętości wolumenu.
* Launcher aplikacji portable z menu urządzenia (skanowanie exe w korzeniu dysku, ulubione przypinane).
* Ustawienia przenośne przy nośniku (nazwa/obrazek/lista szybkiego uruchamiania trzymane na samym
  wolumenie, jak „Portable device settings” w Zentimo) — dziś własne nazwy trzyma lokalny `config.toml`.
* Integracja VeraCrypt (montowanie/odmontowywanie zaszyfrowanych wolumenów jak urządzeń) — tylko przez
  oficjalne CLI VeraCrypt, hasła wyłącznie w menedżerze/systemowym sejfie użytkownika, nigdy w configu.
* Natywne uchwyty plików (ścieżki w panelu blokad) — patrz faza 4 opcja.
* Power-off przez hub USB (IOCTL portu) dla urządzeń bez devnode — tylko jeśli sprzęt na to pozwala
  i po badaniach na kilku hubach.

---

## Macierz testów sprzętowych (obowiązkowa dla faz 2–6)

Sprzęt: pendrive testowy A (FAT32/exFAT), pendrive B (NTFS), karta SD + czytnik USB,
dysk USB 2,5" (dwie partycje), hub USB (jeśli dostępny). Dane: wyłącznie pliki testowe + checksumy.

| # | Scenariusz | Oczekiwany wynik |
|---|---|---|
| T1 | Podłącz pendrive, `list`, odłącz z GUI bezczynny | sukces po `CR_SUCCESS`, szybkie znikanie z Eksploratora |
| T2 | Otwórz plik na pendrive w edytorze, odłącz | weto + właściciel z nazwy/PID; po miękkim zamknięciu sukces |
| T3 | Edytor z niezapisanymi zmianami + „Zamknij delikatnie” | dialog zapisu aplikacji; brak utraty danych |
| T4 | Zakończ proces po potwierdzeniu (plik testowy otwarty) | proces zakończony, eject OK; bez potwierdzenia: odmowa |
| T5 | Dysk z 2 partycjami → odłącz | obie litery znikają jednym wysunięciem |
| T6 | Karta SD: domyślne wysunięcie | karta wysunięta, czytnik zostaje; z `--entire-device`: cały czytnik znika |
| T7 | Po odłączeniu (bez wyjmowania) → Przywróć | urządzenie wraca, litery te same |
| T8 | Power-off jako admin / bez admin | admin: LED gaśnie; bez: kod 4 z podpowiedzią, brak fałszywego sukcesu |
| T9 | Wyjmij fizycznie podczas operacji | błąd czytelny, aplikacja żyje, lista bez „widmowej” pozycji po odświeżeniu |
| T10 | Pusty czytnik (bez karty) | (faza 2+) pozycja wyszarzona; bez fazy 2 — brak pozycji, udokumentowane |
| T11 | Mountpoint w folderze NTFS | urządzenie widoczne, odłączenie działa, CLI `--mountpoint` trafia |
| T12 | Reguła before_eject kończy się błędem | odłączenie przerwane, komunikat z kodem reguły |
| T13 | 50× odświeżanie/discover w pętli | stabilna lista, brak narastających uchwytów (Menedżer zadań/Process Explorer) |
| T14 | Dysk systemowy SATA | niewidoczny domyślnie; z `show_all` oznaczony ⚠ w GUI |

## Ryzyka i decyzje otwarte

| Ryzyko | Mitygacja w planie |
|---|---|
| Pierwszy build po sandboxie: drobne różnice API (egui 0.32, tray-icon 0.19, global-hotkey 0.6, FFI) | Faza 1 naprawia w izolowanych modułach; CI od razu pokazuje błędy; nie przepisujemy architektury |
| Sygnatury części FFI (`CM_Disable_DevNode` flagi, kody `CR_*` poza SUCCESS/VETOED/ACCESS_DENIED) mogą wymagać korekty względem `cfgmgr32.h` | Te ścieżki są opcjonalne (power-off) albo mapowane generycznie; weryfikacja na maszynie z SDK Windows w fazie 3 |
| Sterowniki blokujące weto (antywirusy, sync w chmurze) | Komunikacja weta z nazwą; T2/T3; brak „force” poza jawnym zakończeniem procesu |
| SmartScreen / reputacja nowego wydawcy | Podpis Trusted Signing od 1.0 (faza 7), sumy SHA256, jawne nazywanie buildów `unsigned` do tego czasu |
| Restart Manager nie widzi mmap/uchwytów jądra | Uczciwa etykieta best-effort w UI; natywne uchwyty tylko jako opcjonalna faza z flagą |
| Zmiana liter dysków (DLM) psuje skróty innych programów | Faza 6 etap 2 osobno, backup rejestru, domyślnie wył. |
| Własny driver (gdyby ktoś go chciał) | Świadomie NIE w v1; ścieżka WHQL opisana w `docs/podpisywanie.md` |

## Kolejność najbliższych kroków (start)

1. Windows + Rust stable → `cargo test --workspace` → napraw build (faza 1).
2. Pendrive testowy → `ejectra-cli list` (prawdziwe urządzenie) → porównaj z Menedżerem dysków (faza 2).
3. Otwarty plik na pendrive → `locks`/`eject` → weto z nazwą procesu (faza 3/4).
4. Dopiero potem dopieszczanie GUI (faza 5) — rdzeń musi zarabiać na zaufanie sprzętem.
