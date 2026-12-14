# Empaqueta VozLink para distribuirlo tal cual: compila en release, deja en
# dist\VozLink\ el ejecutable, las cuatro DLL de Steam, steam_appid.txt y LEEME.txt,
# y genera dist\VozLink-<versión>-win64.zip listo para adjuntar a una release.
#
# Uso:
#   powershell -ExecutionPolicy Bypass -File scripts\empaquetar.ps1

$ErrorActionPreference = "Stop"

$raiz = Split-Path -Parent $PSScriptRoot
Set-Location $raiz

Write-Host "== VozLink: compilando release =="
cargo build --release --bin vozlink
if ($LASTEXITCODE -ne 0) {
    throw "cargo build --release ha fallado"
}

$release = Join-Path $raiz "target\release"
$destino = Join-Path $raiz "dist\VozLink"

if (Test-Path $destino) {
    Remove-Item -Path $destino -Recurse -Force
}
New-Item -ItemType Directory -Path $destino -Force | Out-Null

Copy-Item -Path (Join-Path $release "vozlink.exe") -Destination $destino
if (-not (Test-Path (Join-Path $destino "vozlink.exe"))) {
    throw "No se encontró target\release\vozlink.exe"
}

# steam_api64.dll la deja build.rs junto al ejecutable.
$api = Join-Path $release "steam_api64.dll"
if (-not (Test-Path $api)) {
    throw "Falta target\release\steam_api64.dll (¿se compiló con éxito build.rs?)"
}
Copy-Item -Path $api -Destination $destino

# Las tres DLL del cliente embebido se copian de la instalación de Steam local.
function Buscar-Steam {
    $candidatos = @()
    foreach ($vista in @("HKCU:\Software\Valve\Steam", "HKLM:\SOFTWARE\WOW6432Node\Valve\Steam", "HKLM:\SOFTWARE\Valve\Steam")) {
        try {
            $ruta = (Get-ItemProperty -Path $vista -ErrorAction Stop).SteamPath
            if ($ruta) { $candidatos += $ruta }
        } catch { }
    }
    if (${env:ProgramFiles(x86)}) { $candidatos += (Join-Path ${env:ProgramFiles(x86)} "Steam") }
    if ($env:ProgramFiles) { $candidatos += (Join-Path $env:ProgramFiles "Steam") }
    foreach ($c in $candidatos) {
        if ($c -and (Test-Path (Join-Path $c "steamclient64.dll"))) { return $c }
    }
    return $null
}

$steam = Buscar-Steam
if (-not $steam) {
    throw "No se encontró la instalación de Steam (se necesita steamclient64.dll, tier0_s64.dll y vstdlib_s64.dll)."
}

foreach ($dll in @("steamclient64.dll", "tier0_s64.dll", "vstdlib_s64.dll")) {
    $origen = Join-Path $steam $dll
    if (-not (Test-Path $origen)) {
        throw "Falta $dll en $steam"
    }
    Copy-Item -Path $origen -Destination $destino
}

# AppID 480 sin salto de línea final.
[System.IO.File]::WriteAllText((Join-Path $destino "steam_appid.txt"), "480", [System.Text.Encoding]::ASCII)

# LEEME en UTF-8 con BOM (se abre bien en cualquier Bloc de notas).
$leeme = Join-Path $raiz "LEEME.txt"
if (Test-Path $leeme) {
    $texto = [System.IO.File]::ReadAllText($leeme, [System.Text.Encoding]::UTF8)
    [System.IO.File]::WriteAllText((Join-Path $destino "LEEME.txt"), $texto, [System.Text.UTF8Encoding]::new($true))
}

# ZIP listo para publicar: dist\VozLink-<versión>-win64.zip con carpeta VozLink\ dentro.
$version = "0.0.0"
$lineaVersion = Select-String -Path (Join-Path $raiz "Cargo.toml") -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1
if ($lineaVersion) { $version = $lineaVersion.Matches[0].Groups[1].Value }

$zip = Join-Path $raiz "dist\VozLink-$version-win64.zip"
if (Test-Path $zip) {
    Remove-Item -Path $zip -Force
}
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
# Se escribe entrada a entrada para que el ZIP use siempre "/" como separador
# (Windows PowerShell 5.1 crearía rutas con "\" al usar CreateFromDirectory).
$flujoZip = [System.IO.File]::Open($zip, [System.IO.FileMode]::CreateNew)
$archivoZip = New-Object System.IO.Compression.ZipArchive($flujoZip, [System.IO.Compression.ZipArchiveMode]::Create)
try {
    foreach ($archivo in (Get-ChildItem -Path $destino -File | Sort-Object Name)) {
        $entrada = $archivoZip.CreateEntry("VozLink/" + $archivo.Name, [System.IO.Compression.CompressionLevel]::Optimal)
        $salida = $entrada.Open()
        $origen = [System.IO.File]::OpenRead($archivo.FullName)
        try { $origen.CopyTo($salida) } finally { $origen.Dispose(); $salida.Dispose() }
    }
} finally {
    $archivoZip.Dispose()
    $flujoZip.Dispose()
}

Write-Host ""
Write-Host "== Contenido de $destino =="
Get-ChildItem -Path $destino | Sort-Object Name | Format-Table Name, Length -AutoSize
Write-Host "ZIP: $zip ($((Get-Item $zip).Length) bytes)"
Write-Host "Listo."
