<#
.SYNOPSIS
  Arma el paquete de una release en dist\: instalador, zip portable, fuentes de espeak-ng y SHA-256.
.DESCRIPTION
  La versión sale de Cargo.toml. Corre los tests y Clippy, compila y verifica que el exe no
  pida el runtime de Visual C++. No publica nada: eso lo hace .github/workflows/release.yml, como borrador.

  Firma: si existen SIGN_PFX (ruta a un certificado) y SIGN_PFX_PASSWORD, firma el exe y el instalador;
  si no, el paquete sale sin firmar y lo avisa.
.PARAMETER OrtDir
  Carpeta de ONNX Runtime (MIT): las DLL sueltas o en lib\, más LICENSE y ThirdPartyNotices.txt. Con ella
  el paquete lleva motor-voz (voces neuronales); sin ella sale sin motor y lo avisa.
.PARAMETER Tag
  El tag que dispara la release (v0.1.0): tiene que coincidir con la versión de Cargo.toml.
#>
[CmdletBinding()]
param(
    [string]$OrtDir = $env:ORT_DIR,
    [string]$Tag,
    [switch]$SinTests,
    [switch]$ExigirMotorVoz
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

function Invoke-Checked([string]$what, [scriptblock]$command) {
    & $command
    if ($LASTEXITCODE -ne 0) { throw "Falló: $what (código $LASTEXITCODE)" }
}

$inWorkspace = (Get-Content Cargo.toml -Raw) -split '\[workspace\.package\]', 2
if ($inWorkspace.Count -lt 2 -or $inWorkspace[1] -notmatch '(?m)^version\s*=\s*"([^"]+)"') { throw 'No encontré la versión en Cargo.toml' }
$version = $Matches[1]
if ($Tag -and $Tag -ne "v$version") { throw "El tag $Tag no coincide con la versión $version de Cargo.toml" }
if (-not (Select-String -Path CHANGELOG.md -SimpleMatch "## [$version]" -Quiet)) { throw "Falta la versión $version en CHANGELOG.md" }

# Con tag (release pública), el fuente del mod .asi (GPL-3.0) ya tiene que estar publicado
if ($Tag -and (Select-String -Path backend\assets\mods\rdr2\LEEME.md -SimpleMatch 'PENDIENTE' -Quiet)) {
    throw 'El LEEME del mod de RDR2 tiene algo PENDIENTE: publicá su fuente y anotá el commit'
}

# El nombre lo decide Cargo: respeta CARGO_TARGET_DIR
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }

# La ventana va dentro del exe: se arma antes que nada, porque las pruebas también la incluyen
Invoke-Checked 'npm ci' { npm ci --no-audit --no-fund }
Invoke-Checked 'vite build' { npm run build }

if (-not $SinTests) {
    # Los tests nunca usan los datos reales de la app
    $before = $env:HUB_DATA_DIR
    $env:HUB_DATA_DIR = Join-Path ([IO.Path]::GetTempPath()) "streamerhub-release-$PID"
    try {
        Invoke-Checked 'cargo test' { cargo test --workspace --locked }
        Invoke-Checked 'cargo clippy' { cargo clippy --workspace --all-targets --locked -- -D warnings }
    } finally {
        $env:HUB_DATA_DIR = $before
    }
}
# El exe no tiene que llevar las rutas de esta PC (usuario de Windows, carpetas): se remapean al compilar.
# CARGO_ENCODED_RUSTFLAGS reemplaza los rustflags de .cargo/config.toml, así que repite el CRT estático.
# Si dos prefijos coinciden, rustc usa el último: van de lo general a lo particular.
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$flags = @('-Ctarget-feature=+crt-static',
    "--remap-path-prefix=$env:USERPROFILE=~",
    "--remap-path-prefix=$cargoHome=cargo",
    "--remap-path-prefix=$root=streamer-hub",
    "--remap-path-prefix=$target=target")
