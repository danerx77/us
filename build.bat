@echo off
rem --- Wrapper: loguje caly przebieg do log.txt i NIGDY nie zamyka okna po cichu.
rem     Dzieki temu blad zawsze zostaje na ekranie i w pliku log.txt.
rem     (Tee-Object z PS 5.1 nie ma -Encoding, stad zapis linia po linii.)
setlocal EnableExtensions EnableDelayedExpansion
if not defined EJECTRA_BUILD_INNER (
    set "EJECTRA_BUILD_INNER=1"
    set "BUILD_LOG=%~dp0log.txt"
    echo === Ejectra build %DATE% %TIME% ===> "!BUILD_LOG!"
    echo [build.bat] Pelny zapis przebiegu trafia do: !BUILD_LOG!
    call "%~f0" %* 2>&1 | powershell -NoProfile -ExecutionPolicy Bypass -Command "$input | ForEach-Object { $_; Add-Content -Path '%~dp0log.txt' -Value $_ -Encoding utf8 }"
    echo.
    echo [build.bat] Koniec przebiegu. Pelny zapis: log.txt
    echo [build.bat] Jesli cos sie wywalilo - wyslij zawartosc log.txt albo ostatnie linie bledu powyzej.
    pause
    exit /b !ERRORLEVEL!
)
rem =====================================================================
rem  Ejectra - budowanie EXE jednym kliknieciem (Windows)
rem
rem  Uzycie:  build.bat          sprawdz + zbuduj
rem           build.bat test     najpierw cargo test, potem zbuduj
rem
rem  Co robi za pierwszym razem (potem juz zainstalowane - nie pobiera):
rem   1. sprawdza cargo (Rust) - gdy brakuje: pobiera rustup-init.exe
rem      i instaluje Rust stable dla uzytkownika (bez administratora),
rem   2. sprawdza narzedzia kompilatora MSVC (link.exe, potrzebne przy
rem      buildzie Rust pod windows-msvc) - gdy brakuje: pobiera Visual
rem      Studio Build Tools 2022 z obciazeniem C++ i instaluje.
rem      Ta czesc wymaga kilku GB miejsca i pokazuje monit UAC.
rem  Potem buduje release (GUI z ikona + CLI) do dist\ i robi ZIP.
rem =====================================================================
setlocal EnableExtensions EnableDelayedExpansion
title Ejectra - budowanie EXE
cd /d "%~dp0"

echo.
echo === Ejectra: budowanie EXE (release) ===
echo Katalog: %CD%
echo Pierwsze uruchomienie moze pobrac Rust i Visual Studio Build Tools
echo (kilka GB) - pozniej instalacja juz jest i nic nie jest pobierane.
echo.

rem =====================================================================
rem  1) RUST / CARGO
rem =====================================================================
:check_cargo
where cargo >nul 2>&1
if not errorlevel 1 goto :cargo_found
if exist "%USERPROFILE%\.cargo\bin\cargo.exe" (
    set "PATH=%USERPROFILE%\.cargo\bin;!PATH!"
    goto :check_cargo
)
if defined RUST_TRIED goto :fail_no_cargo
set "RUST_TRIED=1"
goto :install_rust

:cargo_found
for /f "delims=" %%V in ('cargo --version 2^>nul') do echo Znaleziono Rust: %%V
for /f "delims=" %%T in ('rustup show active-toolchain 2^>nul') do set "ACTIVE_TC=%%T"
if not defined ACTIVE_TC goto :check_linker
set "TC_CHECK=!ACTIVE_TC!"
if "!TC_CHECK:-msvc=!"=="!TC_CHECK!" goto :tc_switch
goto :check_linker

:tc_switch
echo [RUST] Aktywny toolchain nie jest windows-msvc - przelaczam na stable-x86_64-pc-windows-msvc...
rustup default stable-x86_64-pc-windows-msvc
if errorlevel 1 echo [OSTRZEZENIE] Nie udalo sie przelaczyc toolchaina - build moze sie nie udac bez linkera GNU.
goto :check_linker

