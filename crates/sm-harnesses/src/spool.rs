//! Offline atomic `0600` spool for 0-token passive hook events.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sm_core::UsageEvent;

use crate::HarnessError;

const MAX_SPOOL_FILES: usize = 10_000;
const SPOOL_TTL_SECS: u64 = 7 * 24 * 3600;

/// Writes a single usage event atomically to `spool_dir` with `0600` permissions on Unix.
///
/// # Errors
/// Returns [`HarnessError`] if directory creation or writing fails.
pub fn write_spool_event(spool_dir: &Path, event: &UsageEvent) -> Result<PathBuf, HarnessError> {
    fs::create_dir_all(spool_dir)
        .map_err(|e| HarnessError::io(spool_dir.display().to_string(), e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(spool_dir, fs::Permissions::from_mode(0o700));
    }

    enforce_limits(spool_dir);

    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let pid = std::process::id();
    let key_short: String = event.ingest_key.chars().take(12).collect();
    let file_name = format!("{ms:013}-{pid}-{key_short}.json");
    let final_path = spool_dir.join(&file_name);
    let tmp_path = spool_dir.join(format!(".{file_name}.tmp"));

    let payload = serde_json::to_vec(event)?;
    {
        let mut f = File::create(&tmp_path)
            .map_err(|e| HarnessError::io(tmp_path.display().to_string(), e))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o600));
        }
        f.write_all(&payload)
            .map_err(|e| HarnessError::io(tmp_path.display().to_string(), e))?;
        f.sync_all()
            .map_err(|e| HarnessError::io(tmp_path.display().to_string(), e))?;
    }
    fs::rename(&tmp_path, &final_path)
        .map_err(|e| HarnessError::io(final_path.display().to_string(), e))?;
    Ok(final_path)
}

/// Reads up to `limit` spooled events ordered oldest-first, returning `(paths, events)`.
///
/// # Errors
/// Returns [`HarnessError`] on directory read failure.
pub fn read_spool_batch(
    spool_dir: &Path,
    limit: usize,
) -> Result<(Vec<PathBuf>, Vec<UsageEvent>), HarnessError> {
    if !spool_dir.is_dir() {
        return Ok((Vec::new(), Vec::new()));
    }
    let mut files: Vec<PathBuf> = fs::read_dir(spool_dir)
        .map_err(|e| HarnessError::io(spool_dir.display().to_string(), e))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension().and_then(|e| e.to_str()) == Some("json")
                && !p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with('.'))
        })
        .collect();
    files.sort();
    files.truncate(limit);

    let mut valid_paths = Vec::with_capacity(files.len());
    let mut events = Vec::with_capacity(files.len());
    for p in files {
        match fs::read(&p)
            .ok()
            .and_then(|b| serde_json::from_slice::<UsageEvent>(&b).ok())
        {
            Some(ev) => {
                valid_paths.push(p);
                events.push(ev);
            }
            None => {
                let _ = fs::remove_file(&p);
            }
        }
    }
    Ok((valid_paths, events))
}

/// Deletes drained spool files best-effort.
pub fn remove_spool_files(paths: &[PathBuf]) {
    for p in paths {
        let _ = fs::remove_file(p);
    }
}

fn enforce_limits(spool_dir: &Path) {
    let Ok(entries) = fs::read_dir(spool_dir) else {
        return;
    };
    let cutoff = SystemTime::now() - Duration::from_secs(SPOOL_TTL_SECS);
    let mut json_files: Vec<(String, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        if let Ok(meta) = entry.metadata()
            && let Ok(modified) = meta.modified()
            && modified < cutoff
        {
            let _ = fs::remove_file(&p);
            continue;
        }
        let name = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_owned();
        json_files.push((name, p));
    }
    if json_files.len() > MAX_SPOOL_FILES {
        json_files.sort_by(|a, b| a.0.cmp(&b.0));
        let drop_n = json_files.len() - MAX_SPOOL_FILES;
        for (_, p) in json_files.into_iter().take(drop_n) {
            let _ = fs::remove_file(p);
        }
    }
}