$before = $env:CARGO_ENCODED_RUSTFLAGS
$beforeCl = $env:CL
$env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1f
# El C de aws-lc guarda __FILE__: cl.exe le recorta la carpeta del usuario. Cargo no mira CL, así que se recompila.
$env:CL = "$beforeCl `"/d1trimfile:$env:USERPROFILE\\`""
try {
    Invoke-Checked 'cargo clean de aws-lc' { cargo clean --release -p aws-lc-sys }
    Invoke-Checked 'cargo build' { cargo build --release --locked -p app --features tauri/custom-protocol }
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $before
    $env:CL = $beforeCl
}
$exe = Join-Path $target 'release\streamer_hub.exe'

Invoke-Checked 'runtime de C++ estático' { python -B tools\verificar_crt.py $exe }
$bytes = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($exe))
# Solo la carpeta del usuario: espeak-ng guarda además la de compilación como ubicación por defecto de sus datos
foreach ($path in @($env:USERPROFILE)) {
    foreach ($variant in $path, $path.Replace('\', '/')) {
        if ($bytes.IndexOf($variant, [StringComparison]::OrdinalIgnoreCase) -ge 0) { throw "El exe lleva la ruta $variant" }
    }
}

$dist = Join-Path $root 'dist'
$name = "StreamerHub-$version"
$stage = Join-Path $dist $name
if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory -Force $stage | Out-Null

# --- Firma (opcional) ---
$signtool = $null
if ($env:SIGN_PFX -and $env:SIGN_PFX_PASSWORD) {
    $signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\signtool.exe" -ErrorAction SilentlyContinue |
        Sort-Object FullName | Select-Object -Last 1
    if (-not $signtool) { throw 'Hay certificado pero no encontré signtool.exe (Windows SDK)' }
} else {
    Write-Warning 'Sin SIGN_PFX y SIGN_PFX_PASSWORD: el paquete sale SIN FIRMAR.'
}
function Set-Signature([string]$file) {
    if (-not $signtool) { return }
    Invoke-Checked "firmar $file" {
        & $signtool.FullName sign /f $env:SIGN_PFX /p $env:SIGN_PFX_PASSWORD /fd sha256 /tr http://timestamp.digicert.com /td sha256 $file
    }
}

# --- Archivos del paquete ---
Copy-Item $exe $stage
Set-Signature (Join-Path $stage 'streamer_hub.exe')
Copy-Item LICENSE (Join-Path $stage 'LICENSE.txt')

$meta = cargo metadata --format-version 1 --locked --filter-platform x86_64-pc-windows-msvc | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw 'Falló: cargo metadata' }
$espeak = Split-Path -Parent ($meta.packages | Where-Object name -EQ 'espeak-rs-sys').manifest_path
# El crate no trae el COPYING de la raíz de espeak-ng; el de ucd-tools es el texto de la GPL-3.0
Copy-Item (Join-Path $espeak 'espeak-ng\src\ucd-tools\COPYING') (Join-Path $stage 'LICENSE-GPL-3.0.txt')
Invoke-Checked 'avisos de terceros' { python -B tools\avisos_terceros.py (Join-Path $stage 'AVISOS-DE-TERCEROS.txt') }

# --- Motor de las voces neuronales ---
$hasEngine = $false
if ($OrtDir) {
    $dlls = @('onnxruntime.dll', 'onnxruntime_providers_shared.dll') | ForEach-Object {
        $dll = $_
        @((Join-Path $OrtDir "lib\$dll"), (Join-Path $OrtDir $dll)) | Where-Object { Test-Path $_ } | Select-Object -First 1
    }
    $notices = @('LICENSE', 'ThirdPartyNotices.txt') | ForEach-Object { Join-Path $OrtDir $_ }
    if (@($dlls).Count -ne 2) { throw "En $OrtDir no están las dos DLL de ONNX Runtime" }
    if (@($notices | Where-Object { Test-Path $_ }).Count -ne 2) { throw "En $OrtDir faltan LICENSE o ThirdPartyNotices.txt de ONNX Runtime" }
    # Lo genera la compilación de espeak-ng; la ruta exacta cambia según la versión de Cargo
    $data = Get-ChildItem (Join-Path $target 'release\build') -Recurse -Directory -Filter espeak-ng-data |
        Where-Object { $_.Parent.Name -eq 'share' } | Sort-Object LastWriteTime | Select-Object -Last 1
    if (-not $data) { throw 'No encontré espeak-ng-data en la carpeta de compilación' }
    $engine = New-Item -ItemType Directory -Force (Join-Path $stage 'motor-voz')
    Copy-Item $dlls $engine.FullName
    Copy-Item $data.FullName $engine.FullName -Recurse
    Copy-Item $notices[0] (Join-Path $engine.FullName 'LICENSE-onnxruntime.txt')
    Copy-Item $notices[1] (Join-Path $engine.FullName 'ThirdPartyNotices-onnxruntime.txt')
    # ONNX Runtime sí pide el runtime de Visual C++: sus DLL van junto al exe, como permite Microsoft
    $vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
    $vs = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    $crt = Get-ChildItem "$vs\VC\Redist\MSVC\*\x64\Microsoft.VC*.CRT" -Directory -ErrorAction SilentlyContinue |
        Sort-Object FullName | Select-Object -Last 1
    if (-not $crt) { throw 'No encontré las DLL redistribuibles de Visual C++ (Visual Studio Build Tools)' }
    'msvcp140.dll', 'msvcp140_1.dll', 'vcruntime140.dll', 'vcruntime140_1.dll' |
        ForEach-Object { Copy-Item (Join-Path $crt.FullName $_) $stage }
    $hasEngine = $true
} elseif ($ExigirMotorVoz) {
    throw 'Falta -OrtDir: la release tiene que llevar motor-voz'
} else {
    Write-Warning 'Sin -OrtDir: el paquete sale SIN motor de voces neuronales.'
}

# --- Entregables ---
$zip = Join-Path $dist "$name-portable.zip"
$sources = Join-Path $dist "$name-fuentes-espeak-ng.zip"
$setup = Join-Path $dist "$name-instalador.exe"
$zip, $sources, $setup | Where-Object { Test-Path $_ } | Remove-Item -Force
Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip
Compress-Archive -Path (Join-Path $espeak '*') -DestinationPath $sources
$outputs = @($zip, $sources)

$iscc = @($env:ISCC, "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe") |
    Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
if (-not $iscc) { throw 'No encontré ISCC.exe (Inno Setup 6): no se puede armar el instalador' }
Invoke-Checked 'Inno Setup' { & $iscc /Qp "/DVersion=$version" "/DCarpeta=$stage" "/DSalida=$dist" tools\instalador.iss }
Set-Signature $setup
$outputs = @($setup) + $outputs

$sums = $outputs | ForEach-Object { '{0}  {1}' -f (Get-FileHash $_ -Algorithm SHA256).Hash.ToLower(), (Split-Path -Leaf $_) }
[IO.File]::WriteAllLines((Join-Path $dist 'SHA256SUMS.txt'), [string[]]$sums)

Write-Host "`nPaquete de Streamer Hub $version ($(if ($signtool) { 'firmado' } else { 'SIN FIRMAR' }), $(if ($hasEngine) { 'con' } else { 'sin' }) motor-voz):"
$outputs | ForEach-Object { '  {0,12:N0} bytes  {1}' -f (Get-Item $_).Length, $_ } | Write-Host
$sums | ForEach-Object { "  $_" } | Write-Host
