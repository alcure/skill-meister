# Reference

[← Guides](guides.md) · [Português (Brasil)](../pt-BR/reference.md)

Complete reference for CLI commands, TUI keybindings, Web UI routes, REST API v1, MCP tools, and configuration files.

---

## 1. CLI Commands

Global flags (available on every subcommand):
- `--config <path>`: override `config.toml` path.
- `--lang <en|pt-BR>`: override output language.
- `--json`: emit machine-readable JSON where supported.

### Setup, Sync & Service
| Command | Description |
| --- | --- |
| `init [--server-url <url>] [--machine-name <name>]` | Initialize config, private Vault, SQLite index, and built-in `skill-meister` skill. |
| `serve [--bind <addr>] [--enable-mcp]` | Run embedded HTTP server (Web UI + REST API v1 + optional Streamable HTTP `/mcp`). |
| `daemon` | Run background loop (spool drain, sync, Judge job worker, drift audit, upstream check). |
| `sync [--apply]` | Drain spooled events and run one bidirectional sync cycle (optionally re-apply harness links). |
| `apply [--dry-run] [--harnesses <list>] [--agent-dir <path>]` | Materialize Vault artifacts into detected harness roots. |
| `doctor` | Audit harness roots, drift, Vault health, spool backlog, and service status. |
| `service <install\|status\|uninstall>` | Manage OS background daemon service (`systemd --user`, `launchd`, Windows). |
| `machines` | List connected machines recorded on the server/store. |
| `status [--local-only]` | Emit compact live status snapshot for bar widgets, menu bars, and trays. |
| `open [--path <route>] [--webapp] [--local]` | Open the Web UI (remote VPS when configured, or local server). |
| `completions <shell>` | Generate shell completion scripts (`bash`, `zsh`, `fish`, `powershell`, etc.). |

### Catalog, Delivery & Advisor
| Command | Description |
| --- | --- |
| `import omp-skills <path>` | Import an existing `OMP-Skills` checkout read-only into the private Vault. |
| `import github <url> [--collection <c>] [--visibility <v>]` | Import skill(s) from GitHub `owner/repo` or URL. |
| `list [-q\|--query <q>] [--kind <k>] [--delivery <mode>]` | Search and list Vault artifacts. |
| `read <id> [--kind <k>] [--file <SKILL.md>]` | Print an artifact file for on-demand loading. |
| `edit <id> [--kind <k>] [--file <SKILL.md>]` | Open file in `$EDITOR`, commit to Vault Git, and reindex. |
| `set-delivery <id> <native\|on_demand>` | Switch delivery mode to save prompt tokens. |
| `enable <id> [--kind <k>]` | Enable an artifact across target harnesses. |
| `disable <id> [--kind <k>]` | Disable an artifact across harnesses while keeping it in the Vault. |
| `remove <id> [--kind <k>] [--reason <text>]` | Retire an artifact and record a sync tombstone. |
| `advisor [--cold-days <30>] [--apply-on-demand]` | Show cleanup recommendations or bulk-demote never-used native skills. |
| `check-updates` | Check upstream commits for all imported external GitHub/Git skills. |

### Groups, Projects & Judge
| Command | Description |
| --- | --- |
| `group <list\|create\|delete\|enable\|disable\|add\|remove>` | Manage logical skill groups. |
| `project list` | List all configured project profiles. |
| `project create <id> [--name] [--description] [--patterns] [--path] [--groups] [--enable] [--disable] [--sensitive]` | Create or update a project profile. |
| `project apply [path] [--profile <id>]` | Materialize matching profile into workspace (hidden via `.git/info/exclude`). |
| `project auto [path] [--apply]` | Detect stack from structural filenames only and propose (or apply) a profile. |
| `project clean [path]` | Remove Vault-managed project-local links and `.git/info/exclude` block. |
| `project delete <id>` | Soft-delete a project profile so deletion syncs across machines. |
| `curate [--apply]` | Run the hybrid Curator to generate a reviewable plan (or apply immediately, protecting pinned globals). |
| `judge config` | Show Judge config and API key status. |
| `judge set [--backend] [--acp-harness] [--acp-args] [--http-base-url] [--model] [--fallback-models] [--prompt-mode] [--max-prompt-suggestions] [--hybrid-timeout-ms] [--auto-detect-projects] [--allow-description-edits] [--pin-groups] [--pin-skills]` | Update Judge configuration in `vault.toml`. |
| `judge set-key --stdin` | Save HTTP Judge API key into owner-only `0600` file. |
| `judge models` | Discover available models from configured ACP harness or HTTP endpoint. |
| `judge plans` | List recent reviewable Judge plans. |
| `judge apply <plan-id> [--actions 0,2,3]` | Apply selected (or default-selected) actions from a plan. |

