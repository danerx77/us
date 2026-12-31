@echo off
rem =====================================================================
rem  Ejectra - budowanie wersji release (GUI + CLI) jednym kliknieciem
rem  Uzycie:  build.bat          buduje exe do dist\ i zipa przenosnego
rem           build.bat test     dodatkowo uruchamia cargo test
rem  Wymaga:  Rust stable (cargo) w PATH. Ikona (ejectra.ico) jest juz
rem           w repo i zostanie osadzona w ejectra.exe przez build.rs.
rem =====================================================================
setlocal EnableExtensions
title Ejectra - budowanie EXE
cd /d "%~dp0"

echo.
echo === Ejectra: budowanie EXE (release) ===
echo Katalog: %CD%
echo.

rem --- 1. Czy jest cargo? ---
where cargo >nul 2>&1
if errorlevel 1 (
    echo [BLAD] Nie znaleziono cargo w PATH.
    echo Zainstaluj Rust stable z https://rustup.rs i uruchom ponownie.
    goto :fail
)

rem --- 2. Ikona: jest w repo; brak pliku odtworzy skrypt w Pythonie ---
if not exist "apps\ejectra\ejectra.ico" (
    where python >nul 2>&1
    if errorlevel 1 (
        echo [OSTRZEZENIE] Brak apps\ejectra\ejectra.ico i brak Pythona - exe powstanie bez ikony.
    ) else (
        echo Generuje ikone aplikacji (scripts\generate_icon.py)...
        python scripts\generate_icon.py
        if errorlevel 1 echo [OSTRZEZENIE] Generowanie ikony nie powiodlo sie - exe bez ikony.
    )
)

rem --- 3. Opcjonalnie testy ---
if /I "%~1"=="test" (
    echo Uruchamiam cargo test --workspace ...
    cargo test --workspace
    if errorlevel 1 goto :fail
)

rem --- 4. Budowanie release ---
echo Buduje: cargo build --release -p ejectra -p ejectra-cli
cargo build --release -p ejectra -p ejectra-cli
if errorlevel 1 goto :fail

rem --- 5. Pakiet do dist\ (+ ZIP jesli jest PowerShell) ---
if not exist dist mkdir dist
copy /Y "target\release\ejectra.exe"     "dist\ejectra.exe"     >nul
copy /Y "target\release\ejectra-cli.exe" "dist\ejectra-cli.exe" >nul
copy /Y "README.md"                      "dist\README.md"       >nul
echo Skopiowano exe do dist\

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
if "%~1"=="" pause
exit /b 0

:fail
echo.
echo *** BUDOWANIE NIE POWIODLO SIE ***
if "%~1"=="" pause
exit /b 1
