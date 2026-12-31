# Porównania — jak działają odniesienia i czym jest Ejectra

Analiza stron i repozytoriów wskazanych jako wzorzec:

* <https://safelyremove.com/> — **USB Safely Remove** (Crystal Rich, płatny, 30-dniowy trial)
* <https://zentimo.com/> — **Zentimo** (ten sam producent, płatny)
* <https://quickandeasysoftware.net/software/usb-disk-ejector> — **USB Disk Ejector** (open source)
* <https://github.com/yemikudaisi/hot-eject> — **Hot Eject** (open source, .NET)
* <https://github.com/bgbennyboy/USB-Disk-Ejector> — źródła USB Disk Ejector
* <https://github.com/domjancik/let-go> — **Let Go** (open source, .NET 8 tray utility)

Cel Ejectry: **wyglądać i działać jak Safely Remove** (menu przy zasobniku, blokady z nazwy,
powrót urządzenia, autorun, hotkey, CLI), ale być **otwarta, nowoczesna (Rust) i uczciwie raportować wyniki**
(zasady z Let Go). Poniżej: jak działa każdy wzorzec, co z niego bierzemy, czego świadomie nie bierzemy —
i tabela funkcji z oznaczeniami faz z `plan-dzialania.md`.

Legenda tabeli: ✅ jest w szkielecie/planowanym core · 🟡 częściowo / faza późniejsza ·
❌ poza zakresem z wyboru · n/d nie dotyczy. W kolumnie Ejectra podano docelowy etap (w nawiasie).

---

## 1. USB Safely Remove (safelyremove.com) — główny wzorzec UX

**Jak działa (deklarowane cechy produktu):**

* zastępuje natywne menu „Bezpieczne usuwanie sprzętu”: menu przy ikonie zasobnika pokazuje
  **prawdziwe nazwy i ikony urządzeń** (Windows pokazuje wiele identycznych „USB Mass Storage Device”),
  pozwala ukryć urządzenie z menu, zmienić nazwę/ikonę, odświeżyć sprzęt, zatrzymać wszystkie naraz,
  wyłączyć urządzenie trwale;
* **jeden gorący klawisz** (domyślnie Win+S) otwiera menu; strzałki + Enter odłączają,
  Ctrl+B otwiera zawartość dysku; można też przypisać klawisz do konkretnego urządzenia;
* gdy Windows blokuje odłączenie — **własne okno „dlaczego?”** pokazuje procesy trzymające pliki
  i pozwala zamknąć programy albo pojedyncze pliki (unlocker), a potem wymusić odłączenie;
* **powrót urządzenia** jednym kliknięciem bez przekładania wtyczki (dla urządzeń w tylnym panelu);
* **power-off przy odłączaniu** (diody gasną; Windows 10 zostawia zasilanie na porcie USB);
* **autorun przed i po odłączeniu** (np. backup przed wyjęciem, odmontowanie TrueCrypt,
  skan antywirusowy po podłączeniu) — autorun *przed* wysunięciem to cecha wyróżniająca;
* **CLI `usr.exe`** do automatyzacji (w tym powrót urządzenia z linii poleceń);
* zarządzanie literami (ukrywanie wolnych slotów czytników, przypinanie liter, zakazywanie liter);
* obsługa USB / SATA / FireWire / PCMCIA (opcja „Display all storage devices”).

**Co bierzemy:** wszystko z listy w wersji Rust (małe okno-panel przy ikonie zasobnika jak stopping menu, nazwy/ikony, ukrywanie, hotkey globalny,
unlocker z delikatnym zamykaniem, return, power-off jako opcja, autorun przed/po, CLI, grupowanie partycji).

**Czego nie bierzemy wprost:** zamkniętego modelu licencyjnego (trial 30 dni płatna licencja),
historycznego wyglądu Win32 UI oraz zamkniętego unlockera wymuszającego zamknięcie uchwytów —
u nas wymuszanie zastępują jawne poziomy: delikatne `WM_CLOSE` i (po potwierdzeniu) koniec procesu.
Mechanizmy zarządzania literami (DLM) lądują jako osobna, ostrożna faza (faza 6) z testami,
bo zmiana litery systemowej dotyka innych programów.