:install_rust
echo.
echo [RUST] Brak cargo - pobieram instalator Rust (rustup-init.exe)...
set "RUSTUP=%TEMP%\rustup-init.exe"
if exist "%RUSTUP%" del /Q "%RUSTUP%"
powershell -NoProfile -ExecutionPolicy Bypass -Command "try { [Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12; Invoke-WebRequest -Uri 'https://win.rustup.rs/x86_64' -OutFile '%RUSTUP%' } catch { exit 1 }"
if not exist "%RUSTUP%" curl.exe -L --fail -o "%RUSTUP%" https://win.rustup.rs/x86_64
if not exist "%RUSTUP%" goto :fail_rust_download
echo [RUST] Instaluje Rust stable (profil minimal, dla biezacego uzytkownika)...
"%RUSTUP%" -y --default-toolchain stable --profile minimal
if errorlevel 1 goto :fail_rust_install
set "PATH=%USERPROFILE%\.cargo\bin;!PATH!"
rem Dogrywamy formatowanie/lint (nieblokujace, gdyby sie nie udalo):
rustup component add rustfmt clippy >nul 2>&1
echo [RUST] Rust zainstalowany.
goto :check_cargo

rem =====================================================================
rem  2) LINKER MSVC (link.exe) - wymagany przez Rust windows-msvc
rem =====================================================================
:check_linker
set "VS_PATH="
set "MSVC_FOUND="
set "VSWHERE=%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe"
if exist "!VSWHERE!" (
    for /f "usebackq delims=" %%I in (`"!VSWHERE!" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath`) do set "VS_PATH=%%I"
)
if defined VS_PATH (
    for /d %%D in ("!VS_PATH!\VC\Tools\MSVC\*") do (
        if exist "%%D\bin\Hostx64\x64\link.exe" set "MSVC_FOUND=1"
    )
)
if defined MSVC_FOUND goto :linker_ok
if defined VS_TRIED goto :fail_no_linker
set "VS_TRIED=1"
goto :install_vs

:linker_ok
echo [OK] Narzedzia MSVC (linker) sa dostepne.
goto :after_linker

:install_vs
echo.
echo [MSVC] Brak Visual Studio C++ Build Tools (linker link.exe).
echo Rust pod windows-msvc potrzebuje ich do zbudowania plikow .exe.
set "VS_ANS="
set /p "VS_ANS=Pobrac i zainstalowac Visual Studio Build Tools 2022? (kilka GB, wymagany administrator) [T/N - Enter=T]: "
if /I "!VS_ANS!"=="N" goto :fail_no_linker
set "VSBT=%TEMP%\vs_BuildTools.exe"
if exist "%VSBT%" del /Q "%VSBT%"
echo [MSVC] Pobieram Visual Studio Build Tools...
powershell -NoProfile -ExecutionPolicy Bypass -Command "try { [Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12; Invoke-WebRequest -Uri 'https://aka.ms/vs/17/release/vs_BuildTools.exe' -OutFile '%VSBT%' } catch { exit 1 }"
if not exist "%VSBT%" curl.exe -L --fail -o "%VSBT%" https://aka.ms/vs/17/release/vs_BuildTools.exe
if not exist "%VSBT%" goto :fail_vs_download
echo [MSVC] Instaluje obciazenie C++ (VS Build Tools) - to moze potrwac kilka minut...
"%VSBT%" --quiet --wait --norestart --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended
if "%ERRORLEVEL%"=="3010" goto :check_linker
if "%ERRORLEVEL%"=="1641" goto :check_linker
if errorlevel 1 goto :fail_vs_install
echo [MSVC] Visual Studio Build Tools zainstalowane.
goto :check_linker

:after_linker
rem =====================================================================
rem  3) IKONA (jest w repo; odtwarzamy tylko, gdy jej brakuje)
rem =====================================================================
rem UWAGA: bez blokow (...) - echo z nawiasem w bloku wywala cmd
rem bledem "... was unexpected at this time". Wersja liniowa na goto:
if exist "apps\ejectra\ejectra.ico" goto :after_icon
where python >nul 2>&1
if not errorlevel 1 goto :gen_icon
echo [OSTRZEZENIE] Brak apps\ejectra\ejectra.ico i brak Pythona - exe powstanie bez ikony.
goto :after_icon
:gen_icon
echo Generuje ikone aplikacji...
python scripts\generate_icon.py
if errorlevel 1 echo [OSTRZEZENIE] Generowanie ikony nie powiodlo sie - exe bez ikony.
:after_icon

rem =====================================================================
rem  4) TESTY (tylko z argumentem "test")
rem =====================================================================
if /I "%~1"=="test" (
    echo Uruchamiam cargo test --workspace ...
    cargo test --workspace
    if errorlevel 1 goto :fail
)

