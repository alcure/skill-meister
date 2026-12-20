//! Opt-in format-preserving MCP server config installer across harnesses.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use sm_core::HarnessId;

/// Installs the opt-in `skill-meister` stdio MCP entry into `harness` without clobbering existing servers.
///
/// # Errors
/// Returns an error message string if reading or writing the harness config fails.
pub fn install_mcp_config(
    home: &Path,
    harness: HarnessId,
    bin_path: &Path,
    use_bridge: bool,
    dry_run: bool,
) -> Result<(PathBuf, String), String> {
    let subcmd = if use_bridge { "mcp-bridge" } else { "mcp" };
    let bin = bin_path.display().to_string();
    match harness {
        HarnessId::Claude => {
            let p = home.join(".claude.json");
            let status = upsert_json_mcp(&p, "mcpServers", &bin, subcmd, dry_run)?;
            Ok((p, status))
        }
        HarnessId::Cursor => {
            let p = home.join(".cursor/mcp.json");
            let status = upsert_json_mcp(&p, "mcpServers", &bin, subcmd, dry_run)?;
            Ok((p, status))
        }
        HarnessId::Mcode => {
            let p = home.join(".minimax/mcp.json");
            let status = upsert_json_mcp(&p, "mcpServers", &bin, subcmd, dry_run)?;
            Ok((p, status))
        }
        HarnessId::Omp => {
            let p = home.join(".omp/agent/mcp.json");
            let status = upsert_json_mcp(&p, "mcpServers", &bin, subcmd, dry_run)?;
            Ok((p, status))
        }
        HarnessId::Antigravity => {
            let p = home.join(".gemini/config/mcp_config.json");
            let status = upsert_json_mcp(&p, "mcpServers", &bin, subcmd, dry_run)?;
            Ok((p, status))
        }
        HarnessId::Codex => {
            let p = home.join(".codex/config.toml");
            let status = upsert_toml_mcp(&p, &bin, subcmd, false, dry_run)?;
            Ok((p, status))
        }
        HarnessId::Grok => {
            let p = home.join(".grok/config.toml");
            let status = upsert_toml_mcp(&p, &bin, subcmd, true, dry_run)?;
            Ok((p, status))
        }
        HarnessId::Opencode => {
            let p = home.join(".config/opencode/opencode.json");
            let status = upsert_opencode_mcp(&p, &bin, subcmd, dry_run)?;
            Ok((p, status))
        }
        HarnessId::Hermes => {
            let p = home.join(".hermes/config.yaml");
            let status = upsert_hermes_yaml_mcp(&p, &bin, subcmd, dry_run)?;
            Ok((p, status))
        }
        HarnessId::Pi => Ok((
            home.join(".pi/agent/extensions"),
            "pi_requires_ts_extension_bridge".to_owned(),
        )),
    }
}

fn upsert_json_mcp(
    path: &Path,
    root_key: &str,
    bin: &str,
    subcmd: &str,
    dry_run: bool,
) -> Result<String, String> {
    let mut doc: Value = if path.is_file() {
        let raw = fs::read_to_string(path).map_err(|e| e.to_string())?;
        serde_json::from_str(&raw).map_err(|e| e.to_string())?
    } else {
        json!({})
    };
    let obj = doc
        .as_object_mut()
        .ok_or_else(|| "config root is not a JSON object".to_owned())?;
    let servers = obj
        .entry(root_key.to_owned())
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| format!("{root_key} is not a JSON object"))?;
    let entry = json!({
        "command": bin,
        "args": [subcmd]
    });
    if servers.get("skill-meister") == Some(&entry) {
        return Ok("already_current".to_owned());
    }
    if dry_run {
        return Ok("would_install".to_owned());
    }
    servers.insert("skill-meister".to_owned(), entry);
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("json.sm-tmp");
    let data = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())? + "\n";
    fs::write(&tmp, data).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    Ok("installed".to_owned())
}

fn upsert_opencode_mcp(
    path: &Path,
    bin: &str,
    subcmd: &str,
    dry_run: bool,
) -> Result<String, String> {
    let mut doc: Value = if path.is_file() {
        let raw = fs::read_to_string(path).map_err(|e| e.to_string())?;
        serde_json::from_str(&raw).map_err(|e| e.to_string())?
    } else {
        json!({})
    };
    let obj = doc
        .as_object_mut()
        .ok_or_else(|| "config root is not a JSON object".to_owned())?;
    let servers = obj
        .entry("mcp".to_owned())
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| "mcp is not a JSON object".to_owned())?;
    let entry = json!({
        "type": "local",
        "command": [bin, subcmd],
        "enabled": true
    });
    if servers.get("skill-meister") == Some(&entry) {
        return Ok("already_current".to_owned());
    }
    if dry_run {
        return Ok("would_install".to_owned());
    }
    servers.insert("skill-meister".to_owned(), entry);
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("json.sm-tmp");
    let data = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())? + "\n";
    fs::write(&tmp, data).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    Ok("installed".to_owned())
}

