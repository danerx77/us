# Podpisywanie i sterowniki — jak Ejectra działa z zaufaniem Windows

Krótka odpowiedź: **Ejectra nie potrzebuje własnego sterownika.** Działa w trybie użytkownika (Win32)
i korzysta z podpisanych sterowników systemowych/producentów. Podpisujemy tylko nasze pliki `.exe`
(ew. `.msi`), żeby SmartScreen i antywirusy traktowały je jak oprogramowanie znanego wydawcy.
Ten dokument wyjaśnia dlaczego, czym różnią się rodzaje podpisów i jaką ścieżką iść do wydania 1.0.

---

## 1. Dlaczego nie ma własnego sterownika (`.sys`)?

Bezpieczne odłączanie da się w całości wykonać publicznymi API user-mode:

| Zadanie | API | Kto je wykonuje |
|---|---|---|
| Wykrycie urządzenia | `GetDriveTypeW`, `IOCTL_STORAGE_QUERY_PROPERTY`, `IOCTL_STORAGE_GET_DEVICE_NUMBER`, SetupAPI | kernel32 / sterownik magazynu (disk.sys, storport.sys) |
| Odłączenie dysku | `CM_Request_Device_EjectW` (cfgmgr32) | Menedżer PnP + sterowniki stosu (usbhub/uaspstor/storport + sprzęt) |
| Wysunięcie karty | `FSCTL_LOCK_VOLUME`, `FSCTL_DISMOUNT_VOLUME`, `IOCTL_STORAGE_EJECT_MEDIA` | sterownik magazynu + firmware czytnika |
| Blokady plików | Restart Manager (`RmGetList`) | system |
| Powrót urządzenia | `CM_Enable_DevNode`, `CM_Reenumerate_DevNode` | Menedżer PnP |

Korzyści: brak kodu w jądrze = brak BSOD z naszej winy, brak testów HLK, brak certyfikatu EV do drivera,
instalacja sprowadza się do ZIP-a. Koszt: nie da się (legalnie i bezpiecznie) „siłowo” zamknąć cudzych
uchwytów plików — Win32 tego nie udostępnia; dlatego blokady rozwiązujemy przez `WM_CLOSE`
i (za zgodą) zakończenie procesów, dokładnie jak Let Go/większość narzędzi.

Gdyby kiedyś helper jądrowy był potrzebny (np. niestandardowa obsługa huba USB), ścieżka jest tylko jedna:

1. Organizacja z **certyfikatem EV do podpisywania kodu** (sprzedawany po weryfikacji tożsamości firmy).
2. Zarejestrowanie w **Microsoft Partner Center** (program Windows Hardware).
3. Podpisanie sterownika: **attestation signing** (szybsze, bez HLK, dla sterowników nie-krytycznych)
   albo pełne **WHQL** po przejściu testów HLK (wymagane m.in. dla sterowników systemowych/AV).
4. Secure Boot na docelowych maszynach odrzuci każdy `.sys` bez podpisu Microsoft — nie ma obejścia
   (poza trybem testowym, który odrzucamy jako rozwiązanie produkcyjne).

To jest osobny projekt (miesiące + koszty certyfikatów), nie „faza 3.5”. W planie: świadomie poza zakresem.

## 2. Rodzaje podpisu binariów (`.exe`/`.msi`) — co wybieramy

| Opcja | Koszt / model | SmartScreen | Uwagi |
|---|---|---|---|
| **Azure Trusted Signing** (dawniej Azure Code Signing) | subskrypcyjny, bez fizycznego tokena; tożsamość weryfikowana przez Microsoft | tak — podpis zaufany od dnia 1 (reputacja budowana sygnaturą, nie „iloscią pobrań”) | **rekomendowana dla 1.0**: chmurowy HSM, integracja CI (OIDC/workload identity), brak przechowywania klucza prywatnego w repo |
| Certyfikat EV (token USB/w chmurze od CA) | kilkadziesiąt–kilkaset USD/rok po weryfikacji firmy | tak (klasyczny model) | wymaga firmy; klucz na tokenie/HSM dostawcy (wymóg CA/B Forum: od 2023 klucze tylko w HSM/tokenie) |
| Certyfikat OV (organizacyjny) | tańszy | częściowo — SmartScreen buduje reputację od zera (blokady na początku życia produktu) | akceptowalny tani start, ale pierwszy kontakt użytkowników = ostrzeżenia |
| Certyfikat samopodpisany (Local) | 0 zł | **nie** | tylko do testów pipeline’u (`scripts/sign.ps1 -Mode Local`) |

