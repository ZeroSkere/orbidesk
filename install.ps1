# Orbidesk one-line installer for Windows x64
# Usage: irm https://raw.githubusercontent.com/ZeroSkere/orbidesk/main/install.ps1 | iex

if ($env:ORBIDESK_INSTALLING -eq "1") { return }
$env:ORBIDESK_INSTALLING = "1"

try {
    $ErrorActionPreference = "Stop"
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

    $Repo = "ZeroSkere/orbidesk"
    $InstallDir = Join-Path $env:LOCALAPPDATA "Orbidesk\bin"
    $ZipUrl = "https://github.com/$Repo/releases/latest/download/Orbidesk-windows-x64-portable.zip"
    $SumsUrl = "https://github.com/$Repo/releases/latest/download/SHA256SUMS.txt"
    $TempZip = Join-Path $env:TEMP "Orbidesk-windows-x64-portable.zip"

    Write-Host "`n  ORBIDESK - Installing E2EE Remote Desktop (Windows x64)..." -ForegroundColor Cyan

    # Stop running instances cleanly if upgrading
    Get-Process -Name "orbidesk" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 250

    New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null

    Write-Host "  [1/4] Downloading latest release..." -ForegroundColor Gray
    Invoke-WebRequest -Uri $ZipUrl -OutFile $TempZip -UseBasicParsing

    Write-Host "  [2/4] Verifying SHA-256 checksum..." -ForegroundColor Gray
    try {
        $Sums = (Invoke-WebRequest -Uri $SumsUrl -UseBasicParsing).Content
        $Match = ($Sums -split "`n") | Where-Object { $_ -match "Orbidesk-windows-x64-portable\.zip" } | Select-Object -First 1
        if ($Match) {
            $Expected = ($Match.Trim() -split "\s+")[0].ToLower()
            $Actual = (Get-FileHash -Path $TempZip -Algorithm SHA256).Hash.ToLower()
            if ($Actual -ne $Expected) {
                Remove-Item $TempZip -Force -ErrorAction SilentlyContinue
                throw "SHA-256 mismatch! Expected $Expected, got $Actual"
            }
            Write-Host "        Verified: $($Actual.Substring(0, 16))..." -ForegroundColor Green
        }
    } catch {
        if ($_.Exception.Message -like "SHA-256 mismatch*") { throw }
        Write-Host "        (SHA256SUMS.txt unavailable; continuing)" -ForegroundColor DarkGray
    }

    Write-Host "  [3/4] Extracting binaries to $InstallDir..." -ForegroundColor Gray
    Expand-Archive -Path $TempZip -DestinationPath $InstallDir -Force
    Remove-Item $TempZip -Force -ErrorAction SilentlyContinue

    # Add to User PATH if missing
    $UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
    if (-not $UserPath) { $UserPath = "" }
    $Parts = $UserPath -split ";" | Where-Object { $_ -ne "" }
    if ($Parts -notcontains $InstallDir) {
        $NewPath = (@($Parts) + $InstallDir) -join ";"
        [Environment]::SetEnvironmentVariable("Path", $NewPath, "User")
        $env:PATH = "$InstallDir;$env:PATH"
    }

    Write-Host "  [4/4] Creating Desktop shortcut..." -ForegroundColor Gray
    $Desktop = [Environment]::GetFolderPath("Desktop")
    $ShortcutPath = Join-Path $Desktop "Orbidesk.lnk"
    $Wsh = New-Object -ComObject WScript.Shell
    $Shortcut = $Wsh.CreateShortcut($ShortcutPath)
    $Shortcut.TargetPath = Join-Path $InstallDir "orbidesk.exe"
    $Shortcut.WorkingDirectory = $InstallDir
    $Shortcut.Description = "Orbidesk - E2EE Remote Desktop"
    $Shortcut.Save()

    Write-Host "`n  Orbidesk installed successfully!" -ForegroundColor Green
    Write-Host "  - Desktop shortcut: $ShortcutPath" -ForegroundColor Gray
    Write-Host "  - CLI / Relay / MCP: orbidesk, orbidesk-relay, orbidesk mcp" -ForegroundColor Gray
    Write-Host "  - Launch now: & '$(Join-Path $InstallDir "orbidesk.exe")'`n" -ForegroundColor Cyan
} finally {
    Remove-Item Env:ORBIDESK_INSTALLING -ErrorAction SilentlyContinue
}
