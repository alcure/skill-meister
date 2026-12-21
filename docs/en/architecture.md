# Architecture & Privacy

[← README](../../README.md) · [Português (Brasil)](../pt-BR/architecture.md) · [Guides →](guides.md)

Skill Meister is a 10-crate Rust workspace (`edition = "2024"`, `rust-version = "1.95"`, `#![forbid(unsafe_code)]`, `missing_docs = "warn"`).

---

## 1. Workspace Overview

```mermaid
flowchart LR
    CLI["sm-cli<br/>(single binary)"]
    TUI["sm-tui<br/>(Ratatui + editor)"]
    WEB["sm-web<br/>(Axum SSR + REST)"]
    MCP["sm-mcp<br/>(8 tools + installer)"]
    SYNC["sm-sync<br/>(bidirectional + daemon)"]
    JUDGE["sm-judge<br/>(ACP / HTTP + BM25)"]
    HARN["sm-harnesses<br/>(10 roots, hooks, project)"]
    STORE["sm-store<br/>(SQLite + FTS5)"]
    VAULT["sm-vault<br/>(Git-backed bundles)"]
    CORE["sm-core<br/>(models, config, i18n)"]

    CLI --> TUI & WEB & MCP & SYNC & JUDGE & HARN & STORE & VAULT & CORE
    TUI --> VAULT & STORE & SYNC & CORE
    WEB --> VAULT & STORE & SYNC & JUDGE & MCP & CORE
    MCP --> VAULT & STORE & HARN & CORE
    SYNC --> VAULT & STORE & HARN & CORE
    JUDGE --> VAULT & STORE & CORE
    HARN --> VAULT & STORE & CORE
    STORE --> VAULT & CORE
    VAULT --> CORE
```

| Crate | Responsibility |
| --- | --- |
| `sm-core` | Domain types (`ArtifactMeta`, `ProjectProfile`, `JudgeConfig`, `HarnessId`, `OutcomeRecord`, `ExperimentRecord`), YAML frontmatter parser, token estimator, config loader, EN/PT-BR Fluent i18n, and built-in bootstrap skill. |
| `sm-vault` | Out-of-repo private Vault backed by vendored `libgit2` (`git2`), bundle read/write, tar.gz sync bundles, GitHub repo importer, upstream commit checker, and optional read-only `OMP-Skills` importer. |
| `sm-store` | Bundled SQLite index (`skill-meister.db`) with FTS5 full-text search (used by catalog search and BM25 prompt routing), usage/outcome/experiment tables, conflicts, drift, API tokens, `judge_jobs`, and `judge_plans`. |
| `sm-harnesses` | Harness path registry (10 harnesses), apply/materialize planner, drift scanner, non-destructive hook installer, `0600` atomic spool writer, transcript backfill, and per-project materialization with `.git/info/exclude`. |
| `sm-judge` | Hybrid Curator & Judge engine: ACP JSON-RPC stdio client (`omp`, `opencode`, `mcode`), OpenAI-compatible HTTP client with `0600` API key file, structural-only project detector, plan applier with Git rollback, and 2-layer prompt router. |
| `sm-sync` | Bidirectional manifest/push/pull sync client & server helpers (byte-bounded batches, 64 MiB HTTP body limit, metadata-only revision propagation, soft-delete tombstones), spool drainer, and OS service installer. |
| `sm-mcp` | Lean stateless JSON-RPC 2.0 MCP server (8 tools) plus format-preserving config installers for JSON, TOML, OpenCode JSON, and Hermes YAML. |
| `sm-web` | Embedded Axum HTTP server (`include_str!` CSS/JS, `include_bytes!` icon — zero Node/npm), SSR pages, REST API v1, in-place `fetch` action handlers, sortable tables, remember-me cookie auth, and optional `/mcp`. |
| `sm-tui` | Ratatui terminal UI with 6 tabs, live executive report strip, modals, and a non-modal common-editor-style buffer (`editor.rs`). |
| `sm-cli` | Single binary entrypoint (`skill-meister`, symlinked as `sm`) wiring all subcommands, hot-path `hook` receiver, `daemon` loop, `mcp-bridge`, and `open` launcher. |

---

## 2. Three Storage Layers (All Outside the Public Repo)

On each machine, data lives in OS-standard paths (default Linux paths shown; macOS/Windows use `dirs` equivalents):

