//! Cross-platform background service installer (systemd --user, launchd, Windows schtasks).

use std::fs;
use std::path::Path;
use std::process::Command;

use serde::Serialize;

use crate::SyncError;

/// Service management action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceAction {
    /// Install and enable the background daemon service.
    Install,
    /// Query service running status.
    Status,
    /// Stop and remove the background daemon service.
    Uninstall,
}

/// Service inspection report.
#[derive(Debug, Clone, Serialize)]
pub struct ServiceStatus {
    /// Platform service manager (`systemd-user`, `launchd`, `schtasks`).
    pub manager: String,
    /// Unit/plist/task path or name.
    pub unit_path: String,
    /// Whether the service appears installed.
    pub installed: bool,
    /// Whether the service is currently active/running.
    pub active: bool,
    /// Raw status output snippet.
    pub detail: String,
}

/// Installs and starts the Skill Meister daemon service for the current OS user.
///
/// # Errors
/// Returns [`SyncError::Service`] if writing unit files or invoking the service manager fails.
pub fn install_service(home: &Path, bin_path: &Path) -> Result<ServiceStatus, SyncError> {
    let bin = bin_path.display().to_string();
    if cfg!(target_os = "macos") {
        let agents = home.join("Library/LaunchAgents");
        fs::create_dir_all(&agents).map_err(|e| SyncError::Service(e.to_string()))?;
        let plist = agents.join("com.alcure.skill-meister.plist");
        let log_dir = home.join(".local/share/skill-meister/logs");
        fs::create_dir_all(&log_dir).map_err(|e| SyncError::Service(e.to_string()))?;
        let content = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>com.alcure.skill-meister</string>
  <key>ProgramArguments</key>
  <array>
    <string>{bin}</string>
    <string>daemon</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <true/>
  <key>StandardOutPath</key>
  <string>{}/daemon.log</string>
  <key>StandardErrorPath</key>
  <string>{}/daemon.err.log</string>
</dict>
</plist>
"#,
            log_dir.display(),
            log_dir.display()
        );
        fs::write(&plist, content).map_err(|e| SyncError::Service(e.to_string()))?;
        let _ = Command::new("launchctl")
            .args(["unload", &plist.display().to_string()])
            .output();
        let out = Command::new("launchctl")
            .args(["load", "-w", &plist.display().to_string()])
            .output()
            .map_err(|e| SyncError::Service(e.to_string()))?;
        if !out.status.success() {
            return Err(SyncError::Service(
                String::from_utf8_lossy(&out.stderr).trim().to_owned(),
            ));
        }
        service_status(home)
    } else if cfg!(target_os = "windows") {
        let cmd_str = format!("\"{bin}\" daemon");
        let out = Command::new("schtasks")
            .args([
                "/Create",
                "/F",
                "/SC",
                "ONLOGON",
                "/TN",
                "SkillMeisterDaemon",
                "/TR",
                &cmd_str,
            ])
            .output()
            .map_err(|e| SyncError::Service(e.to_string()))?;
        if !out.status.success() {
            return Err(SyncError::Service(
                String::from_utf8_lossy(&out.stderr).trim().to_owned(),
            ));
        }
        let _ = Command::new("schtasks")
            .args(["/Run", "/TN", "SkillMeisterDaemon"])
            .output();
        service_status(home)
    } else {
        let unit_dir = home.join(".config/systemd/user");
        fs::create_dir_all(&unit_dir).map_err(|e| SyncError::Service(e.to_string()))?;
        let unit_path = unit_dir.join("skill-meister.service");
        let content = format!(
            "[Unit]\nDescription=Skill Meister by Alcure daemon\nAfter=network-online.target\n\n[Service]\nType=simple\nExecStart={bin} daemon\nRestart=on-failure\nRestartSec=5\nEnvironment=RUST_LOG=info\n\n[Install]\nWantedBy=default.target\n"
        );
        fs::write(&unit_path, content).map_err(|e| SyncError::Service(e.to_string()))?;
        let _ = Command::new("systemctl")
            .args(["--user", "daemon-reload"])
            .output();
        let out = Command::new("systemctl")
            .args(["--user", "enable", "--now", "skill-meister.service"])
            .output()
            .map_err(|e| SyncError::Service(e.to_string()))?;
        if !out.status.success() {
            return Err(SyncError::Service(
                String::from_utf8_lossy(&out.stderr).trim().to_owned(),
            ));
        }
        service_status(home)
    }
}

/// Checks current installation and runtime state of the background service.
///
/// # Errors
/// Returns [`SyncError::Service`] on unexpected OS failures.
pub fn service_status(home: &Path) -> Result<ServiceStatus, SyncError> {
    if cfg!(target_os = "macos") {
        let plist = home.join("Library/LaunchAgents/com.alcure.skill-meister.plist");
        let out = Command::new("launchctl")
            .args(["list", "com.alcure.skill-meister"])
            .output()
            .ok();
        let active = out.as_ref().is_some_and(|o| o.status.success());
        let detail = out
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .unwrap_or_default();
        Ok(ServiceStatus {
            manager: "launchd".to_owned(),
            unit_path: plist.display().to_string(),
            installed: plist.is_file(),
            active,
            detail,
        })
    } else if cfg!(target_os = "windows") {
        let out = Command::new("schtasks")
            .args(["/Query", "/TN", "SkillMeisterDaemon"])
            .output()
            .ok();
        let installed = out.as_ref().is_some_and(|o| o.status.success());
        let detail = out
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .unwrap_or_default();
        Ok(ServiceStatus {
            manager: "schtasks".to_owned(),
            unit_path: "SkillMeisterDaemon".to_owned(),
            installed,
            active: installed && detail.contains("Running"),
            detail,
        })
    } else {
        let unit_path = home.join(".config/systemd/user/skill-meister.service");
        let out = Command::new("systemctl")
            .args(["--user", "is-active", "skill-meister.service"])
            .output()
            .ok();
        let detail = out
            .as_ref()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .unwrap_or_default();
        Ok(ServiceStatus {
            manager: "systemd-user".to_owned(),
            unit_path: unit_path.display().to_string(),
            installed: unit_path.is_file(),
            active: detail == "active",
            detail,
        })
    }
}

/// Stops and uninstalls the background daemon service.
///
/// # Errors
/// Returns [`SyncError::Service`] on unexpected removal errors.
pub fn uninstall_service(home: &Path) -> Result<(), SyncError> {
    if cfg!(target_os = "macos") {
        let plist = home.join("Library/LaunchAgents/com.alcure.skill-meister.plist");
        let _ = Command::new("launchctl")
            .args(["unload", "-w", &plist.display().to_string()])
            .output();
        if plist.exists() {
            fs::remove_file(&plist).map_err(|e| SyncError::Service(e.to_string()))?;
        }
    } else if cfg!(target_os = "windows") {
        let _ = Command::new("schtasks")
            .args(["/Delete", "/F", "/TN", "SkillMeisterDaemon"])
            .output();
    } else {
        let _ = Command::new("systemctl")
            .args(["--user", "disable", "--now", "skill-meister.service"])
            .output();
        let unit_path = home.join(".config/systemd/user/skill-meister.service");
        if unit_path.exists() {
            fs::remove_file(&unit_path).map_err(|e| SyncError::Service(e.to_string()))?;
        }
        let _ = Command::new("systemctl")
            .args(["--user", "daemon-reload"])
            .output();
    }
    Ok(())
}
