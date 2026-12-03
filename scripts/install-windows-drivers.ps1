<#
.SYNOPSIS
  Controlled — checks and guides installation of the Windows drivers.

.DESCRIPTION
  Controlled needs two Nefarius drivers on Windows:
    * ViGEmBus — creates the virtual Xbox 360 controller ("Controlled Virtual Gamepad").
    * HidHide  — hides the physical controller from games (exclusive mode), so the
                 game only sees the processed virtual pad.

  Run without arguments to check status. Use -Install to install missing drivers
  with winget (requires an elevated PowerShell), or follow the printed links.

.PARAMETER Install
  Install missing drivers via winget.

.PARAMETER DaemonPath
  Path to controlled-daemon.exe to whitelist in HidHide (default: target\release\controlled-daemon.exe).

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File .\scripts\install-windows-drivers.ps1
.EXAMPLE
  powershell -ExecutionPolicy Bypass -File .\scripts\install-windows-drivers.ps1 -Install
#>
[CmdletBinding()]
param(
  [switch]$Install,
  [string]$DaemonPath = (Join-Path $PSScriptRoot "..\target\release\controlled-daemon.exe")
)

$ErrorActionPreference = "Stop"

$ViGEmUrl   = "https://github.com/nefarius/ViGEmBus/releases/latest"
$HidHideUrl = "https://github.com/nefarius/HidHide/releases/latest"

function Test-Admin {
  $id = [Security.Principal.WindowsIdentity]::GetCurrent()
  return (New-Object Security.Principal.WindowsPrincipal($id)).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

function Test-Driver([string]$ServiceName) {
  $svc = Get-Service -Name $ServiceName -ErrorAction SilentlyContinue
  if ($null -eq $svc) { return $null }
  return $svc
}

function Show-Status([string]$Name, $Svc, [string]$Url) {
  if ($null -eq $Svc) {
    Write-Host ("  [MISSING] {0,-9} -> {1}" -f $Name, $Url) -ForegroundColor Yellow
  } elseif ($Svc.Status -eq "Running") {
    Write-Host ("  [OK]      {0,-9} (service running)" -f $Name) -ForegroundColor Green
  } else {
    Write-Host ("  [WARN]    {0,-9} installed but service is {1}; reboot may be required" -f $Name, $Svc.Status) -ForegroundColor Yellow
  }
}

function Install-WithWinget([string]$Id, [string]$Name, [string]$Url) {
  if (-not (Get-Command winget -ErrorAction SilentlyContinue)) {
    Write-Host "  winget not available. Download $Name manually: $Url" -ForegroundColor Yellow
    return
  }
  Write-Host "  Installing $Name via winget ($Id)..."
  winget install --id $Id --exact --accept-package-agreements --accept-source-agreements
  if ($LASTEXITCODE -ne 0) {
    Write-Host "  winget failed (exit $LASTEXITCODE). Download $Name manually: $Url" -ForegroundColor Yellow
  }
}

Write-Host "Controlled - Windows driver check" -ForegroundColor Cyan
Write-Host ""

$vigem   = Test-Driver "ViGEmBus"
$hidhide = Test-Driver "HidHide"
Show-Status "ViGEmBus" $vigem   $ViGEmUrl
Show-Status "HidHide"  $hidhide $HidHideUrl
Write-Host ""

if ($Install) {
  if (-not (Test-Admin)) {
    Write-Host "Please re-run from an elevated (Administrator) PowerShell to install drivers." -ForegroundColor Red
    exit 1
  }
  if ($null -eq $vigem)   { Install-WithWinget "ViGEm.ViGEmBus" "ViGEmBus" $ViGEmUrl }
  if ($null -eq $hidhide) { Install-WithWinget "Nefarius.HidHide" "HidHide" $HidHideUrl }
  $vigem   = Test-Driver "ViGEmBus"
  $hidhide = Test-Driver "HidHide"
  Write-Host ""
}

# HidHide: whitelist the daemon so it can still read the hidden physical pad.
if ($null -ne $hidhide) {
  $cli = @(
    "$env:ProgramFiles\Nefarius Software Solutions\HidHide\x64\HidHideCLI.exe",
    "$env:ProgramFiles\Nefarius Software Solutions e.U\HidHide\x64\HidHideCLI.exe"
  ) | Where-Object { Test-Path $_ } | Select-Object -First 1

  $resolved = Resolve-Path $DaemonPath -ErrorAction SilentlyContinue
  if ($cli -and $resolved) {
    Write-Host "Whitelisting $resolved in HidHide..."
    & $cli --app-reg "$resolved"
  } else {
    Write-Host "HidHide next steps:" -ForegroundColor Cyan
    Write-Host "  1. Open 'HidHide Configuration Client'."
    Write-Host "  2. Applications tab: add controlled-daemon.exe (build it with: cargo build --release)."
    Write-Host "  3. Devices tab: tick your physical controller and enable 'Enable device hiding'."
  }
  Write-Host ""
}

if ($null -eq $vigem -or $null -eq $hidhide) {
  Write-Host "Some drivers are missing. Re-run with -Install (as Administrator) or install manually from the links above, then reboot." -ForegroundColor Yellow
  exit 2
}
Write-Host "All drivers present. Start controlled-daemon.exe and open http://127.0.0.1:47321" -ForegroundColor Green
