# Packages Orbidesk portable release bundle for Windows x64 including WebView2Loader.dll.
$ErrorActionPreference = "Stop"

$Root = Split-Path -Parent $PSScriptRoot
$ReleaseDir = Join-Path $Root "target\release"
$DistDir = Join-Path $Root "dist"
$PortableDir = Join-Path $DistDir "Orbidesk-Portable"
$ZipPath = Join-Path $DistDir "Orbidesk-windows-x64-portable.zip"

$OrbideskExe = Join-Path $ReleaseDir "orbidesk.exe"
$RelayExe = Join-Path $ReleaseDir "orbidesk-relay.exe"
if (-not (Test-Path $OrbideskExe)) {
    throw "orbidesk.exe not found at $OrbideskExe. Run 'cargo build --release --workspace' first."
}

$WebView2Dll = Get-ChildItem -Path (Join-Path $ReleaseDir "build\webview2-com-sys") -Recurse -Filter "WebView2Loader.dll" |
    Where-Object { $_.FullName -match "\\out\\x64\\WebView2Loader\.dll$" } |
    Sort-Object LastWriteTime -Descending |
    Select-Object -First 1 -ExpandProperty FullName

if (-not $WebView2Dll) {
    throw "x64 WebView2Loader.dll not found under target\release\build\webview2-com-sys"
}

# Keep WebView2Loader.dll right beside target\release\orbidesk.exe too
Copy-Item -Force $WebView2Dll (Join-Path $ReleaseDir "WebView2Loader.dll")

# Build clean portable folder
if (Test-Path $PortableDir) {
    Remove-Item -Recurse -Force $PortableDir
}
New-Item -ItemType Directory -Force -Path $PortableDir | Out-Null

Copy-Item -Force $OrbideskExe (Join-Path $PortableDir "orbidesk.exe")
Copy-Item -Force $WebView2Dll (Join-Path $PortableDir "WebView2Loader.dll")
if (Test-Path $RelayExe) {
    Copy-Item -Force $RelayExe (Join-Path $PortableDir "orbidesk-relay.exe")
}

if (Test-Path $ZipPath) {
    Remove-Item -Force $ZipPath
}
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [System.IO.Compression.ZipFile]::Open($ZipPath, [System.IO.Compression.ZipArchiveMode]::Create)
try {
    foreach ($file in Get-ChildItem -File $PortableDir) {
        [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
            $zip,
            $file.FullName,
            $file.Name,
            [System.IO.Compression.CompressionLevel]::Optimal
        ) | Out-Null
    }
} finally {
    $zip.Dispose()
}

Write-Host "Packaged portable bundle:"
Get-ChildItem $PortableDir | Select-Object Name, @{N="SizeKB";E={[math]::Round($_.Length/1KB,1)}}
Write-Host "ZIP archive:"
Get-Item $ZipPath | Select-Object FullName, @{N="SizeMB";E={[math]::Round($_.Length/1MB,2)}}
