//! Mandatory compact bootstrap skill embedded in the Skill Meister binary.

/// Slug of the single built-in bootstrap skill.
pub const BUILTIN_SKILL_NAME: &str = "skill-meister";

/// Compact `SKILL.md` (~380 tokens) teaching agents how to fetch on-demand skills and manage the catalog.
pub const BUILTIN_SKILL_MD: &str = r#"---
name: skill-meister
description: Search, load on-demand skills, check token budgets, inspect usage/drift, or edit artifacts managed by Skill Meister across all harnesses and machines. Use when a task needs a skill not currently loaded natively, or when the user asks to manage, import, or audit skills.
license: MIT OR Apache-2.0
---

# Skill Meister

Skill Meister manages skills, rules, agents, hooks, extensions, commands, and plugins across machines and harnesses from one private Vault. Usage tracking is passive (0 tokens via hooks/spool) — never call MCP or CLI merely to log that you read a skill.

## On-Demand Skills & Catalog CLI

- Search vault (skills, rules, agents, on-demand included): `skill-meister list --query "<terms>"`
- Read an on-demand skill without bloating the prompt catalog: `skill-meister read <slug>`
- Check usage, cold skills, and per-harness token budget: `skill-meister usage --cold-days 30`
- Check drift across harnesses: `skill-meister doctor`
- Sync with remote VPS server: `skill-meister sync`
- Import an external GitHub skill repo: `skill-meister import github <owner/repo|url>`
- Record optional outcome telemetry (metadata only, never prompt text):
  `skill-meister outcome --skill <slug> --harness <harness> --result <aceito|retrabalho|revertido|abandonado|bloqueado> [--rounds <n>]`

## Optional MCP Tools

If the user enabled the optional `skill-meister` MCP server, prefer:
- `skill_search` to discover relevant native or on-demand artifacts
- `skill_read` to fetch an on-demand skill's `SKILL.md` or bundled file
- `skill_save` / `skill_import_github` / `skill_set_delivery` to update the Vault
- `skill_usage_report` / `skill_drift_status` / `skill_outcome_record` for monitoring

## Privacy Rules

Never paste credentials, tokens, client names, or raw prompt contents into outcome check fields or git-committed files. Private skills live outside the public Skill Meister repository in the local Vault.
"#;
