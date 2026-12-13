# Console - Windows install script
#
# Downloads the latest multi-call console binary (management CLI + agent
# server in one executable) from the rolling GitHub release and installs it
# into %LOCALAPPDATA%\Console\bin, mirroring install.sh for Unix.
#
# Usage (PowerShell):
#   irm https://raw.githubusercontent.com/Adelodunpeter25/console/main/install.ps1 | iex
#
# Override the install directory with $env:CONSOLE_INSTALL_DIR.

$ErrorActionPreference = 'Stop'

$Repo = 'Adelodunpeter25/console'
$BaseUrl = "https://github.com/$Repo/releases/download/console-server"

$arch = if ([Environment]::Is64BitOperatingSystem) { 'x64' } else { 'x86' }
$suffix = "windows-$arch"
$prefix = if ($env:CONSOLE_INSTALL_DIR) { $env:CONSOLE_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA 'Console\bin' }

Write-Host "Installing Console ($suffix) to $prefix..."
New-Item -ItemType Directory -Force -Path $prefix | Out-Null

function Get-Asset($asset, $dest) {
    Invoke-WebRequest -Uri "$BaseUrl/$asset" -OutFile $dest
}

Get-Asset "console-$suffix.exe" (Join-Path $prefix 'console.exe')

# fff native sidecar (libfff_c.dll): dlopened at runtime for file search.
Get-Asset "libfff_c-$suffix.dll" (Join-Path $prefix 'libfff_c.dll')

# cua native sidecar (cua_driver_sdk.dll): backs computer-use. Best-effort -
# the server runs without it, /computer-use just stays unavailable.
try {
    Get-Asset "cua_driver_sdk-$suffix.dll" (Join-Path $prefix 'cua_driver_sdk.dll')
} catch {
    Write-Warning "computer-use driver not installed; /computer-use will be disabled."
}
# No libvoxl build exists for Windows; the Computer streaming tab stays
# unavailable there (computer-use above still works).

# Put the install dir on the user PATH so `console` resolves in new shells.
$userPath = [Environment]::GetEnvironmentVariable('PATH', 'User')
if (($userPath -split ';') -notcontains $prefix) {
    [Environment]::SetEnvironmentVariable('PATH', "$userPath;$prefix", 'User')
    Write-Host "Added $prefix to your PATH (open a new terminal to use it)."
}

Write-Host ''
Write-Host 'Installed. Try it:'
Write-Host '   console start --port 3000   # start the agent daemon'
Write-Host '   console status              # check if it is running'
Write-Host '   console stop                # stop it'