rem =====================================================================
rem  5) BUDOWANIE RELEASE
rem =====================================================================
echo Buduje: cargo build --release -p ejectra -p ejectra-cli
echo (pierwszy build pobiera zaleznosci z crates.io - moze potrwac)...
cargo build --release -p ejectra -p ejectra-cli
if errorlevel 1 goto :fail

rem =====================================================================
rem  6) PAKIET: dist\ + ZIP + szybkie sprawdzenie, ze exe dziala
rem =====================================================================
if not exist dist mkdir dist
copy /Y "target\release\ejectra.exe"     "dist\ejectra.exe"     >nul
copy /Y "target\release\ejectra-cli.exe" "dist\ejectra-cli.exe" >nul
copy /Y "README.md"                      "dist\README.md"       >nul
echo Skopiowano exe do dist\
"dist\ejectra-cli.exe" --version
if errorlevel 1 echo [OSTRZEZENIE] ejectra-cli.exe --version zwrocil blad - sprawdz powyzszy komunikat.

where powershell >nul 2>&1
if not errorlevel 1 (
    if exist "ejectra-portable.zip" del /Q "ejectra-portable.zip"
    powershell -NoProfile -Command "Compress-Archive -Path 'dist\*' -DestinationPath 'ejectra-portable.zip'"
    if not errorlevel 1 (
        echo Utworzono ejectra-portable.zip
        powershell -NoProfile -Command "Get-FileHash 'ejectra-portable.zip' -Algorithm SHA256 | Format-List | Out-String" > "ejectra-portable.zip.sha256.txt"
    )
)

echo.
echo *** GOTOWE ***
echo GUI:  dist\ejectra.exe        (po dwukliku: zasobnik + panel urzadzen)
echo CLI:  dist\ejectra-cli.exe    (np. ejectra-cli list / eject --letter E)
if exist "ejectra-portable.zip" echo ZIP:  ejectra-portable.zip
echo.
echo UWAGA: build jest NIEPODPISANY (SmartScreen moze pokazac ostrzezenie).
echo Podpisywanie: scripts\sign.ps1 - patrz docs\podpisywanie.md
echo.
if not defined EJECTRA_BUILD_INNER if "%~1"=="" pause
exit /b 0

rem =====================================================================
rem  BLEDY
rem =====================================================================
:fail_no_cargo
echo [BLAD] Nadal nie ma cargo po instalacji Rust.
echo Sprobuj zamknac i otworzyc terminal, a potem uruchom build.bat ponownie.
goto :fail
:fail_rust_download
echo [BLAD] Nie udalo sie pobrac rustup-init.exe (https://win.rustup.rs/x86_64).
echo Sprawdz polaczenie z internetem albo zainstaluj Rust recznie z https://rustup.rs
goto :fail
:fail_rust_install
echo [BLAD] Instalator Rust zakonczyl sie bledem.
echo Reczna instalacja: https://rustup.rs  (potem uruchom build.bat ponownie)
goto :fail
:fail_no_linker
echo [BLAD] Brak narzedzi MSVC (link.exe) - bez nich Rust nie zbuduje .exe.
echo Zainstaluj Visual Studio Build Tools 2022 z obciazeniem
echo "Desktop development with C++" (https://visualstudio.microsoft.com/downloads/)
echo albo uruchom build.bat ponownie i wyraz zgode na instalacje.
goto :fail
:fail_vs_download
echo [BLAD] Nie udalo sie pobrac Visual Studio Build Tools.
echo Sprawdz polaczenie z internetem albo pobierz recznie:
echo https://visualstudio.microsoft.com/downloads/ - Build Tools, obciazenie C++.
goto :fail
:fail_vs_install
echo [BLAD] Instalator Visual Studio Build Tools zakonczyl sie bledem.
echo Uruchom build.bat ponownie (instalator zwykle da sie wznowic/dokonczyc).
goto :fail
:fail
echo.
echo *** BUDOWANIE NIE POWIODLO SIE ***
echo Pelny zapis przebiegu: log.txt w folderze projektu.
echo Wskazowka: uruchom z terminala komendy:  build.bat test
echo i wyslij ostatnie linijki bledu (albo plik log.txt).
if not defined EJECTRA_BUILD_INNER if "%~1"=="" pause
exit /b 1
