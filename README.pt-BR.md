# Skill Meister by Alcure

Catálogo multiplataforma (Linux, macOS, Windows) em binário único Rust com sincronização bidirecional (VPS ↔ máquinas), monitor de uso passivo de 0 tokens, Web UI embutida com editor Markdown/YAML, TUI (Ratatui) e servidor MCP opcional para skills, regras, agentes, hooks, extensões, comandos e plugins de agentes de IA.

## Destaques

- **Zero skills privadas no repositório público**: apenas o código, documentação, templates de deploy e 1 skill bootstrap obrigatória (`skill-meister`) vão ao GitHub. Suas skills ficam em um Vault privado fora do repo (`~/.local/share/skill-meister/vault`).
- **10 harnesses**: `omp`, `codex`, `claude`, `grok`, `cursor`, `mcode`, `hermes`, `pi`, `opencode` e `antigravity` (incluindo ambas as raízes `~/.gemini/config/skills` e `~/.gemini/antigravity-cli/skills`).
- **Monitoramento passivo (0 tokens)**: hooks nativos gravam só metadados em spool local (`0600`, zero rede no caminho crítico) e drenam em lote para a VPS, com `project_hash` SHA-256 por padrão.
- **Controle de peso no prompt**: estima tokens de catálogo por skill/harness e permite mover skills ociosas para `on_demand` (carregadas sob demanda via CLI ou MCP `skill_read`).
- **Web UI e editor embutidos (sem Node/npm)**: edite bundles completos com preview ao vivo, histórico Git interno, rollback, importação do GitHub e resolução de conflitos/drift.
- **Bilíngue (PT-BR / EN)**: detectado pelo idioma do sistema ou `Accept-Language`, ajustável com `--lang`.

## Uso rápido

```bash
cargo build --release --bin skill-meister
./target/release/skill-meister init
./target/release/skill-meister apply --dry-run
./target/release/skill-meister hooks install --dry-run
./target/release/skill-meister tui
```

Veja também [docs/DEPLOY.md](docs/DEPLOY.md).

## Licença

Dupla licença: [MIT](LICENSE-MIT) ou [Apache-2.0](LICENSE-APACHE).
