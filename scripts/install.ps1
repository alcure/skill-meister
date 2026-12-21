param(
  [ValidateSet("full", "terminal", "")]
  [string]$Profile = "",
  [switch]$SkipBuild,
  [switch]$EnableMcp,
  [ValidateSet("en", "pt-BR", "")]
  [string]$Lang = ""
)

$ErrorActionPreference = "Stop"
$RepoDir = Split-Path -Parent $PSScriptRoot

if (-not $Lang) {
  $culture = (Get-Culture).Name
  if ($culture -like "pt*") { $Lang = "pt-BR" } else { $Lang = "en" }
}
$isPt = ($Lang -eq "pt-BR")

if (-not $Profile) {
  if ($isPt) {
    Write-Host "Skill Meister by Alcure - Escolha o modo de instalacao:"
    Write-Host "  1) Completa (CLI + TUI + Daemon + Icone + Tray + Atalhos + Web UI)"
    Write-Host "  2) Somente terminal (CLI + TUI + Daemon)"
    $choice = Read-Host "Opcao [1]"
  } else {
    Write-Host "Skill Meister by Alcure - Choose installation profile:"
    Write-Host "  1) Full (CLI + TUI + Daemon + Icon + System Tray + Shortcuts + Web UI)"
    Write-Host "  2) Terminal only (CLI + TUI + Daemon)"
    $choice = Read-Host "Option [1]"
  }
  if ($choice -eq "2" -or $choice -eq "terminal") { $Profile = "terminal" } else { $Profile = "full" }
}

if (-not $SkipBuild) {
  Push-Location $RepoDir
  try { cargo build --release --bin skill-meister } finally { Pop-Location }
}

$InstallDir = Join-Path $env:LOCALAPPDATA "SkillMeister"
New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
$BinDst = Join-Path $InstallDir "skill-meister.exe"
Copy-Item -Force (Join-Path $RepoDir "target\release\skill-meister.exe") $BinDst
Set-Content -Path (Join-Path $InstallDir "sm.cmd") -Value "@echo off`r`n`"$BinDst`" %*" -Encoding Ascii

& $BinDst service install | Out-Null

if ($EnableMcp) {
  foreach ($h in @("claude", "codex", "grok", "omp", "mcode", "cursor", "antigravity", "opencode", "hermes")) {
    & $BinDst mcp install --harness $h | Out-Null
  }
}

if ($Profile -eq "full") {
  $IcoDst = Join-Path $InstallDir "skill-meister.ico"
  $TrayDst = Join-Path $InstallDir "skill-meister-tray.ps1"
  Copy-Item -Force (Join-Path $RepoDir "assets\icons\skill-meister.ico") $IcoDst
  Copy-Item -Force (Join-Path $RepoDir "desktop\windows\skill-meister-tray.ps1") $TrayDst

  $Wsh = New-Object -ComObject WScript.Shell
  $StartMenu = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\Skill Meister"
  New-Item -ItemType Directory -Force -Path $StartMenu | Out-Null

  $scWeb = $Wsh.CreateShortcut((Join-Path $StartMenu "Skill Meister Web.lnk"))
  $scWeb.TargetPath = $BinDst
  $scWeb.Arguments = "open --path /"
  $scWeb.IconLocation = $IcoDst
  $scWeb.Save()

  $scTui = $Wsh.CreateShortcut((Join-Path $StartMenu "Skill Meister TUI.lnk"))
  $scTui.TargetPath = $BinDst
  $scTui.Arguments = "tui"
  $scTui.IconLocation = $IcoDst
  $scTui.Save()

  $Startup = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\Startup"
  $scTray = $Wsh.CreateShortcut((Join-Path $Startup "Skill Meister Tray.lnk"))
  $scTray.TargetPath = "powershell.exe"
  $scTray.Arguments = "-NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File `"$TrayDst`""
  $scTray.IconLocation = $IcoDst
  $scTray.Save()

  Start-Process powershell.exe -ArgumentList "-NoProfile","-WindowStyle","Hidden","-ExecutionPolicy","Bypass","-File","`"$TrayDst`""
}

if ($isPt) {
  Write-Host "Concluido! Perfil instalado: $Profile"
} else {
  Write-Host "Done! Installed profile: $Profile"
}