## 2. Zentimo (zentimo.com) — „rozszerzony brat” Safely Remove

**Jak działa:** ten sam rdzeń bezpiecznego odłączania co Safely Remove, plus nakładki:

* menu pokazuje **rozmiary dysków i wolne miejsce** (nie tylko nazwę) — bierzemy to od razu;
* **stopping via disabling dla dysków SATA** — część kontrolerów hot-plug (np. Silicon Image)
  nie wspiera funkcji „safe removal”, więc takiego urządzenia nie da się wysunąć jak USB —
  Zentimo **automatycznie wykrywa**, które urządzenia trzeba „safe-remove”, a które „disable”,
  i po zatrzymaniu włącza wyłączone urządzenie automatycznie przy następnym podłączeniu;
* **dedykowany hotkey** także do zatrzymania **wszystkich urządzeń naraz** (obok Win+S i klawisza per urządzenie);
* **forced stopping** — przy otwartych programach Zentimo deklaruje „mądre odblokowywanie” procesów
  i wyładowywanie programów uruchomionych z dysku (my robimy to wyłącznie delikatnie/za zgodą — patrz wnioski);
* **wysuwanie kart pamięci pojedynczo** w czytnikach wieloslotowych (każda karta z osobna,
  z własną inspekcją blokad) zamiast zatrzymywania całego czytnika;
* **Drive Letter Management** w pełnym zakresie: ukrywanie **systemowe** pustych slotów czytników,
  przypinanie litery do konkretnego urządzenia, zakazywanie liter oraz **montowanie urządzeń
  jako folderu NTFS**;
* **Portable device settings** — nazwa, obrazek i lista szybkiego uruchamiania zapisane raz
  „wyjeżdżają” z urządzeniem na inne komputery z Zentimo (ustawienia trzymane przy nośniku);
* **Powerful Autorun** — jak wyżej (też przed odłączeniem: backup, odmontowanie TrueCrypta);
* **Speed Test „uczciwy”** — Zentimo mierzy zapis/odczyt dla plików **32 KB, 3 MB i 100 MB**,
  bo duże pliki tylko pokazują teoretyczny sufit, a realna wydajność pendrive’ów pada na małych plikach;
  średnia z trzech pomiarów ma odzwierciedlać praktyczną prędkość;
* **Encrypted Volumes** — kontenery TrueCrypt/VeraCrypt/CipherShed na dyskach zewnętrznych widoczne
  w menu urządzenia, automatyczne montowanie/odmontowywanie przy podłączeniu/odłączeniu
  (też z pokazaniem procesów blokujących zaszyfrowany wolumen).

**Co bierzemy:** autorun z parametrami per urządzenie oraz CLI (faza 6); wykrywanie strategii
„usuń vs wyłącz” dla SATA bez wsparcia eject wraz z fallbackiem-disable i auto-enable przy replug
(faza 3); rozmiary/wolne miejsce w menu (od razu); hotkey „wszystkie naraz” (faza 5).
Launcher aplikacji portable, ustawienia przenośne przy nośniku i test prędkości (32 KB/3 MB/100 MB)
to naturalne dodatki GUI po stabilnym rdzeniu (faza 8 / v2) — nie blokują pierwszego wydania.
DLM bierzemy etapami: najpierw ukrywanie pustych slotów z menu, systemowe przypinanie/zakazy liter
i montowanie jako folder NTFS dopiero w fazie 6 z backupem. Obsługę zaszyfrowanych kontenerów
odkładamy do v2: wymaga integracji z VeraCrypt i ostrożnego zarządzania hasłami
(poza zakresem „bezpieczne odłączanie”).

## 3. USB Disk Ejector (Quick and Easy Software / bgbennyboy)

**Jak działa:** lekki, przenośny program bez instalacji i bez uprawnień administratora, który:

* odłącza USB/FireWire/karty szybciej niż dialog Windows; podwójne kliknięcie = odłącz,
  menu zasobnika jak natywna ikona Windows;
* **CLI jest kartą przetargową:** `/REMOVELETTER`, `/REMOVENAME` (częściowe nazwy ze `*`),
  `/REMOVELABEL`, `/REMOVEMOUNTPOINT`, `/REMOVETHIS` (dysk, z którego działa sam program),
  `/EJECTCARD`, `/NOSAVE`, `/CFGDIR` — do skrótów, .bat-ów i launcherów typu PStart;
