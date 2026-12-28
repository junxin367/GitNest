param(
    [switch]$SkipCargoBuild
)

$ErrorActionPreference = "Stop"

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$repoRoot = (Resolve-Path (Join-Path $scriptDir "..\..\..")).Path
$cargoToml = Join-Path $repoRoot "Cargo.toml"
$cargoContent = Get-Content -Path $cargoToml -Raw -Encoding UTF8

$versionMatch = [regex]::Match($cargoContent, '(?ms)^\[workspace\.package\].*?^version\s*=\s*"([^"]+)"')
if (-not $versionMatch.Success) {
    throw "Failed to parse [workspace.package] version from $cargoToml"
}
$version = $versionMatch.Groups[1].Value

if (-not $SkipCargoBuild) {
    Write-Host "[1/4] Building Rust release binary..."
    Push-Location $repoRoot
    try {
        cargo build --release -p gitnest-desktop --locked
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build --release -p gitnest-desktop --locked failed with exit code $LASTEXITCODE"
        }
    } finally {
        Pop-Location
    }
}

$exePath = Join-Path $repoRoot "target\release\gitnest.exe"
if (-not (Test-Path $exePath)) {
    throw "Release binary not found: $exePath"
}

$embeddedIco = Join-Path $repoRoot "crates\gitnest-desktop\assets\app-icon.ico"
$stagingDir = Join-Path $repoRoot "target\installer"
New-Item -ItemType Directory -Force -Path $stagingDir | Out-Null
$icoPath = Join-Path $stagingDir "gitnest.ico"

if (Test-Path $embeddedIco) {
    Write-Host "[2/4] Reusing embedded multi-size ICO icon from $embeddedIco ..."
    Copy-Item -Path $embeddedIco -Destination $icoPath -Force
} else {
    $pngPath = Join-Path $repoRoot "apps\desktop\build\icon.png"
    if (-not (Test-Path $pngPath)) {
        throw "Source icon not found: $pngPath"
    }
    Write-Host "[2/4] Generating multi-size ICO icon at $icoPath ..."
    python -c "from PIL import Image; img = Image.open(r'$pngPath').convert('RGBA'); img.save(r'$icoPath', format='ICO', sizes=[(16,16),(24,24),(32,32),(48,48),(64,64),(128,128),(256,256)])"
    if ($LASTEXITCODE -ne 0) {
        throw "Failed to generate ICO icon from $pngPath"
    }
}

$makensis = (Get-Command makensis -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source -First 1)
if (-not $makensis) {
    $defaultNsis = "C:\Program Files (x86)\NSIS\makensis.exe"
    if (Test-Path $defaultNsis) {
        $makensis = $defaultNsis
    } else {
        throw "makensis.exe not found. Please install NSIS 3.x."
    }
}

$releaseDir = Join-Path $repoRoot "release"
New-Item -ItemType Directory -Force -Path $releaseDir | Out-Null
$outFile = Join-Path $releaseDir "GitNest-Setup-$version-x64.exe"
$nsiScript = Join-Path $scriptDir "installer.nsi"

Write-Host "[3/4] Compiling NSIS installer: $outFile ..."
& $makensis `
    "/INPUTCHARSET" "UTF8" `
    "/V3" `
    "/WX" `
    "/DAPP_VERSION=$version" `
    "/DAPP_EXE=$exePath" `
    "/DAPP_ICON=$icoPath" `
    "/DOUT_FILE=$outFile" `
    $nsiScript
if ($LASTEXITCODE -ne 0) {
    throw "makensis failed with exit code $LASTEXITCODE"
}

Write-Host "[4/4] Verifying installer artifact..."
$item = Get-Item $outFile
$hash = (Get-FileHash -Algorithm SHA256 -Path $outFile).Hash.ToLowerInvariant()
[PSCustomObject]@{
    FullName = $item.FullName
    Length   = $item.Length
    SizeMiB  = [math]::Round($item.Length / 1MB, 2)
    SHA256   = $hash
    Modified = $item.LastWriteTime.ToString("yyyy-MM-dd HH:mm:ss")
} | Format-List
