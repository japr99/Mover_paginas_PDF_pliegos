# Compila "Mover paginas Cortadas 2027" y genera el instalador (Inno Setup 6).
# Uso: abre PowerShell en la raiz del proyecto y ejecuta  .\build_instalador.ps1
# (si PowerShell bloquea scripts:  powershell -ExecutionPolicy Bypass -File .\build_instalador.ps1)
#
# Pasos: localizar/instalar ISCC -> compilar en release -> leer la version
# de Cargo.toml (fuente unica de verdad) -> iscc -> dist-installers\.
$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot

# --- 1. Localizar/instalar Inno Setup 6 (ISCC) ---
$candidates = @(
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
    "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
)
$iscc = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) {
    if (Get-Command iscc -ErrorAction SilentlyContinue) {
        $iscc = "iscc"
    } else {
        Write-Host "[build] Inno Setup 6 no esta instalado; instalando con winget..."
        winget install --id JRSoftware.InnoSetup -e --accept-package-agreements --accept-source-agreements
        $iscc = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
        if (-not $iscc) {
            throw "No se pudo instalar Inno Setup 6. Instalalo a mano desde https://jrsoftware.org/isdl.php y vuelve a ejecutar este script."
        }
    }
}
Write-Host "[build] Inno Setup: $iscc"

# --- 2. Compilar la app en release y dejar la copia con nombre final ---
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    # rustup añade .cargo\bin al PATH de usuario; sesiones ya abiertas no lo tienen.
    $env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
}
if (Get-Command cargo -ErrorAction SilentlyContinue) {
    cargo build --release
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    Copy-Item "target\release\mover_paginas_2027.exe" -Destination "Mover paginas Cortadas 2027.exe" -Force
} elseif (-not (Test-Path "Mover paginas Cortadas 2027.exe")) {
    throw "Falta 'Mover paginas Cortadas 2027.exe' en la raiz y no hay cargo para compilarlo."
}

# --- 3. Version desde Cargo.toml (no escribir versiones a mano) ---
$cargo = Get-Content "Cargo.toml" -Raw
if ($cargo -match '(?m)^version\s*=\s*"([^"]+)"') { $ver = $Matches[1] } else { $ver = "0.0.0" }
$outName = "Mover_Paginas_Cortadas_2027_${ver}_Win_x64_Installer"
Write-Host "[build] Version: $ver"

# --- 4. Generar el instalador ---
& $iscc "/DAppVersion=$ver" "/DAppTitle=Mover paginas Cortadas 2027 $ver" "/DOutputName=$outName" "installer.iss"
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host ""
Write-Host "Listo: $(Join-Path $PSScriptRoot "dist-installers\$outName.exe")"