### Telemetry, Conflicts, Hooks, Tokens & MCP
| Command | Description |
| --- | --- |
| `usage [--cold-days <30>]` | Show usage stats, cold skills, and per-harness token budgets. |
| `outcome --skill <s> --harness <h> --result <aceito\|retrabalho\|revertido\|abandonado\|bloqueado> [--rounds] [--check] [--duration-s] [--model-family]` | Record metadata-only outcome telemetry. |
| `experiment --id <id> [--metric] [--threshold] [--deadline] [--verdict] [--date]` | Declare or close an experiment. |
| `backfill [--reset]` | Scan local session transcripts read-only and import legacy `telemetria.py` JSONL. |
| `conflicts list` / `conflicts resolve <id> --resolution <keep_local\|accept_remote\|import\|dismiss>` | List or resolve sync conflicts and drift. |
| `hooks install [--dry-run]` | Install non-destructive passive hooks across detected harnesses. |
| `hook --harness <h> --event <e>` | Internal hot-path hook receiver (reads stdin JSON, writes `0600` spool, zero network). |
| `token create <label> [--role <client\|admin>]` / `token list` / `token revoke <id-or-label>` | Manage revocable hashed API tokens. |
| `mcp` | Run opt-in stdio JSON-RPC 2.0 MCP server (8 tools). |
| `mcp install --harness <h> [--bridge] [--dry-run]` | Install MCP config entry into a harness (preserving unrelated servers). |
| `mcp-bridge` | Local stdio bridge forwarding JSON-RPC calls to remote VPS `/mcp` using local `0600` `auth-token`. |
| `tui` | Launch interactive Ratatui terminal UI. |

---

## 2. TUI Tabs & Keybindings

### Tabs
`1` Dashboard · `2` Skills · `3` Advisor · `4` Groups · `5` Conflicts · `6` Machines

### Global Keys
- `Tab` / `→` / `l` (except Conflicts) and `Shift-Tab` / `←`: switch tabs.
- `1`–`6`: jump directly to a tab.
- `s`: sync with remote server.
- `a`: apply Vault to harnesses.
- `?` / `F1`: help modal.
- `q`: quit.

### Skills Tab (`2`) & Advisor Tab (`3`)
- `j` / `↓`, `k` / `↑`: move selection.
- `/`: search filter (`Skills`) · `f`: cycle status filter · `o`: cycle sort order.
- `Space`: enable/disable (`Skills`) or disable (`Advisor`).
- `d`: toggle `native` ↔ `on_demand` (`Skills`) or demote to `on_demand` (`Advisor`).
- `B`: bulk move all never-used native skills to `on_demand` (`Advisor`).
- `Enter` / `e`: open built-in non-modal text editor (`Skills`).
- `E`: open in external `$EDITOR` (`Skills`).
- `g`: assign skill to a group (`Skills`).
- `x`: remove artifact (with confirmation modal).

### Built-in Non-Modal Editor Hotkeys
- `Ctrl+S`: save to Vault and commit to Git
- `Ctrl+F`: find (`Enter` next match, `Esc` close find bar)
- `Ctrl+Z` / `Ctrl+Y`: undo / redo (up to 100 steps)
- `Ctrl+K`: cut current line · `Ctrl+D`: duplicate current line
- `Ctrl+B`: cycle files inside the bundle
- `Ctrl+E`: hand off to external `$EDITOR`, then reload
- `Ctrl+Q` / `Esc`: close (prompts to save, discard, or cancel if dirty)

---

## 3. Web UI Routes

Every screen includes `<` / `>` history navigation buttons in the header, language toggle (`EN` / `PT-BR`), sortable table columns (`sessionStorage`-persisted), and in-place `fetch` submits that preserve scroll position.