| Path | Contents |
| --- | --- |
| `~/.config/skill-meister/config.toml` | Machine ID, friendly name, language, sync URL, polling intervals, privacy flags, server bind address. |
| `~/.local/share/skill-meister/vault/` | **Source of truth**: artifact bundles (`SKILL.md`, rules, agents, scripts, references), `vault.toml` (groups, project profiles, Judge config), and internal Git history. |
| `~/.local/share/skill-meister/skill-meister.db` | Reindexable SQLite + FTS5 catalog, usage events, outcomes, experiments, conflicts, drift, hashed API tokens, `judge_jobs`, and `judge_plans`. |
| `~/.local/share/skill-meister/spool/` | Local `0600` atomic drop files written by passive hooks and drained in batches by the daemon or `sync`. |
| `~/.local/share/skill-meister/auth-token` | Owner-only (`0600`) bearer token for remote sync and `mcp-bridge`. |

---

## 3. Passive Telemetry & Privacy Model

Skill Meister is designed so **usage tracking costs zero LLM tokens** and **never exfiltrates prompt contents or secrets**:

1. **Zero network on the hot path**: `skill-meister hook --harness <h> --event <e>` reads hook JSON from stdin, extracts only metadata (skill slug, harness, timestamp, hashed working directory), writes an atomic `0600` file to `spool/`, and exits immediately.
2. **Hashed project paths by default**: `privacy.hash_project_paths = true` stores only a truncated SHA-256 hash (`project_hash`).
3. **Zero prompt logging**: even when the prompt router runs on `UserPromptSubmit` / `beforeSubmitPrompt`, the prompt text is evaluated in memory and never written to SQLite, logs, or the spool.
4. **Confidential workspace isolation (`sensitive = true`)**: any project profile marked `sensitive = true` (or auto-flagged as likely sensitive) is strictly blocked from external LLM prompt escalation — it always stays on local SQLite FTS5 BM25.
5. **Hashed tokens & owner-only secrets**: API bearer tokens are hashed before storage in SQLite. HTTP Judge API keys live in an owner-only `0600` file inside `data_dir` and are never returned by API endpoints or printed in logs.
6. **Non-destructive harness integration**: hook and MCP installers preserve unrelated entries (such as existing memory or policy hooks) verbatim. Unmanaged user skills inside repositories are never overwritten or removed by project materialization.
7. **Web security headers**: every HTML response sets `Content-Security-Policy: default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; frame-ancestors 'none'`, `X-Frame-Options: DENY`, `Cache-Control: private, no-store`, and rejects cross-site mutations (`sec-fetch-site: cross-site`).

---

## 4. Bidirectional Sync & Conflict Handling

The daemon runs background loops configured in `config.toml`:
- **Spool drain** (default `15s`): moves hook events from `spool/` into SQLite and pushes batches to the VPS.
- **Catalog sync** (default `60s`): compares manifests (`content_hash` + `revision`, including metadata-only updates such as `delivery` and `enabled`, plus soft-delete tombstones for artifacts and project profiles).
- **Judge job worker** (`10s` tick): claims pending `judge_jobs` queued from the VPS Web UI when running an ACP Judge on your local machine.
- **Drift audit** (default `300s`): checks whether managed links/copies in harness roots diverged from the Vault.
- **Upstream check** (default `21600s` / 6h): checks GitHub/Git upstream commits for imported external skills.

If both local and remote sides modified the same artifact concurrently, Skill Meister creates a **conflict record** instead of silently overwriting either version. Resolve conflicts in the Web UI (`/conflicts`), TUI (`5 Conflicts`), or CLI (`skill-meister conflicts resolve`).

---

## 5. Multi-Harness Support

Skill Meister manages artifacts across 10 harnesses:

- `omp` (Oh My Pi)
- `codex` (OpenAI Codex CLI — `~/.agents/skills`)
- `claude` (Anthropic Claude Code — `~/.claude/skills`)
- `grok` (xAI Grok Build CLI — `~/.grok/skills`)
- `cursor` (Cursor IDE / Agent CLI — `~/.cursor/skills`)
- `mcode` (MiniMax Code — `~/.minimax/skills`)
- `hermes` (Nous Hermes Agent — `~/.hermes/skills`)
- `pi` (Pi Coding Agent — `~/.pi/agent/skills`)
- `opencode` (OpenCode — `~/.config/opencode/skills`)
- `antigravity` (Google Antigravity — `~/.gemini/config/skills` and `~/.gemini/antigravity-cli/skills`)
