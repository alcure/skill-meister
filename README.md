<p align="center">
  <img src="assets/icons/skill-meister-128.png" alt="Skill Meister by Alcure" width="96" height="96" />
</p>

<h1 align="center">Skill Meister by Alcure</h1>

<p align="center">
  <strong>Cross-harness AI skill catalog, bidirectional multi-machine sync, 0-token passive usage monitor, per-project profiles, hybrid ACP/HTTP Judge, embedded Web UI, TUI, and opt-in MCP server — in a single Rust binary.</strong>
</p>

<p align="center">
  <strong>English</strong> · <a href="README.pt-BR.md">Português (Brasil)</a>
</p>

<p align="center">
  <a href="docs/en/install-and-deploy.md">Install &amp; Deploy</a> ·
  <a href="docs/en/architecture.md">Architecture &amp; Privacy</a> ·
  <a href="docs/en/guides.md">Guides</a> ·
  <a href="docs/en/reference.md">Reference</a>
</p>

---

## Why Skill Meister?

AI coding agents (`claude`, `codex`, `omp`, `cursor`, `opencode`, `grok`, `mcode`, `hermes`, `pi`, `antigravity`) each store skills, rules, agents, hooks, and MCP configs in different paths and formats. Over time, skills drift across machines, cold skills bloat prompt token budgets on every turn, and nobody knows which skills actually get used.

**Skill Meister** gives you one private Vault synced across every machine via a lightweight self-hosted VPS (or used purely locally), with:

- **Zero private skills shipped in this repository**: only source code, deploy templates, icons, docs, and one tiny bootstrap skill (`skill-meister`) live here. Your skills stay in an out-of-repo Vault (`~/.local/share/skill-meister/vault`).
- **10 harnesses supported**: `omp`, `codex`, `claude`, `grok`, `cursor`, `mcode`, `hermes`, `pi`, `opencode`, and `antigravity` (both `~/.gemini/config/skills` and `~/.gemini/antigravity-cli/skills`).
- **0-token passive telemetry**: native hooks write metadata-only events to a `0600` local spool (zero network in the hot path) and drain in batches to your VPS. Working directories are SHA-256 hashed (`project_hash`); prompt text is never logged.
- **Token-budget control & Advisor**: estimates catalog tokens per skill and harness, flags cold or high-rework skills, and switches them to `on_demand` (served via CLI or opt-in MCP `skill_read`).
- **Groups & Per-Project Profiles**: bundle skills into logical groups, bind profiles to repositories via globs or path hashes (`.skill-meister.toml` override supported), and materialize project-local skills hidden via `.git/info/exclude` (including Git worktrees).
- **Hybrid ACP/HTTP Judge & Fast Prompt Router**: run catalog curation through a local ACP harness (`omp`, `opencode`, `mcode`) or any OpenAI-compatible HTTP API with `0600` key storage, reviewable plans with Git rollback, and protected pinned global groups/skills. At prompt time, `fast_only` (local SQLite FTS5 BM25, 0 tokens, zero network) is the default; `sensitive = true` projects always stay strictly local.
- **Built-in Web UI, TUI, and Desktop widgets**: zero Node/npm required — embedded Axum Web UI with Markdown/YAML editor, Git revision history, rollback, sortable tables, in-place inline actions, back/forward buttons, and persistent remember-me login cookie; Ratatui TUI with a common-editor-style non-modal buffer; Omarchy top-bar widget, macOS menu bar & Dock app, Linux `.desktop`, and Windows tray.
- **Opt-in MCP server (8 tools)**: stdio (`skill-meister mcp`), remote Streamable HTTP (`/mcp`), or local token-backed `mcp-bridge` — installed format-preservingly into your harnesses.
- **Bilingual EN / PT-BR**: auto-detected from OS locale or `Accept-Language`, switchable in CLI (`--lang`), TUI, and Web UI.

## Quick Start

Choose **Full** (CLI + TUI + Daemon + Hooks + App Icon + Menu/Top Bar Widget + 1-click Web UI) or **Terminal only** (CLI + TUI + Daemon + Hooks) during installation:

```bash
# Linux / macOS (interactive prompt, or pass --profile full|terminal)
./scripts/install.sh
./scripts/install.sh --profile full --enable-mcp

# Windows (PowerShell)
.\scripts\install.ps1 -Profile full -EnableMcp
```

Initialize locally or connect to your self-hosted VPS (see [Install & Deploy](docs/en/install-and-deploy.md)):

```bash
# Local-only setup
skill-meister init
skill-meister apply --dry-run
skill-meister hooks install

# Or connect to your VPS (save the client token to ~/.local/share/skill-meister/auth-token, chmod 600)
skill-meister init --server-url https://<your-vps>.ts.net:8445 --machine-name <name>
skill-meister sync --apply
skill-meister hooks install
skill-meister service install
```

Open any interface:

```bash
skill-meister tui              # interactive terminal UI + built-in editor
skill-meister open             # open remote VPS Web UI (or local server)
skill-meister status --json    # compact snapshot for bar widgets and trays
```

## Documentation

| Section | English | Português (Brasil) |
| --- | --- | --- |
| **Install & Deploy** (CLI/TUI/Full, Docker VPS, Tailscale, autostart, desktop menus) | [docs/en/install-and-deploy.md](docs/en/install-and-deploy.md) | [docs/pt-BR/install-and-deploy.md](docs/pt-BR/install-and-deploy.md) |
| **Architecture & Privacy** (10-crate workspace, Vault/SQLite/spool, sync, security model) | [docs/en/architecture.md](docs/en/architecture.md) | [docs/pt-BR/architecture.md](docs/pt-BR/architecture.md) |
| **Guides** (GitHub import, Advisor, Groups, Projects, Judge, Prompt Router, MCP) | [docs/en/guides.md](docs/en/guides.md) | [docs/pt-BR/guides.md](docs/pt-BR/guides.md) |
| **Reference** (CLI commands, TUI hotkeys, Web UI routes, REST API, MCP tools, config) | [docs/en/reference.md](docs/en/reference.md) | [docs/pt-BR/reference.md](docs/pt-BR/reference.md) |

## Requirements

- **Build from source**: Rust `1.95+` (edition `2024`, `#![forbid(unsafe_code)]`). Uses `rustls` (`ring`) and vendored `libgit2` / bundled SQLite — no system OpenSSL or SQLite dev headers required.
- **macOS menu bar app** (full profile only): Xcode Command Line Tools (`swiftc`).
- **VPS deploy**: Docker + Docker Compose (optionally Tailscale Serve for tailnet-only HTTPS).

## Development Checks

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --no-deps -- -D warnings
cargo test --workspace
```

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
