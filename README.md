# Skill Meister by Alcure

Cross-platform (Linux, macOS, Windows), single-binary Rust catalog, bidirectional sync engine, 0-token passive usage monitor, embedded Web UI + Markdown editor, Ratatui TUI, and opt-in MCP server for AI coding-agent skills, rules, agents, hooks, extensions, commands, and plugins.

## Highlights

- **Zero private skills in the public repo**: only code, docs, deploy templates, and one compact bootstrap skill (`skill-meister`) ship here. Your private skills live in an out-of-repo Vault (`~/.local/share/skill-meister/vault`).
- **10 harnesses supported**: `omp`, `codex`, `claude`, `grok`, `cursor`, `mcode`, `hermes`, `pi`, `opencode`, and `antigravity` (both `~/.gemini/config/skills` and `~/.gemini/antigravity-cli/skills`).
- **0-token passive telemetry**: native hooks write metadata-only events (`0600` atomic spool, zero network in hot path) and drain in batches to your VPS. Zero prompt text or raw project paths leave your machine by default (`project_hash`).
- **Token-budget control**: measures prompt-catalog tokens per skill/harness and lets you switch cold skills to `on_demand` (served via CLI or opt-in MCP `skill_read`).
- **Built-in Web UI & practical editor**: zero Node/npm required — edit Markdown/YAML bundles, preview live, browse Git revision history, rollback, import GitHub repos, and resolve sync conflicts/drift from any browser.
- **Bilingual EN / PT-BR**: auto-detected from OS locale or `Accept-Language`, switchable in UI/TUI/CLI (`--lang`).

## Quick Start

Choose **Full** (CLI + TUI + Daemon + App Icon + Menu/Top Bar Widget + 1-click Web Frontend) or **Terminal only** during install:

```bash
# Linux / macOS (interactive prompt, or pass --profile full|terminal)
./scripts/install.sh
./scripts/install.sh --profile full --enable-mcp

# Windows (PowerShell)
.\scripts\install.ps1 -Profile full -EnableMcp

# Direct CLI commands
skill-meister tui              # interactive terminal UI
skill-meister open             # open remote VPS Web UI (or local server)
skill-meister status --json    # compact live usage snapshot for bar widgets
```

See [README.pt-BR.md](README.pt-BR.md) and [docs/DEPLOY.md](docs/DEPLOY.md).

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE).