| Route | Purpose |
| --- | --- |
| `/login` | Token login with persistent **"Keep me signed in (1 year)"** cookie (`Max-Age=31536000; HttpOnly; SameSite=Lax`, `+ Secure` on HTTPS). |
| `/` | Dashboard: KPIs, token budgets per harness, top skills, cold skills. |
| `/catalog` | Full catalog with filters, search, inline `On demand`/`Native`/`Disable`/`Reactivate`, bulk actions, and upstream check. |
| `/advisor` | Cleanup & token-saving recommendations with 1-click bulk apply for unused skills. |
| `/groups` | Create, toggle, set delivery, and delete logical skill groups. |
| `/projects` | Create, edit, and delete per-project profiles (patterns, hashes, groups, enables/disables, `sensitive` flag). |
| `/judge` | Configure ACP/HTTP Judge, API key (`0600`), model discovery, pinned global groups/skills, prompt routing mode, trigger `curate`, and review/apply/dismiss/rollback plans. |
| `/artifact/{kind}/{id}` | Markdown/YAML editor with live preview, metadata editing, new bundle file, Git revision history, rollback, delivery/enable/remove. |
| `/import` | Import external GitHub repositories or create a new skill from scratch. |
| `/conflicts` | Resolve sync conflicts and harness drift. |
| `/machines` | Connected machines and revocable API token management (`client` / `admin`). |
| `/telemetry` | Outcome and experiment rollups. |

---

## 4. REST API v1

All `/api/v1/*` endpoints (except `/api/v1/healthz` and `/healthz`) require `Authorization: Bearer <token>` or a valid `sm_session` cookie.

| Method & Path | Description |
| --- | --- |
| `GET /healthz`, `GET /api/v1/healthz` | Liveness and version JSON. |
| `GET /api/v1/sync/manifest` | Current server manifest for diffing. |
| `POST /api/v1/sync/push` | Push Vault artifact bundles & manifest updates (64 MiB limit). |
| `POST /api/v1/sync/pull` | Pull requested artifact bundles from server. |
| `POST /api/v1/events/batch` | Upload batched passive usage events. |
| `POST /api/v1/events/reset-backfill` | Clear prior `transcript_backfill` events before a clean rescan. |
| `POST /api/v1/outcomes/batch` | Upload batched outcome records. |
| `POST /api/v1/machines/heartbeat` | Report machine health & metadata. |
| `GET /api/v1/machines` | List registered machines. |
| `GET /api/v1/usage` | Usage summary, cold skills, and per-harness token budgets. |
| `GET /api/v1/catalog` | Filtered catalog entries. |
| `GET /api/v1/advisor` | Cleanup recommendations. |
| `GET /api/v1/groups` | Configured skill groups. |
| `GET /api/v1/projects` | Configured project profiles. |
| `GET /api/v1/judge/config` | Current Judge configuration (never returns secrets). |
| `GET /api/v1/judge/plans` | Recent Judge plans. |
| `GET /api/v1/judge/jobs` | Recent queued Judge jobs. |
| `POST /api/v1/judge/jobs/enqueue` | Enqueue a `curate` or model-discovery job for a local daemon. |
| `POST /api/v1/judge/jobs/claim` | Claim next queued job (used by local daemon). |
| `POST /api/v1/judge/jobs/{id}/complete` | Complete a claimed job with plan or discovered models. |
| `POST /api/v1/judge/jobs/{id}/fail` | Mark a claimed job failed with error message. |
| `GET /api/v1/judge/models` | Cached discovered models. |
| `POST /api/v1/judge/models/report` | Upload discovered models from local daemon. |
| `GET /api/v1/conflicts` | Open sync conflicts and drift entries. |
| `POST /api/v1/preview` | Render Markdown preview to HTML. |
| `POST /mcp` | Opt-in Streamable HTTP MCP endpoint (when `--enable-mcp` is set). |

---

## 5. MCP Tools (8) & Harness Config Paths

Protocol version: `2025-03-26` (JSON-RPC 2.0).

| Tool | Required Args | Purpose |
| --- | --- | --- |
| `skill_search` | — | Search artifacts (`query`, `kind`, `delivery`), returns compact metadata + tokens + usage. |
| `skill_read` | `id` | Read `SKILL.md` or bundled file on demand (records `McpRead` usage). |
| `skill_save` | `id`, `content` | Create or update a bundle file in the Vault and commit to Git. |
| `skill_import_github` | `url` | Import skill(s) from GitHub `owner/repo` or URL into the Vault. |
| `skill_usage_report` | — | KPIs, top used skills, and per-harness token budgets (`cold_days` optional). |
| `skill_drift_status` | — | List open sync conflicts and local harness drift. |
| `skill_set_delivery` | `id` | Switch `delivery` (`native`/`on_demand`) or `enabled` (`true`/`false`). |
| `skill_outcome_record` | `skill`, `result` | Record metadata-only outcome (`aceito`, `retrabalho`, `revertido`, `abandonado`, `bloqueado`). |

Config paths managed by `skill-meister mcp install --harness <h>`:

| Harness | Config file |
| --- | --- |
| `claude` | `~/.claude.json` (`mcpServers`) |
| `cursor` | `~/.cursor/mcp.json` (`mcpServers`) |
| `mcode` | `~/.minimax/mcp.json` (`mcpServers`) |
| `omp` | `~/.omp/agent/mcp.json` (`mcpServers`) |
| `antigravity` | `~/.gemini/config/mcp_config.json` (`mcpServers`) |
| `codex` | `~/.codex/config.toml` (`[mcp_servers]`) |
| `grok` | `~/.grok/config.toml` (`[mcp_servers]`) |
| `opencode` | `~/.config/opencode/opencode.json` |
| `hermes` | `~/.hermes/config.yaml` |
| `pi` | `~/.pi/agent/extensions` (TS extension bridge required) |

---

## 6. Configuration Files (`config.toml`)

Default path: `~/.config/skill-meister/config.toml` (Linux/macOS) or `%APPDATA%\skill-meister\config.toml` (Windows).

```toml
machine_id = "<uuid>"
machine_name = "my-workstation"
# language = "en"              # optional: "en" or "pt-BR"
# vault_dir = "/custom/vault"  # default: <data_dir>/vault
# data_dir = "/custom/data"    # default: ~/.local/share/skill-meister

[sync]
# omp_skills_dir = "/home/user/OMP-Skills"
server_url = "https://<your-vps>.ts.net:8445"
# token_file = "/path/to/auth-token"  # default: <data_dir>/auth-token
drain_interval_secs = 15
sync_interval_secs = 60
drift_interval_secs = 300
upstream_check_interval_secs = 21600

[server]
bind = "127.0.0.1:49400"
enable_mcp = false

[privacy]
hash_project_paths = true
cold_days = 30
```

### Automatic skill updates

On each sync cycle the daemon detects edits inside Vault bundles, including edits through client links. It updates the index and repairs native skill links even offline. On-demand delivery, disabled skills and client restrictions remain in effect. Other machines receive revisions on their next cycle after the editing machine syncs.

To watch an OMP-Skills Git checkout too, set the absolute `omp_skills_dir` path under `[sync]` and restart the daemon. The watcher reads `catalogo.json`, registered skills and their bundled files. Tracked edits need no commit. Stage new skill files with `git add`. Untracked files or symlinks in a skill directory defer its import. Removing a source directory never deletes a Vault skill.

Run `skill-meister sync --apply` for an immediate cycle and `skill-meister apply --dry-run` to check links. Use `skill-meister conflicts` for concurrent edits across machines. If the checkout and Vault changed separately, the daemon keeps both and logs the divergence. Reconcile the two folders to establish a common base again. Sync never writes back to the checkout. Running sessions may need a reload to discover changes.

### Admin token recovery

1. While you still have your admin token, sign in over HTTPS and open **Machines → Token recovery**. Re-enter the current token.
2. Scan the locally generated QR in your authenticator or use manual setup. Store the 64-character recovery key separately from the authenticator. The key is shown once.
3. Paste the saved key and confirm a six-digit code within ten minutes. Your existing token stays valid.
4. If you lose the token, choose **Recover admin token** on the login page. Enter the key and a fresh code. Save the new token, sign in again and review the tokens on **Machines**.

Recovery replaces the token linked to the key and immediately invalidates every session using it. Update any clients sharing that token. Separate `client` tokens remain valid. Only admins can manage tokens in the dashboard.

Each code works once. After five errors with the same key, wait 15 minutes. The server stores a hash of the recovery key and an encrypted TOTP seed. Normal login still uses a token.

**Lost key or new phone.** If you still have the token, run `skill-meister token list` on the server. Use the exact UUID with `skill-meister token reset-recovery <id>` and enroll again in the dashboard. This disables the old recovery method and keeps the token valid.

**No previous setup or missing both the token and a recovery factor.** In a private server terminal, run `skill-meister token create new-admin --role admin`. Store the result in a password manager. Verify access before revoking the old token by UUID with `skill-meister token revoke <id>`. For Docker, prefix these commands with `docker exec skill-meister`. Keep secrets out of chats and logs.

### Sync log

Filter by skill name at `/sync-log`. Each row shows the revision observed by the server, recorded source, delivery policy and first acknowledgement per machine in UTC. The initial inventory marks the start of tracking. Clients report verified local copies after automatic sync or `sync --apply`. An acknowledgement records receipt, including disabled and on-demand skills. It does not imply usage. Unconfirmed machines may have skipped that revision, be offline or need an upgrade. History stores no skill bodies.