* potrafi odłączyć dysk, **na którym sam działa** (zapisuje ustawienia obok exe, config tylko po zmianie);
* zamyka okna Explorera należące do dysku przed wysunięciem (gdy Windows Vista tego nie robił)
  i wykrywa aplikacje **uruchomione z dysku** (nie tylko pliki otwarte przez inne aplikacje) z opcją ich zamknięcia;
* grupuje partycje jako jedną pozycję (tooltip z literami), obsługuje mountpointy w folderach,
  definiowanie czytników kart, karty pamięci zamiast całego czytnika.

**Co bierzemy:** semantykę CLI 1:1 w formie nowoczesnej (`--letter/--name/--label/--mountpoint/--this-drive`,
glob `*`, `--media-only` ≡ `/EJECTCARD`), tryb przenośny (`portable.txt` + config obok exe),
grupowanie partycji, obsługę mountpointów w folderze (core/CLI — GUI w fazie 2+),
uruchomienie bez administratora. Zamknięcie okien Explorera per dysk robimy dopiero, gdy ruch
dokładnie przypisze okno do wolumenu (COM `IShellWindows`) — faza 5, nie zgadujemy po tytule okna.

## 4. Hot Eject (yemikudaisi/hot-eject, C#/.NET + WPF)

**Jak działa:** minimalistyczny tray utility: przypisywalny hotkey (domyślnie Ctrl+Alt+Z) odłącza
wszystkie lub wskazany dysk, drugi hotkey (Ctrl+Alt+O) pokazuje opcje, powiadomienia toast,
preferencje, lokalizacja EN/Yoruba. W `HotEject.Core` wydzielona logika z bibliotekami wejścia.

**Co bierzemy:** ideę „jeden klawisz = menu/odłącz” i konfigurowalności hotkeya (u nas dodatkowo
globalny klawisz Safety Remove otwierający panel + opcjonalny klawisz per urządzenie w fazie 5).
**Czego nie bierzemy:** zależności od .NET runtime, rozwoju „od strony TODO” — u nas hotkey jest
funkcją rdzenia GUI od początku, a TODO-typu „autorun/CLI/reconnect” są w planie jako fazy, nie marzenia.

## 5. Let Go (domjancik/let-go, .NET 8/WinForms) — wzorzec uczciwości i architektury

**Jak działa (bardzo wartościowe dla nas, bo udokumentowane uczciwie):**

* taca natychmiast pokazuje panel z **danych z cache** (pierwszy start pokazuje postęp wykrywania,
  kolejne otwarcia reużywają ostatniej migawki); wykrywanie i inspekcja uchwytów idą
  w izolowanych workerach (budżety czasu: wykrywanie 8 s, inspekcja blokad 5 s z wynikami cząstkowymi),
  odświeżenie w tle co 20 s, **jedna operacja naraz**. Odczyty są anulowane przed rozpoczęciem ejecta,
  natomiast sam eject celowo **nie ma sztucznego terminu anulowania** — anulowane żądanie usunięcia
  i tak nie daje gwarancji, że system go nie wykonał;
* „In use/Reveal” pokazuje procesy z uchwytami plików, PID-y i ścieżki — z zastrzeżeniem, że to
  wskaźnik best-effort (otwarty uchwyt może być bezczynny; mmap i uchwyty jądrowe mogą być niewidoczne,
  inspekcja nie jest dowodem, że dysk jest nieużywany). Technicznie: natywna rozszerzona tabela uchwytów
  (`NtQuerySystemInformation`), duplikowanie uchwytów plików do inspekcji, rozwiązywanie ścieżek przez
  `GetFinalPathNameByHandle` bez rekurencyjnego chodzenia po plikach; układ tabeli nie jest publicznym
  kontraktem Win32, więc jej awaria jest raportowana jako inspekcja niekompletna, nie jako czysty wynik;
* **Soft unlink:** najpierw normalne safe-removal; przy wecie skan właścicieli → prośba o normalne
  zamknięcie aplikacji (`WM_CLOSE`), odczekanie, ponowienie. Nigdy nie zamyka cudzych uchwytów siłą
  i nie zabija procesu;