fn upsert_toml_mcp(
    path: &Path,
    bin: &str,
    subcmd: &str,
    include_enabled: bool,
    dry_run: bool,
) -> Result<String, String> {
    let raw = if path.is_file() {
        fs::read_to_string(path).map_err(|e| e.to_string())?
    } else {
        String::new()
    };
    let mut doc: toml_edit::DocumentMut = raw
        .parse()
        .map_err(|e: toml_edit::TomlError| e.to_string())?;
    if let Some(existing) = doc
        .get("mcp_servers")
        .and_then(|v| v.get("skill-meister"))
        .and_then(|v| v.as_table())
    {
        let same_cmd = existing.get("command").and_then(|v| v.as_str()) == Some(bin);
        let same_args = existing
            .get("args")
            .and_then(|v| v.as_array())
            .is_some_and(|a| a.len() == 1 && a.get(0).and_then(|x| x.as_str()) == Some(subcmd));
        let same_enabled =
            !include_enabled || existing.get("enabled").and_then(|v| v.as_bool()) == Some(true);
        if same_cmd && same_args && same_enabled {
            return Ok("already_current".to_owned());
        }
    }
    if dry_run {
        return Ok("would_install".to_owned());
    }
    if !doc.contains_key("mcp_servers") {
        doc.insert(
            "mcp_servers",
            toml_edit::Item::Table(toml_edit::Table::new()),
        );
    }
    let tbl = doc["mcp_servers"]
        .as_table_mut()
        .ok_or_else(|| "mcp_servers is not a TOML table".to_owned())?;
    let mut entry = toml_edit::Table::new();
    entry.insert("command", toml_edit::value(bin));
    let mut args = toml_edit::Array::new();
    args.push(subcmd);
    entry.insert("args", toml_edit::value(args));
    if include_enabled {
        entry.insert("enabled", toml_edit::value(true));
    }
    tbl.insert("skill-meister", toml_edit::Item::Table(entry));

    if let Some(p) = path.parent() {
        fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("toml.sm-tmp");
    fs::write(&tmp, doc.to_string()).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    Ok("installed".to_owned())
}

fn upsert_hermes_yaml_mcp(
    path: &Path,
    bin: &str,
    subcmd: &str,
    dry_run: bool,
) -> Result<String, String> {
    let raw = if path.is_file() {
        fs::read_to_string(path).map_err(|e| e.to_string())?
    } else {
        String::new()
    };
    let escaped_bin = bin.replace('\\', "\\\\").replace('"', "\\\"");
    let entry_block = format!(
        "  skill-meister:\n    command: \"{escaped_bin}\"\n    args:\n      - \"{subcmd}\"\n"
    );

    let lines: Vec<&str> = raw.lines().collect();
    let mcp_idx = lines
        .iter()
        .position(|line| line.trim_end() == "mcp_servers:" && !line.starts_with(' '));

    let next_raw = if let Some(idx) = mcp_idx {
        let mut end = lines.len();
        for (offset, line) in lines.iter().enumerate().skip(idx + 1) {
            let trimmed = line.trim();
            if !trimmed.is_empty()
                && !trimmed.starts_with('#')
                && !line.starts_with(' ')
                && !line.starts_with('\t')
            {
                end = offset;
                break;
            }
        }
        let already = lines[idx + 1..end]
            .iter()
            .any(|line| line.trim() == "skill-meister:" && line.starts_with("  "));
        if already {
            return Ok("already_current".to_owned());
        }
        if dry_run {
            return Ok("would_install".to_owned());
        }
        let mut out = String::new();
        for line in &lines[..=idx] {
            out.push_str(line);
            out.push('\n');
        }
        out.push_str(&entry_block);
        for line in &lines[idx + 1..] {
            out.push_str(line);
            out.push('\n');
        }
        out
    } else {
        if dry_run {
            return Ok("would_install".to_owned());
        }
        let mut out = raw;
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str("# BEGIN skill-meister-mcp\nmcp_servers:\n");
        out.push_str(&entry_block);
        out.push_str("# END skill-meister-mcp\n");
        out
    };

    if let Some(p) = path.parent() {
        fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("yaml.sm-tmp");
    fs::write(&tmp, next_raw).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    Ok("installed".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn opencode_uses_local_command_array_and_enabled() {
        let dir = TempDir::new().unwrap();
        let cfg_dir = dir.path().join(".config/opencode");
        fs::create_dir_all(&cfg_dir).unwrap();
        fs::write(
            cfg_dir.join("opencode.json"),
            r#"{"theme":"system","autoupdate":false}"#,
        )
        .unwrap();

        let bin = Path::new("/usr/local/bin/skill-meister");
        let (path, status) =
            install_mcp_config(dir.path(), HarnessId::Opencode, bin, false, false).unwrap();
        assert_eq!(status, "installed");
        let doc: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(doc["theme"], "system");
        assert_eq!(
            doc["mcp"]["skill-meister"],
            json!({
                "type": "local",
                "command": ["/usr/local/bin/skill-meister", "mcp"],
                "enabled": true
            })
        );
        let (_, status2) =
            install_mcp_config(dir.path(), HarnessId::Opencode, bin, false, false).unwrap();
        assert_eq!(status2, "already_current");
    }

    #[test]
    fn grok_and_codex_preserve_ai_memory_and_set_grok_enabled() {
        let dir = TempDir::new().unwrap();
        fs::create_dir_all(dir.path().join(".grok")).unwrap();
        fs::write(
            dir.path().join(".grok/config.toml"),
            "[mcp_servers.ai-memory]\ncommand = \"/usr/bin/ai-memory\"\nargs = [\"mcp-bridge\"]\nenabled = true\n",
        )
        .unwrap();
        let bin = Path::new("/usr/local/bin/skill-meister");
        let (gpath, gstatus) =
            install_mcp_config(dir.path(), HarnessId::Grok, bin, false, false).unwrap();
        assert_eq!(gstatus, "installed");
        let graw = fs::read_to_string(&gpath).unwrap();
        let gdoc: toml_edit::DocumentMut = graw.parse().unwrap();
        assert_eq!(
            gdoc["mcp_servers"]["ai-memory"]["command"].as_str(),
            Some("/usr/bin/ai-memory")
        );
        assert_eq!(
            gdoc["mcp_servers"]["skill-meister"]["enabled"].as_bool(),
            Some(true)
        );
        assert_eq!(
            install_mcp_config(dir.path(), HarnessId::Grok, bin, false, false)
                .unwrap()
                .1,
            "already_current"
        );

        fs::create_dir_all(dir.path().join(".codex")).unwrap();
        fs::write(
            dir.path().join(".codex/config.toml"),
            "[mcp_servers.ai-memory]\ncommand = \"/usr/bin/ai-memory\"\n",
        )
        .unwrap();
        let (cpath, cstatus) =
            install_mcp_config(dir.path(), HarnessId::Codex, bin, false, false).unwrap();
        assert_eq!(cstatus, "installed");
        let cdoc: toml_edit::DocumentMut = fs::read_to_string(&cpath).unwrap().parse().unwrap();
        assert_eq!(
            cdoc["mcp_servers"]["ai-memory"]["command"].as_str(),
            Some("/usr/bin/ai-memory")
        );
        assert!(
            cdoc["mcp_servers"]["skill-meister"]
                .get("enabled")
                .is_none()
        );
    }

    #[test]
    fn hermes_yaml_inserts_idempotently_and_preserves_existing_sections() {
        let dir = TempDir::new().unwrap();
        let hdir = dir.path().join(".hermes");
        fs::create_dir_all(&hdir).unwrap();
        fs::write(
            hdir.join("config.yaml"),
            "plugins:\n  enabled:\n    - herdr-agent-state\n",
        )
        .unwrap();
        let bin = Path::new("/usr/local/bin/skill-meister");
        let (path, status) =
            install_mcp_config(dir.path(), HarnessId::Hermes, bin, false, false).unwrap();
        assert_eq!(status, "installed");
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("herdr-agent-state"));
        assert!(text.contains("mcp_servers:\n  skill-meister:"));
        assert!(text.contains("command: \"/usr/local/bin/skill-meister\""));
        assert_eq!(
            install_mcp_config(dir.path(), HarnessId::Hermes, bin, false, false)
                .unwrap()
                .1,
            "already_current"
        );
    }

    #[test]
    fn json_harnesses_preserve_existing_ai_memory_servers() {
        let dir = TempDir::new().unwrap();
        let bin = Path::new("/usr/local/bin/skill-meister");
        for (harness, rel) in [
            (HarnessId::Claude, ".claude.json"),
            (HarnessId::Omp, ".omp/agent/mcp.json"),
            (HarnessId::Mcode, ".minimax/mcp.json"),
            (HarnessId::Cursor, ".cursor/mcp.json"),
            (HarnessId::Antigravity, ".gemini/config/mcp_config.json"),
        ] {
            let full = dir.path().join(rel);
            fs::create_dir_all(full.parent().unwrap()).unwrap();
            fs::write(
                &full,
                r#"{"mcpServers":{"ai-memory":{"command":"/usr/bin/ai-memory","args":["mcp-bridge"]}}}"#,
            )
            .unwrap();
            let (_, status) = install_mcp_config(dir.path(), harness, bin, false, false).unwrap();
            assert_eq!(status, "installed");
            let doc: Value = serde_json::from_str(&fs::read_to_string(&full).unwrap()).unwrap();
            assert_eq!(
                doc["mcpServers"]["ai-memory"]["command"],
                "/usr/bin/ai-memory"
            );
            assert_eq!(
                doc["mcpServers"]["skill-meister"],
                json!({"command": "/usr/local/bin/skill-meister", "args": ["mcp"]})
            );
        }
    }
}
