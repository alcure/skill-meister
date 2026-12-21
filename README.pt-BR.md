<p align="center">
  <img src="assets/icons/skill-meister-128.png" alt="Skill Meister by Alcure" width="96" height="96" />
</p>

<h1 align="center">Skill Meister by Alcure</h1>

<p align="center">
  <strong>Catálogo multi-harness de skills de IA, sincronização bidirecional entre máquinas, monitor passivo de uso (0 tokens), perfis por projeto, Judge híbrido ACP/HTTP, Web UI embutida, TUI e servidor MCP opcional — em um único binário Rust.</strong>
</p>

<p align="center">
  <a href="README.md">English</a> · <strong>Português (Brasil)</strong>
</p>

<p align="center">
  <a href="docs/pt-BR/install-and-deploy.md">Instalação e Deploy</a> ·
  <a href="docs/pt-BR/architecture.md">Arquitetura e Privacidade</a> ·
  <a href="docs/pt-BR/guides.md">Guias</a> ·
  <a href="docs/pt-BR/reference.md">Referência</a>
</p>

---

## Por que Skill Meister?

Agentes de IA (`claude`, `codex`, `omp`, `cursor`, `opencode`, `grok`, `mcode`, `hermes`, `pi`, `antigravity`) armazenam skills, regras, agentes, hooks e configs MCP em diretórios e formatos diferentes. Com o tempo, as máquinas divergem, skills ociosas incham o orçamento de tokens do prompt em cada turno e fica difícil saber o que realmente é usado.

O **Skill Meister** reúne um único Vault privado sincronizado entre todas as máquinas via VPS própria (ou em modo 100% local), com:

- **Zero skills privadas no repositório público**: apenas código, templates de deploy, ícones, documentação e 1 skill bootstrap obrigatória (`skill-meister`) vão ao GitHub. Suas skills ficam em um Vault privado fora do repositório (`~/.local/share/skill-meister/vault`).
- **10 harnesses suportados**: `omp`, `codex`, `claude`, `grok`, `cursor`, `mcode`, `hermes`, `pi`, `opencode` e `antigravity` (incluindo `~/.gemini/config/skills` e `~/.gemini/antigravity-cli/skills`).
- **Telemetria passiva de 0 tokens**: hooks nativos gravam só metadados em spool local (`0600`, zero rede no caminho crítico) e drenam em lote para a VPS. Diretórios de projeto são protegidos por SHA-256 (`project_hash`); o texto do prompt nunca é registrado em log.
- **Orçamento de tokens e Advisor**: estima tokens de catálogo por skill e harness, identifica skills ociosas ou com alto retrabalho e permite movê-las para `on_demand` (carregadas via CLI ou MCP `skill_read`).
- **Grupos e perfis por projeto**: organize skills em grupos lógicos, associe perfis a repositórios por glob ou hash de caminho (com override `.skill-meister.toml`) e materialize skills locais ocultas via `.git/info/exclude` (incluindo Git worktrees).
- **Judge híbrido ACP/HTTP e roteador rápido de prompt**: execute curadoria de catálogo por harness ACP local (`omp`, `opencode`, `mcode`) ou qualquer API HTTP compatível com OpenAI (chave em arquivo `0600`), gerando planos revisáveis com rollback Git e proteção de grupos/skills globais fixados. No envio do prompt, `fast_only` (SQLite FTS5 BM25 local, 0 tokens, zero rede) é o padrão; projetos `sensitive = true` nunca saem da máquina.
- **Web UI, TUI e integrações de desktop embutidas**: sem Node/npm — Web UI Axum com editor Markdown/YAML, histórico Git interno, rollback, tabelas ordenáveis por coluna, ações inline sem recarregar a página, botões voltar/avançar e cookie persistente "Manter conectado"; TUI Ratatui com editor não-modal estilo desktop; widget de barra superior para Omarchy, app de menu bar/Dock no macOS, `.desktop` no Linux e tray no Windows.
- **Servidor MCP opcional (8 ferramentas)**: modo stdio (`skill-meister mcp`), HTTP Streamable (`/mcp`) ou ponte local autenticada (`mcp-bridge`), instalados preservando os arquivos originais dos harnesses.
- **Bilíngue PT-BR / EN**: detectado automaticamente pelo sistema ou `Accept-Language`, alternável na CLI (`--lang`), TUI e Web UI.

## Início rápido

Durante a instalação você escolhe entre **Completa** (CLI + TUI + Daemon + Hooks + Ícone + Widget de barra/menu + acesso rápido à Web UI) ou **Somente terminal** (CLI + TUI + Daemon + Hooks):

```bash
# Linux / macOS (menu interativo, ou passe --profile full|terminal)
./scripts/install.sh
./scripts/install.sh --profile full --enable-mcp

# Windows (PowerShell)
.\scripts\install.ps1 -Profile full -EnableMcp
```

Inicialize localmente ou conecte à sua VPS própria (detalhes em [Instalação e Deploy](docs/pt-BR/install-and-deploy.md)):

```bash
# Modo local
skill-meister init
skill-meister apply --dry-run
skill-meister hooks install

# Ou conectado à VPS (salve o token em ~/.local/share/skill-meister/auth-token, chmod 600)
skill-meister init --server-url https://<sua-vps>.ts.net:8445 --machine-name <nome>
skill-meister sync --apply
skill-meister hooks install
skill-meister service install
```

Abra qualquer interface:

```bash
skill-meister tui              # interface interativa de terminal + editor embutido
skill-meister open             # abre a Web UI (VPS ou servidor local)
skill-meister status --json    # resumo compacto ao vivo para barras e menus
```

## Documentação

| Seção | Português (Brasil) | English |
| --- | --- | --- |
| **Instalação e Deploy** (CLI/TUI/Completa, Docker VPS, Tailscale, autostart, menus) | [docs/pt-BR/install-and-deploy.md](docs/pt-BR/install-and-deploy.md) | [docs/en/install-and-deploy.md](docs/en/install-and-deploy.md) |
| **Arquitetura e Privacidade** (workspace de 10 crates, Vault/SQLite/spool, sync, segurança) | [docs/pt-BR/architecture.md](docs/pt-BR/architecture.md) | [docs/en/architecture.md](docs/en/architecture.md) |
| **Guias** (importar do GitHub, Advisor, Grupos, Projetos, Judge, Prompt Router, MCP) | [docs/pt-BR/guides.md](docs/pt-BR/guides.md) | [docs/en/guides.md](docs/en/guides.md) |
| **Referência** (CLI, atalhos da TUI, rotas Web, API REST, ferramentas MCP, config) | [docs/pt-BR/reference.md](docs/pt-BR/reference.md) | [docs/en/reference.md](docs/en/reference.md) |

## Requisitos

- **Compilação**: Rust `1.95+` (edition `2024`, `#![forbid(unsafe_code)]`). Usa `rustls` (`ring`), `libgit2` vendored e SQLite embutido — sem exigir headers de OpenSSL ou SQLite do sistema.
- **App de menu bar do macOS** (apenas perfil completo): Xcode Command Line Tools (`swiftc`).
- **Deploy na VPS**: Docker + Docker Compose (opcionalmente Tailscale Serve para HTTPS restrito à tailnet).

## Checagens de desenvolvimento

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --no-deps -- -D warnings
cargo test --workspace
```

## Licença

Licença dupla: [MIT](LICENSE-MIT) ou [Apache-2.0](LICENSE-APACHE), à sua escolha.
