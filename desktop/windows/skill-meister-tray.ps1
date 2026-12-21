Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing

$ErrorActionPreference = "SilentlyContinue"
$binPath = Join-Path $env:LOCALAPPDATA "SkillMeister\skill-meister.exe"
if (-not (Test-Path $binPath)) { $binPath = "skill-meister.exe" }
$iconPath = Join-Path $PSScriptRoot "skill-meister.ico"

$notify = New-Object System.Windows.Forms.NotifyIcon
if (Test-Path $iconPath) {
  $notify.Icon = New-Object System.Drawing.Icon($iconPath)
} else {
  $notify.Icon = [System.Drawing.SystemIcons]::Application
}
$notify.Text = "Skill Meister"
$notify.Visible = $true

$menu = New-Object System.Windows.Forms.ContextMenuStrip
$header = $menu.Items.Add("Skill Meister")
$header.Enabled = $false
$summary = $menu.Items.Add("Loading...")
$summary.Enabled = $false
[void]$menu.Items.Add("-")

function Update-Status {
  try {
    $raw = & $binPath status --json 2>$null
    if ($raw) {
      $d = $raw | ConvertFrom-Json
      $s = $d.stats
      $mode = if ($d.remote_ok) { "VPS ($($s.total_machines))" } else { "Local" }
      $header.Text = "Skill Meister - $mode"
      $tok = if ($s.active_catalog_tokens -ge 1000) { "{0:N1}k" -f ($s.active_catalog_tokens / 1000.0) } else { "$($s.active_catalog_tokens)" }
      $saved = if ($s.saved_catalog_tokens -ge 1000) { "{0:N1}k" -f ($s.saved_catalog_tokens / 1000.0) } else { "$($s.saved_catalog_tokens)" }
      $summary.Text = "$($s.native_skills)/$($s.total_skills) active | ~$tok tok (~$saved saved)"
      $notify.Text = "Skill Meister: $($s.native_skills) active, ~$tok tok"
    }
  } catch {}
}

$openWeb = $menu.Items.Add("Open Web Frontend")
$openWeb.Add_Click({ Start-Process -FilePath $binPath -ArgumentList "open","--path","/" -WindowStyle Hidden })

$openAdvisor = $menu.Items.Add("Cleanup Advisor")
$openAdvisor.Add_Click({ Start-Process -FilePath $binPath -ArgumentList "open","--path","/advisor" -WindowStyle Hidden })

$openGroups = $menu.Items.Add("Skill Groups")
$openGroups.Add_Click({ Start-Process -FilePath $binPath -ArgumentList "open","--path","/groups" -WindowStyle Hidden })

$openTui = $menu.Items.Add("Open Terminal (TUI)")
$openTui.Add_Click({ Start-Process -FilePath $binPath -ArgumentList "tui" })

[void]$menu.Items.Add("-")

$syncItem = $menu.Items.Add("Sync & Apply")
$syncItem.Add_Click({
  & $binPath sync --apply | Out-Null
  Update-Status
})

$refreshItem = $menu.Items.Add("Refresh")
$refreshItem.Add_Click({ Update-Status })

$quitItem = $menu.Items.Add("Quit")
$quitItem.Add_Click({
  $notify.Visible = $false
  $notify.Dispose()
  [System.Windows.Forms.Application]::Exit()
})

$notify.ContextMenuStrip = $menu
$notify.Add_DoubleClick({ Start-Process -FilePath $binPath -ArgumentList "open","--path","/" -WindowStyle Hidden })

$timer = New-Object System.Windows.Forms.Timer
$timer.Interval = 120000
$timer.Add_Tick({ Update-Status })
$timer.Start()

Update-Status
[System.Windows.Forms.Application]::Run()
