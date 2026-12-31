<#
.SYNOPSIS
  Buduje Ejectrę w trybie release i pakuje wersję przenośną (portable ZIP).
.DESCRIPTION
  Wymaga: Rust stable (MSVC), Windows SDK (linker + rc).
  Wynik: dist\ejectra.exe, dist\ejectra-cli.exe, ejectra-portable.zip (+ SHA256).
  UWAGA: artefakty są NIEPODPISANE, dopóki nie uruchomisz scripts/sign.ps1
  (niepodpisany .exe wywołuje SmartScreen „nieznany wydawca”). Patrz plan-dzialania.md, faza 7.
#>
[CmdletBinding()]
param([switch]$SkipTests)

$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')

if (-not $SkipTests) {
    cargo test --workspace
    if ($LASTEXITCODE -ne 0) { throw "cargo test nie powiódł się" }
}

cargo build --release -p ejectra -p ejectra-cli
if ($LASTEXITCODE -ne 0) { throw "cargo build nie powiódł się" }

New-Item -ItemType Directory -Force dist | Out-Null
Copy-Item target/release/ejectra.exe dist/ -Force
Copy-Item target/release/ejectra-cli.exe dist/ -Force
Copy-Item README.md dist/ -Force

$zip = 'ejectra-portable.zip'
if (Test-Path $zip) { Remove-Item $zip }
Compress-Archive -Path dist/* -DestinationPath $zip
Get-FileHash $zip -Algorithm SHA256 | Format-List | Out-String | Tee-Object "$zip.sha256.txt"

Write-Host "`nGotowe: $zip (NIEPODPISANE — uruchom scripts/sign.ps1 przed publikacją)"