Zawsze: `SHA256` (`/fd SHA256`) + **timestamp** (`/tr http://timestamp.digicert.com /td SHA256`),
żeby podpis pozostał ważny po wygaśnięciu certyfikatu. Preferuj TSAS/RFC3161 (tr) zamiast starego `/t`.

## 3. Procedura wydania (docelowa, faza 7)

```text
cargo build --release
  → signtool sign /fd SHA256 /tr <tsa> /td SHA256 <ejectra.exe, ejectra-cli.exe, (ew. installer .msi)>
  → signtool verify /pa <plik>           (weryfikacja łańcucha + timestampu)
  → Get-FileHash SHA256  → publikacja: pliki + .sha256 + podpisane ZIP-y (hashe podpisanych plików!)
  → test na czystej maszynie: brak ostrzeżenia „nieznany wydawca”
```

Reguły:

* Podpisujemy **dopiero po zielonych testach** na buildzie docelowym — podpis nie ochroni przed błędem logicznym.
* Prywatny klucz **nigdy** nie trafia do repo ani artefaktów CI dostępnych publicznie;
  w modelu Trusted Signing klucz w ogóle nie opuszcza HSM Microsoft (logowanie CI przez tożsamość obciążenia).
* Po podpisaniu nie modyfikujemy binarek (nawet metadanych) — każda zmiana unieważnia podpis;
  wersjonowanie (FileVersion) ustawiamy **przed** podpisaniem (zasoby `.rc` w buildzie, faza 5).
* Instalator (jeśli MSI) podpisujemy osobno; sam ZIP z EXE podpisujemy przez podpisane EXE w środku.
* Nowe wersje podpisujemy tym samym certyfikatem/profilem — reputacja SmartScreen liczona jest per podpis.

## 4. Manifest i uprawnienia

* Brak `requestedExecutionLevel=requireAdministrator` z założenia: typowe odłączanie USB działa bez ADM.
* Operacje rzadkie wymagające uprawnień (power-off/disable devnode, czasem weto w sesji zdalnej):
  zwracają `AccessDenied` z podpowiedzią. Docelowo GUI proponuje ponownienie **tylko tej operacji**
  przez `ShellExecuteW(runas)` z zachowaniem parametrów — bez przełączania całej aplikacji w administratora na stałe.
* Segmentacja: GUI/CLI korpus nie wymaga usług Windows; autostart = skrót (nie usługa), więc nie ma konta serwisowego ani drivera usługi do podpisania.

## 5. Co z antywirusami i fałszywymi alarmami?

Nowe, niepodpisane narzędzia systemowe (tray + odłączanie + kończenie procesów!) to profil, który AV-y lubią
postrzegać podejrzliwie. Mitygacje:

1. Podpis Trusted Signing/EV od 1.0 (najsilniejszy sygnał reputacji).
2. Reproducible-ish build: publikujemy ścieżkę CI i skrypty (transparentność dla skanerów/analityków).
3. Zgłoszenie artefaktów do głównych vendorów AV (false-positive submission) przy pierwszym wydaniu,
   i check na VirusTotal przed publikacją (z wynikiem w notatkach wydania).
4. Zero zaciemniania/obfuskacji, zero iniekcji procesów, zero ładowania kodu zdalnie — nasze API są jawne:
   query storage, `CM_*`, Restart Manager, `WM_CLOSE`, oraz `TerminateProcess` wyłącznie za zgodą użytkownika,
   z weryfikacją czasu startu PID (udokumentowane w `struktura.md` i kodzie).

## 6. Check-list operatora wydania

- [ ] Build release z czystego checkoutu CI (artefakt z tego runu, nie z dysku dewelopera).
- [ ] `cargo test --workspace` zielony na Windows.
- [ ] Podpis + timestamp + `verify /pa` dla `ejectra.exe`, `ejectra-cli.exe` (i `.msi`, jeśli powstanie).
- [ ] SHA256 z podpisanych plików; sumy opublikowane poza ZIP-em (osobny kanał).
- [ ] Test pierwszego uruchomienia na czystej maszynie (brak SmartScreen-blocka, brak AV-quarantine).
- [ ] Notatki wydania: co nowego, znane ograniczenia, wymagania (Win10 1809+/Win11 x64), licencje.
