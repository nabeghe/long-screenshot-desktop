param(
    [Parameter(Mandatory = $true)]
    [string]$BinaryPath,
    [Parameter(Mandatory = $true)]
    [string]$Version,
    [string]$OutDir = "dist",
    [switch]$SkipUpx
)

$ErrorActionPreference = "Stop"

if (-not (Test-Path $BinaryPath)) {
    throw "Binary not found: $BinaryPath"
}

$ResolvedBin = (Resolve-Path $BinaryPath).Path
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

# 1. Standalone .exe (UPX compressed on release)
$StandaloneExe = Join-Path $OutDir "LongScreenshot-$Version-windows-x86_64.exe"
Copy-Item $ResolvedBin $StandaloneExe -Force
if (-not $SkipUpx) {
    upx --best --lzma $StandaloneExe
    if ($LASTEXITCODE -ne 0) { throw "UPX compression failed" }
}

# 2. Portable .zip (LongScreenshot.exe + empty 'portable' marker)
$PortableStage = Join-Path $OutDir "portable-stage"
if (Test-Path $PortableStage) { Remove-Item -Recurse -Force $PortableStage }
New-Item -ItemType Directory -Force -Path $PortableStage | Out-Null
Copy-Item $StandaloneExe (Join-Path $PortableStage "LongScreenshot.exe") -Force
New-Item -ItemType File -Force -Path (Join-Path $PortableStage "portable") | Out-Null

$PortableZip = Join-Path $OutDir "LongScreenshot-$Version-windows-x86_64-portable.zip"
if (Test-Path $PortableZip) { Remove-Item -Force $PortableZip }
Compress-Archive -Path (Join-Path $PortableStage "*") -DestinationPath $PortableZip -CompressionLevel Optimal
Remove-Item -Recurse -Force $PortableStage

# 3. Windows .msi installer via WiX Toolset (uses uncompressed binary for CAB compression & clean AV behavior)
$MsiVersion = ($Version -replace '^[vV]', '') -replace '[-+].*$', ''
if ($MsiVersion -notmatch '^\d+\.\d+\.\d+$') {
    $MsiVersion = "1.0.0"
}

if (-not (Get-Command wix -ErrorAction SilentlyContinue)) {
    dotnet tool install --global wix --version 5.0.2
    if ($LASTEXITCODE -ne 0) { throw "Failed to install WiX Toolset" }
    $env:PATH = "$env:USERPROFILE\.dotnet\tools;$env:PATH"
}

wix extension add -g WixToolset.UI.wixext/5.0.2
if ($LASTEXITCODE -ne 0) { throw "Failed to add WixToolset.UI.wixext" }

$MsiMarker = Join-Path $OutDir "msi-installed"
Set-Content -Path $MsiMarker -Value "msi" -NoNewline
$MsiOut = Join-Path $OutDir "LongScreenshot-$Version-windows-x86_64.msi"

wix build packaging\windows\LongScreenshot.wxs `
    -ext WixToolset.UI.wixext `
    -arch x64 `
    -d "ProductVersion=$MsiVersion" `
    -d "ExePath=$ResolvedBin" `
    -d "MsiMarkerPath=$((Resolve-Path $MsiMarker).Path)" `
    -o $MsiOut
if ($LASTEXITCODE -ne 0) { throw "WiX MSI build failed" }

Remove-Item -Force $MsiMarker

Write-Host "Packaged Windows artifacts:"
Get-Item $StandaloneExe, $PortableZip, $MsiOut | Select-Object Name, Length
