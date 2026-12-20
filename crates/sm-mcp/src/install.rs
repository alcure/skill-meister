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
            let status = upsert_toml_mcp(&p, &bin, subcmd, dry_run)?;
            Ok((p, status))
        }
        HarnessId::Grok => {
            let p = home.join(".grok/config.toml");
            let status = upsert_toml_mcp(&p, &bin, subcmd, dry_run)?;
            Ok((p, status))
        }
        HarnessId::Opencode => {
            let p = home.join(".config/opencode/opencode.json");
            let status = upsert_json_mcp(&p, "mcp", &bin, subcmd, dry_run)?;
            Ok((p, status))
        }
        HarnessId::Hermes => Ok((
            home.join(".hermes/config.yaml"),
            "manual_add_mcp_servers_skill_meister".to_owned(),
        )),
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

fn upsert_toml_mcp(path: &Path, bin: &str, subcmd: &str, dry_run: bool) -> Result<String, String> {
    let raw = if path.is_file() {
        fs::read_to_string(path).map_err(|e| e.to_string())?
    } else {
        String::new()
    };
    let mut doc: toml_edit::DocumentMut = raw
        .parse()
        .map_err(|e: toml_edit::TomlError| e.to_string())?;
    if doc
        .get("mcp_servers")
        .and_then(|v| v.get("skill-meister"))
        .is_some()
    {
        return Ok("already_current".to_owned());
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
    tbl.insert("skill-meister", toml_edit::Item::Table(entry));

    if let Some(p) = path.parent() {
        fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    fs::write(path, doc.to_string()).map_err(|e| e.to_string())?;
    Ok("installed".to_owned())
}
