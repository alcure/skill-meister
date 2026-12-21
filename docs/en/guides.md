# Guides

[← Architecture](architecture.md) · [Português (Brasil)](../pt-BR/guides.md) · [Reference →](reference.md)

Task-oriented guides for day-to-day use. For exact flags and endpoints, see [Reference](reference.md).

---

## 1. Import Skills from GitHub (and Track Updates)

Skill Meister ships with zero private skills. Add external repositories via CLI, Web UI (`/import`), or MCP (`skill_import_github`):

```bash
# Import a GitHub repo into a named collection
skill-meister import github owner/repo --collection tooling --visibility private

# Or pass a full URL
skill-meister import github https://github.com/owner/repo --collection community

# Check all imported external skills for upstream commits
skill-meister check-updates
```

After importing, run `skill-meister apply` (or `skill-meister sync --apply`) to materialize into your harnesses. Review the dry-run first with `skill-meister apply --dry-run`.

---

## 2. Optimize Your Prompt Token Budget with Advisor

Every `native` skill injects its metadata into the agent's prompt catalog on every turn. Skills marked `on_demand` stay searchable and readable via `skill-meister read <slug>` or MCP `skill_read`, costing zero baseline prompt tokens.

```bash
# Inspect usage, cold skills, and per-harness token budgets
skill-meister usage --cold-days 30

# View cleanup recommendations (idle, never used, high rework/revert rate)
skill-meister advisor --cold-days 30

# Move all never-used native skills to on_demand in one step
skill-meister advisor --apply-on-demand

# Toggle a single skill manually
skill-meister set-delivery my-cold-skill on_demand
skill-meister disable old-skill    # keeps it safely in the Vault
skill-meister remove obsolete-skill --reason "replaced"
```

In the Web UI (`/catalog` and `/advisor`), inline actions (`On demand`, `Native`, `Disable`, `Reactivate`, bulk actions) update in place via `fetch` without reloading the page or resetting scroll position, and column headers sort ascending/descending with persisted state.

---

## 3. Organize Skills into Logical Groups

Groups let you enable, disable, or change delivery for whole collections together and reuse them inside project profiles:

```bash
skill-meister group create backend --name "Backend" --members rust-api,sql-tuning
skill-meister group add backend docker-debug
skill-meister group disable backend
skill-meister group enable backend
skill-meister group list
```

Deleting a group (`skill-meister group delete backend`) never deletes the member skills from the Vault.

---

## 4. Configure Per-Project Skill Profiles

Keep domain-specific skills out of your global prompt and load them **only** inside matching repositories:

```bash
skill-meister project create my-app \
  --name "My App" \
  --patterns "**/my-app" \
  --path ~/code/my-app \
  --groups backend \
  --enable extra-skill \
  --disable noisy-skill

# Apply manually (also runs automatically on SessionStart hook!)
skill-meister project apply ~/code/my-app

# Or auto-detect stack from structural filenames only (never reads source files/secrets)
skill-meister project auto ~/code/my-app
skill-meister project auto ~/code/my-app --apply

# Remove Vault-managed links from a workspace (leaves user-committed skills untouched)
skill-meister project clean ~/code/my-app
```

**How materialization works:**
- Links/copies are written into `.claude/skills`, `.agents/skills`, `.cursor/skills`, `.omp/skills`, `.gemini/skills`, and `.opencode/skills`.
- Every managed path is added to `.git/info/exclude` (including Git worktree `.git` files) so `git status` stays completely clean.
- Optional per-repo override: place a `.skill-meister.toml` file inside a repository root to customize profile selection locally.
- Add `--sensitive` on confidential/legal workspaces to hard-block external LLM prompt escalation.

---

## 5. Set Up the Hybrid ACP / HTTP Judge & Curator

The Judge inspects catalog metadata, usage telemetry, and structural signals to produce **reviewable optimization plans** (`pending_review`) — nothing changes silently unless you apply it. You can also **pin global groups or skills** so neither Curator nor Advisor ever disables or demotes them.

### Option A: Local ACP Harness (default, uses your existing harness auth)

Defaults to `acp` backend using `omp` with `--mode=acp --no-tools --no-session` (never passes `--model` on the CLI; switches models via ACP `session/set_config_option`). For other harnesses (`opencode`, `mcode`), defaults to `<harness> acp`.

```bash
skill-meister judge set --backend acp --acp-harness omp
skill-meister judge set --model <primary-model> --fallback-models <model-b>,<model-c>
skill-meister judge set --pin-groups core,always-global --pin-skills skill-meister
skill-meister judge models
```

### Option B: OpenAI-Compatible HTTP Endpoint

Works with OpenRouter (default base URL `https://openrouter.ai/api/v1`) or any compatible endpoint:

```bash
skill-meister judge set --backend http --http-base-url https://openrouter.ai/api/v1 --model <model>
printf '%s' '<API_KEY>' | skill-meister judge set-key --stdin
skill-meister judge models
```

The key is stored in an owner-only `0600` file inside `data_dir` and never exposed in API responses or logs.

### Run, Review, Apply, or Roll Back a Plan

```bash
skill-meister curate              # generates a pending_review plan
skill-meister judge plans         # list recent plans
skill-meister judge apply <plan-id> --actions 0,2,3
```

You can also trigger `curate` and model discovery from the Web UI (`/judge`): the VPS queues a `judge_job`, your local daemon picks it up within 10 seconds, executes ACP locally, and posts the resulting plan back to the VPS for review, selective apply, dismiss, or Git rollback.

---

## 6. Prompt-Time Skill Routing (`fast_only` vs `hybrid` vs `off`)

When passive hooks (`UserPromptSubmit` / `beforeSubmitPrompt`) are installed, Skill Meister can suggest up to `max_prompt_suggestions` (default `3`) relevant `on_demand` skills:

- **`fast_only` (default)**: local SQLite FTS5 BM25 ranking (<5 ms, 0 LLM tokens, zero network).
- **`hybrid`**: runs BM25 first and escalates ambiguous prompts (truncated to 400 characters) to the configured ACP/HTTP Judge within `hybrid_timeout_ms` (default `2500`). **Strictly skipped** for any project marked `sensitive = true`.
- **`off`**: disables prompt-time suggestions completely.

```bash
skill-meister judge set --prompt-mode fast_only --max-prompt-suggestions 3
```

---

## 7. Enable Optional MCP Integration

MCP is **opt-in**. Passive telemetry already works without MCP; enable MCP when you want agents to search and load `on_demand` skills directly via `skill_search` / `skill_read`, or manage skills from chat.

```bash
# Direct local stdio server (reads local Vault + SQLite)
skill-meister mcp install --harness claude
skill-meister mcp install --harness omp --dry-run

# Or local stdio bridge forwarding to your remote VPS /mcp with your 0600 auth-token
skill-meister mcp install --harness codex --bridge
```

Supported harnesses: `claude`, `codex`, `grok`, `omp`, `mcode`, `cursor`, `antigravity`, `opencode`, `hermes` (and `pi` reports its TS extension bridge path). Existing MCP server entries in each config file are preserved verbatim.