* **Hard unlink:** odśwież właścicieli, pokaż dokładną listę do potwierdzenia, sprawdź ponownie tylko
  te procesy, zakończ wyłącznie zaakceptowane (weryfikacja czasu utworzenia procesu przeciw reuse PID;
  bez procesów krytycznych/serwisowych/Explorera), dopiero potem safe-removal. Weto po tym nadal jest porażką;
* **cel „2 sekund”** dla bezczynnych urządzeń (bezpośrednia ścieżka PnP, bez wstępnego skanu blokad);
  po 2 s panel pokazuje upływający czas i zostaje responsywny, zamiast udawać zakończenie operacji
  (flush sterownika, monit o zamknięcie czy inspekcja mogą potrwać dłużej). Sukces tylko po `CR_SUCCESS`
  z `CM_Request_Device_Eject` — program nie udaje sukcesu i nie odmontowuje siłą zajętego systemu plików.
  Zakres: lokalne dyski wymienne z literą dysku, partycje grupowane po wybranym węźle PnP (safe-removal
  dotyczy całego urządzenia, także wolumenów bez litery); dyski wewnętrzne/systemowe wyłączone,
  **napędów sieciowych, optycznych i mountpointów wyłącznie katalogowych celowo nie oferuje**;
* interfejs podąża za motywem Windows (`AppsUseLightTheme`, reaguje na zmianę ustawienia bez utraty operacji),
  ikony rysowane natywnie i rozdzielczo-niezależnie; brak wymuszania administratora (jako administrator
  widać więcej uchwytów obcych procesów); karty urządzeń skalują się z oknem i przewijają przy długich listach,
  dialog szczegółów ma responsywną tabelę ze skracanymi ścieżkami (pełna po najechaniu),
  fokus klawiatury jest zawsze widoczny, a dialog hard unlink **zaczyna z fokusem na „Cancel”**;
* ikony zasobnika mają warianty wg motywu **paska zadań** (`SystemUsesLightTheme`, niezależnie od motywu aplikacji):
  mięta na ciemnym pasku, głęboka zieleń na jasnym; pliki `.ico` obejmują rozmiary 16–256 px
  i da się je regenerować narzędziem `IconBuilder` z repo;
* testy, które nie dotykają nośników: suite UI sprawdza układy minimalny/szeroki, dopasowanie tekstów akcji,
  ostrzeżenia potwierdzeń i stany empty/loading/partial/many (też symulacja 96 DPI i motywu jasnego,
  kontrola kontrastu), a tryb smoke `--ui-check` zapisuje podglądy panelu w pięciu stanach
  (`ready/empty/checking/partial/many`). Suite integracyjna celowo nie wykonuje destrukcyjnych testów
  na dowolnie podłączonych dyskach (tylko jednorazowy, disposable proces testowy);
* pierwsze publiczne wydanie jest **niepodpisane** (z checksumami w notatkach wydania, jawnie zadeklarowane);
  autor zapowiada też migrację z .NET 8 (poza wsparciem Microsoft) na wspierane runtime.

