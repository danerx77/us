<#
.SYNOPSIS
  Podpisuje binaria Ejectry (Authenticode) — certyfikatem lokalnym (test) albo Azure Trusted Signing (produkcja).
.PARAMETER Mode
  Local        — certyfikat z magazynu (thumbprint), sygnatura + timestamp RFC3161.
  TrustedSigning — wymaga pliku metadata usługi Azure Trusted Signing (patrz plan-dzialania.md, faza 7).
.PARAMETER Thumbprint
  Odcisk certyfikatu (tryb Local). Certyfikat musi obsługiwać podpisywanie kodu (CodeSigning EKU).
.EXAMPLE
  .\scripts\sign.ps1 -Mode Local -Thumbprint AA11BB22...
.NOTES
  Podpisanie samego .exe wystarczy dla SmartScreen; ewentualny instalator MSI podpisujemy osobno.
  NIE podpisujemy niepełnych buildów — najpierw pełne testy na Windows (cargo test --workspace).
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][ValidateSet('Local', 'TrustedSigning')][string]$Mode,
    [string]$Thumbprint,
    [string]$TimestampUrl = 'http://timestamp.digicert.com',
    [string[]]$Files = @('dist\ejectra.exe', 'dist\ejectra-cli.exe')
)

$ErrorActionPreference = 'Stop'
$signtool = Get-Command signtool.exe -ErrorAction SilentlyContinue
if (-not $signtool) {
    # Szukamy w najnowszym Windows SDK (typowa lokalizacja na maszynie deweloperskiej).
    $candidate = Get-ChildItem 'C:\Program Files (x86)\Windows Kits\10\bin\*\x64\signtool.exe' |
        Sort-Object FullName -Descending | Select-Object -First 1
    if (-not $candidate) { throw 'Nie znaleziono signtool.exe — zainstaluj Windows SDK.' }
    $signtoolPath = $candidate.FullName
} else {
    $signtoolPath = $signtool.Source
}

foreach ($file in $Files) {
    if (-not (Test-Path $file)) { throw "Brak pliku: $file (najpierw scripts/build-release.ps1)" }
    if ($Mode -eq 'Local') {
        if (-not $Thumbprint) { throw 'Tryb Local wymaga -Thumbprint.' }
        & $signtoolPath sign /fd SHA256 /tr $TimestampUrl /td SHA256 /sha1 $Thumbprint $file
    } else {
        # Azure Trusted Signing CLI: wymaga zainstalowanego `azuresigntool`/usługi w chmurze
        # oraz pliku metadata (endpoint, konto, certyfikat). Konfigurujemy w CI sekretem,
        # NIE commitujemy poświadczeń. Docelowo: workflow_dispatch z wyborem środowiska.
        throw 'Tryb TrustedSigning: skonfiguruj sekrety Azure w CI (patrz plan-dzialania.md, faza 7) — świadomie blokujemy lokalne uruchomienie bez nich.'
    }
    if ($LASTEXITCODE -ne 0) { throw "Podpisywanie $file nie powiodło się" }
    & $signtoolPath verify /pa $file
    if ($LASTEXITCODE -ne 0) { throw "Weryfikacja podpisu $file nie powiodła się" }
    Write-Host "Podpisano i zweryfikowano: $file"
}
