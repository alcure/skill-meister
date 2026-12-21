# Arquitetura e Privacidade

[← README](../../README.pt-BR.md) · [English](../en/architecture.md) · [Guias →](guides.md)

O Skill Meister é um workspace Rust com 10 crates (`edition = "2024"`, `rust-version = "1.95"`, `#![forbid(unsafe_code)]`, `missing_docs = "warn"`).

---

## 1. Visão geral do workspace

```mermaid
flowchart LR
    CLI["sm-cli<br/>(binário único)"]
    TUI["sm-tui<br/>(Ratatui + editor)"]
    WEB["sm-web<br/>(Axum SSR + REST)"]
    MCP["sm-mcp<br/>(8 tools + installer)"]
    SYNC["sm-sync<br/>(bidirecional + daemon)"]
    JUDGE["sm-judge<br/>(ACP / HTTP + BM25)"]
    HARN["sm-harnesses<br/>(10 raízes, hooks, projeto)"]
    STORE["sm-store<br/>(SQLite + FTS5)"]
    VAULT["sm-vault<br/>(bundles com Git)"]
    CORE["sm-core<br/>(modelos, config, i18n)"]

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

| Crate | Responsabilidade |
| --- | --- |
| `sm-core` | Tipos de domínio (`ArtifactMeta`, `ProjectProfile`, `JudgeConfig`, `HarnessId`, `OutcomeRecord`, `ExperimentRecord`), parser de frontmatter YAML, estimador de tokens, config, i18n EN/PT-BR (Fluent) e skill bootstrap embutida. |
| `sm-vault` | Vault privado fora do repo usando `libgit2` vendored (`git2`), leitura/escrita de bundles, empacotamento tar.gz para sync, importador GitHub, checagem de commits upstream e importador opcional somente leitura de `OMP-Skills`. |
| `sm-store` | Índice SQLite embutido (`skill-meister.db`) com busca FTS5 (usada no catálogo e no roteador BM25 de prompts), tabelas de uso/desfechos/experimentos, conflitos, drift, tokens de API, `judge_jobs` e `judge_plans`. |
| `sm-harnesses` | Registro de caminhos dos 10 harnesses, planejador de `apply`, scanner de drift, instalador não-destrutivo de hooks, spool atômico `0600`, backfill de transcrições e materialização por projeto com `.git/info/exclude`. |
| `sm-judge` | Motor híbrido Curator & Judge: cliente stdio ACP JSON-RPC (`omp`, `opencode`, `mcode`), cliente HTTP compatível com OpenAI (chave em arquivo `0600`), detector estrutural de projetos, aplicador de planos com rollback Git e roteador de prompt em 2 camadas. |
| `sm-sync` | Sincronização bidirecional manifest/push/pull (lotes limitados em bytes, limite HTTP de 64 MiB, propagação de revisões só de metadados e tombstones de exclusão lógica), dreno do spool e instalador de serviço do SO. |
| `sm-mcp` | Servidor MCP JSON-RPC 2.0 enxuto e stateless (8 ferramentas) + instaladores que preservam o formato original em JSON, TOML, OpenCode JSON e Hermes YAML. |
| `sm-web` | Servidor HTTP Axum embutido (CSS/JS via `include_str!` e ícone via `include_bytes!` — zero Node/npm), páginas SSR, API REST v1, ações inline via `fetch`, tabelas ordenáveis, autenticação por cookie persistente e `/mcp` opcional. |
| `sm-tui` | Interface de terminal Ratatui com 6 abas, faixa executiva de status, modais e editor não-modal estilo editor comum (`editor.rs`). |
| `sm-cli` | Ponto de entrada único (`skill-meister`, symlink `sm`) ligando todos os subcomandos, receptor rápido `hook`, loop `daemon`, `mcp-bridge` e comando `open`. |

---

## 2. Três camadas de armazenamento (fora do repositório público)

Em cada máquina, os dados ficam nos diretórios padrão do sistema (abaixo, padrão Linux; macOS/Windows usam equivalentes via `dirs`):

| Caminho | Conteúdo |
| --- | --- |
| `~/.config/skill-meister/config.toml` | ID da máquina, nome amigável, idioma, URL de sync, intervalos do daemon, opções de privacidade e bind do servidor. |
| `~/.local/share/skill-meister/vault/` | **Fonte de verdade**: bundles de artefatos (`SKILL.md`, regras, agentes, scripts, referências), `vault.toml` (grupos, perfis de projeto, config do Judge) e histórico Git interno. |
| `~/.local/share/skill-meister/skill-meister.db` | Índice SQLite + FTS5 reindexável, eventos de uso, desfechos, experimentos, conflitos, drift, tokens de API com hash, `judge_jobs` e `judge_plans`. |
| `~/.local/share/skill-meister/spool/` | Arquivos locais atômicos `0600` gravados pelos hooks passivos e drenados em lote pelo daemon ou `sync`. |
| `~/.local/share/skill-meister/auth-token` | Token Bearer restrito ao dono (`0600`) para sync remoto e `mcp-bridge`. |

---

## 3. Telemetria passiva e modelo de privacidade

O Skill Meister foi projetado para que **monitorar uso custe zero tokens de LLM** e **nunca vaze conteúdo de prompts ou segredos**:

1. **Zero rede no caminho crítico**: `skill-meister hook --harness <h> --event <e>` lê o JSON do hook via stdin, extrai só metadados (slug da skill, harness, timestamp, diretório com hash), grava um arquivo atômico `0600` em `spool/` e sai imediatamente.
2. **Caminhos de projeto com hash por padrão**: `privacy.hash_project_paths = true` armazena apenas um hash SHA-256 truncado (`project_hash`).
3. **Zero log de prompts**: mesmo quando o roteador de prompt roda em `UserPromptSubmit` / `beforeSubmitPrompt`, o texto é avaliado apenas em memória e nunca gravado no SQLite, em logs ou no spool.
4. **Isolamento de projetos sensíveis (`sensitive = true`)**: qualquer perfil marcado como `sensitive = true` (ou sinalizado automaticamente como possivelmente sensível) é bloqueado de escalar prompts para LLM externa — fica estritamente no SQLite FTS5 BM25 local.
5. **Tokens com hash e segredos `0600`**: tokens de API são armazenados como hash no SQLite. Chaves de API do Judge HTTP ficam em arquivo `0600` dentro de `data_dir` e nunca retornam pela API nem aparecem em logs.
6. **Integração não-destrutiva nos harnesses**: instaladores de hooks e MCP preservam entradas existentes (como memória ou hooks de política). Skills criadas pelo usuário em repositórios nunca são sobrescritas ou removidas na materialização por projeto.
7. **Headers de segurança na Web UI**: toda resposta HTML aplica `Content-Security-Policy: default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; frame-ancestors 'none'`, `X-Frame-Options: DENY`, `Cache-Control: private, no-store` e rejeita mutações cross-site (`sec-fetch-site: cross-site`).

---

## 4. Sincronização bidirecional e conflitos

O daemon executa loops em segundo plano configuráveis no `config.toml`:
- **Dreno do spool** (padrão `15s`): move eventos de `spool/` para o SQLite e envia em lotes para a VPS.
- **Sync de catálogo** (padrão `60s`): compara manifests (`content_hash` + `revision`, incluindo alterações só de metadados como `delivery` e `enabled`, além de tombstones de exclusão lógica para artefatos e perfis de projeto).
- **Worker de jobs do Judge** (ciclo de `10s`): coleta `judge_jobs` enfileirados pela Web UI da VPS quando o Judge ACP roda na sua máquina local.
- **Auditoria de drift** (padrão `300s`): detecta links/cópias divergentes nos diretórios dos harnesses.
- **Checagem upstream** (padrão `21600s` / 6h): verifica novos commits no GitHub/Git das skills externas importadas.

Se os dois lados alterarem o mesmo artefato ao mesmo tempo, o Skill Meister registra um **conflito** em vez de sobrescrever em silêncio. Resolva em `/conflicts` na Web UI, na aba `5 Conflitos` da TUI ou via `skill-meister conflicts resolve`.

---

## 5. Harnesses suportados

O Skill Meister gerencia artefatos em 10 harnesses:

- `omp` (Oh My Pi)
- `codex` (OpenAI Codex CLI — `~/.agents/skills`)
- `claude` (Anthropic Claude Code — `~/.claude/skills`)
- `grok` (xAI Grok Build CLI — `~/.grok/skills`)
- `cursor` (Cursor IDE / Agent CLI — `~/.cursor/skills`)
- `mcode` (MiniMax Code — `~/.minimax/skills`)
- `hermes` (Nous Hermes Agent — `~/.hermes/skills`)
- `pi` (Pi Coding Agent — `~/.pi/agent/skills`)
- `opencode` (OpenCode — `~/.config/opencode/skills`)
- `antigravity` (Google Antigravity — `~/.gemini/config/skills` e `~/.gemini/antigravity-cli/skills`)