**Co bierzemy (prawie 1:1 jako zasady):** workery i cache w GUI (z budżetami czasu i wynikami częściowymi),
soft-before-hard, weryfikację PID po czasie utworzenia procesu, brak fałszywego sukcesu, grupowanie po węźle PnP,
motyw systemowy, szczere komunikaty o niekompletności inspekcji, podpisywanie jako warunek publikacji
(u nas od razu w planie wydania). Dodatkowo z drugiej połowy README: anulowanie odczytów przed ejectem
(z celowym brakiem deadline'u na samym ejectcie), licznik upływu czasu po 2 s, dialogi destrukcyjne
z fokusem na „Cancel”, warianty ikony zasobnika wg motywu paska oraz smoke-podglądy UI bez sprzętu.
**Świadomie inaczej niż Let Go:** obsługujemy też mountpointy w folderach (jak USB Disk Ejector)
i selekcję CLI (litera/nazwa/etykieta) — Let Go celowo ogranicza zakres do wolumenów z literą.

## 6. Natywne „Bezpiecznie usuń sprzęt” (Windows) — punkt odniesienia

Działa przez ten sam `CM_Request_Device_EjectW`, ale pokazuje generyczne nazwy, nie ukrywa urządzeń,
nie pokazuje blokujących procesów (poza lakonicznym komunikatem), nie wraca urządzeniem, nie ma autoruna
ani sensownego CLI. Cała wartość dodana konkurencji (i Ejectry) sprowadza się do warstwy informacyjnej
i automatyki wokół tego samego wywołania systemowego — plus obsługa kart (media eject) i power-off.

---

## 7. Tabela funkcji

| Funkcja | Windows natywne | Safely Remove | Zentimo | USB Disk Ejector | Hot Eject | Let Go | **Ejectra** |
|---|---|---|---|---|---|---|---|
| Menu zasobnika z prawdziwymi nazwami/ikonami urządzeń | ❌ (generyczne nazwy) | ✅ | ✅ | ✅ | 🟡 (tray+hotkey) | ✅ panel | ✅ (faza 5) |
| Ukrywanie urządzenia z menu, własne nazwy/ikony | ❌ | ✅ | ✅ | 🟡 (nazwy slotów) | ❌ | ❌ | ✅ nazwy+ukrywanie (core), ikony 🟡 |
| Grupowanie partycji dysku w 1 pozycję | ❌ | ✅ | ✅ | ✅ (tooltip) | 🟡 | ✅ | ✅ core |
| Jeden globalny hotkey otwierający menu | ❌ | ✅ (Win+S) | ✅ | 🟡 (skróty własne) | ✅ (Ctrl+Alt+Z) | ❌ | ✅ (faza 5) |
| Hotkey per urządzenie | ❌ | ✅ | ✅ | ✅ (skróty .exe) | 🟡 (1 dysk) | ❌ | 🟡 (faza 5) |
| Strategia „usuń” vs „wyłącz” (SATA bez wsparcia eject + auto-enable przy replug) | ❌ | 🟡 (disable ręczne) | ✅ auto-wykrywanie | ❌ | ❌ | ❌ | 🟡 faza 3 (fallback disable) |
| Pokazanie procesów blokujących (z PID/nazwą) | ❌ | ✅ unlocker | ✅ | 🟡 aplikacje z dysku | ❌ (TODO autora) | ✅ Reveal | ✅ Restart Manager (faza 4), ścieżki plików 🟡 |
| Delikatne zamknięcie blokującej aplikacji (`WM_CLOSE`) | ❌ | ✅ | ✅ | 🟡 zamykanie aplikacji z dysku | ❌ | ✅ Soft unlink | ✅ (faza 4) |
| Zakończenie procesu po potwierdzeniu (+anti-reuse-PID) | ❌ | ✅ (w unlockerze) | ✅ | ❌ | ❌ | ✅ Hard unlink | ✅ (faza 4/5) |
| Wymuszone zamknięcie cudzych uchwytów plików | ❌ | ✅ (deklarowane) | ✅ | ❌ | ❌ | ❌ (świadomie) | ❌ (świadomie — tylko uczciwe API) |
| Powrót urządzenia bez replug („Return”) | ❌ | ✅ | ✅ | 🟡 (wyjęcie/włożenie karty) | ❌ (TODO) | ❌ | ✅ (`CM_Enable_DevNode`, faza 3) |
| Power-off urządzenia przy odłączaniu | ❌ (zależne od huba) | ✅ | ✅ | ❌ | ❌ | ❌ | 🟡 opcja w core (faza 3, zwykle admin) |
| Wysuwanie karty (czytnik zostaje) | 🟡 | ✅ | ✅ | ✅ `/EJECTCARD` | 🟡 | 🟡 (cały węzeł) | ✅ (faza 3) |
| Autorun: podłączenie / **przed** odłączeniem / po | ❌ | ✅ (też przed) | ✅ | 🟡 (przez CLI) | ❌ (TODO) | ❌ | ✅ CLI `before_eject` (szkielet), GUI 🟡 (faza 6) |
| CLI do skryptów (litera/nazwa/etykieta/mountpoint) | ❌ | ✅ `usr.exe` | ✅ | ✅ | ❌ (TODO) | ❌ | ✅ (szkielet, faza 1) |
| Kody wyjścia dla skryptów (0/2/3/4) | n/d | 🟡 | 🟡 | 🟡 | n/d | n/d | ✅ zaprojektowane |
| Przenośność: działa z własnego pendrive’a, config obok exe | ❌ | 🟡 | 🟡 | ✅ | 🟡 | ✅ ZIP | ✅ tryb `portable.txt` (core) |
| Zarządzanie literami (ukryj sloty, przypnij/zakaz liter, montowanie jako folder NTFS) | ręcznie (digmgmt) | ✅ | ✅ | ❌ | ❌ | ❌ | 🟡 faza 6 (ostrożnie, z backupem rejestru) |
| Wyłączanie urządzenia trwale (disable) | Menedżer urządzeń | ✅ | ✅ | ❌ | ❌ | ❌ | 🟡 (ten sam mechanizm co power-off) |
| Test prędkości dysku | ❌ | ❌ | ✅ | ❌ | ❌ | ❌ | ❌ v1 → 🟡 v2 |
| Launcher aplikacji portable z menu | ❌ | 🟡 | ✅ | przez CLI/skróty | ❌ | ❌ | 🟡 v2 |
| Wolumeny zaszyfrowane (VeraCrypt itp.) jako urządzenia | ❌ | 🟡 (przez autorun) | ✅ | ❌ | ❌ | ❌ | ❌ v1 → 🟡 v2 |
| Motyw jasny/ciemny za Windows | system | 🟡 | 🟡 | ❌ | ❌ | ✅ | ✅ `AppsUseLightTheme` (szkielet) |
| Podglądy/smoke UI w stanach empty/loading/partial bez sprzętu | ❌ | ❌ | ❌ | ❌ | ❌ | ✅ `--ui-check` + suite UI | 🟡 inspiracja (faza 5) |
| Bez administratora w typowym użyciu | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |
| Własny sterownik jądrowy | n/d (system) | ❌ | ❌ | ❌ | ❌ | ❌ | ❌ (świadomie; patrz podpisywanie) |
| Podpis cyfrowy binarek | ✅ (Microsoft) | ✅ | ✅ | zwykle nie | niejawny | ❌ (jawnie unsigned) | 🟡 Trusted Signing (faza 7) |
| Open source | ❌ | ❌ | ❌ | ✅ | ✅ | ✅ | ✅ Rust |

## 8. Wnioski projektowe (decyzje wynikające z analizy)

1. **Sukces = tylko potwierdzenie systemu.** Bierzemy to z Let Go wprost; komunikaty Safely Remove
   („forced stop”) zastępujemy precyzyjnym rozróżnieniem soft-close vs zakończenie procesu.
2. **CLI jak USB Disk Ejector, elegancja jak Safely Remove.** Selekcja urządzenia literą/nazwą glob/
   etykietą/mountpointem/własnym dyskiem + kody wyjścia; reguły autorun bogatsze niż „uruchom X”.
3. **Worker + cache jak Let Go.** Kliknięcie zasobnika nigdy nie wykonuje synchronicznych zapytań
   do magazynu; operacje PnP mogą trwać tyle, ile sterownik — UI ma to pokazywać, nie udawać.
4. **Bez drivera.** Cała konkurencja działa w user-mode; własny `.sys` niczego by nie ułatwił,
   a podpisałby nas pod WHQL i ryzykiem BSOD. Podpisujemy binaria (faza 7).
5. **Zakres v1 świadomie węższy niż Zentimo/Safely Remove w dodatkach** (DLM, speedtest, TrueCrypt):
   najpierw niezawodne: wykrywanie → odłączenie → blokady → powrót → GUI/CLI. Dodatki faza 6–8/v2.
6. **Strategia per urządzenie: „usuń” albo „wyłącz” (lekcja Zentimo/SATA).** Nie każdy hot-plug
   da się wysunąć przez PnP-eject — część kontrolerów SATA wspiera tylko wyłączenie devnode.
   Ejectra ma wykrywać tę potrzebę i uczciwie raportować zastosowaną drogę (wyłączenie ≠ wysunięcie),
   a wyłączone urządzenie włączać z powrotem przy następnym podłączeniu, zamiast zostawiać użytkownika
   z „martwym” dyskiem do klikania w Menedżerze urządzeń.
