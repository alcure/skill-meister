# Referência

[← Guias](guides.md) · [English](../en/reference.md)

Referência completa de comandos CLI, atalhos da TUI, rotas da Web UI, API REST v1, ferramentas MCP e arquivos de configuração.

---

## 1. Comandos CLI

Flags globais (disponíveis em todo subcomando):
- `--config <caminho>`: sobrescreve o caminho do `config.toml`.
- `--lang <en|pt-BR>`: sobrescreve o idioma de saída.
- `--json`: emite JSON estruturado quando suportado.

### Setup, Sync e Serviço
| Comando | Descrição |
| --- | --- |
| `init [--server-url <url>] [--machine-name <nome>]` | Inicializa config, Vault privado, índice SQLite e a skill bootstrap `skill-meister`. |
| `serve [--bind <addr>] [--enable-mcp]` | Executa o servidor HTTP embutido (Web UI + API REST v1 + `/mcp` HTTP Streamable opcional). |
| `daemon` | Loop em segundo plano (dreno de spool, sync, jobs do Judge, auditoria de drift, checagem upstream). |
| `sync [--apply]` | Drena eventos do spool e executa um ciclo bidirecional de sync (opcionalmente reaplica links nos harnesses). |
| `apply [--dry-run] [--harnesses <lista>] [--agent-dir <caminho>]` | Materializa artefatos do Vault nas raízes dos harnesses detectados. |
| `doctor` | Audita raízes dos harnesses, drift, saúde do Vault, backlog do spool e status do serviço. |
| `service <install\|status\|uninstall>` | Gerencia o serviço do daemon no SO (`systemd --user`, `launchd`, Windows). |
| `machines` | Lista as máquinas conectadas registradas no servidor/store. |
| `status [--local-only]` | Emite snapshot compacto ao vivo para widgets de barra, menu bar e tray. |
| `open [--path <rota>] [--webapp] [--local]` | Abre a Web UI (VPS remota se configurada, ou servidor local). |
| `completions <shell>` | Gera autocompletar para o shell (`bash`, `zsh`, `fish`, `powershell`, etc.). |

### Catálogo, Entrega e Advisor
| Comando | Descrição |
| --- | --- |
| `import omp-skills <caminho>` | Importa um checkout de `OMP-Skills` em modo somente leitura para o Vault privado. |
| `import github <url> [--collection <c>] [--visibility <v>]` | Importa skill(s) de `owner/repo` ou URL do GitHub. |
| `list [-q\|--query <q>] [--kind <k>] [--delivery <modo>]` | Busca e lista artefatos do Vault. |
| `read <id> [--kind <k>] [--file <SKILL.md>]` | Imprime um arquivo do artefato para carregamento sob demanda. |
| `edit <id> [--kind <k>] [--file <SKILL.md>]` | Abre o arquivo no `$EDITOR`, faz commit no Git do Vault e reindexa. |
| `set-delivery <id> <native\|on_demand>` | Alterna o modo de entrega para economizar tokens no prompt. |
| `enable <id> [--kind <k>]` | Ativa um artefato nos harnesses alvo. |
| `disable <id> [--kind <k>]` | Desativa um artefato mantendo-o seguro no Vault. |
| `remove <id> [--kind <k>] [--reason <texto>]` | Remove um artefato gravando tombstone de sincronização. |
| `advisor [--cold-days <30>] [--apply-on-demand]` | Mostra recomendações de limpeza ou move skills nativas nunca usadas para sob demanda. |
| `check-updates` | Checa novos commits upstream para todas as skills externas importadas do GitHub/Git. |

### Grupos, Projetos e Judge
| Comando | Descrição |
| --- | --- |
| `group <list\|create\|delete\|enable\|disable\|add\|remove>` | Gerencia grupos lógicos de skills. |
| `project list` | Lista todos os perfis de projeto configurados. |
| `project create <id> [--name] [--description] [--patterns] [--path] [--groups] [--enable] [--disable] [--sensitive]` | Cria ou atualiza um perfil de projeto. |
| `project apply [caminho] [--profile <id>]` | Materializa o perfil correspondente no workspace (oculto via `.git/info/exclude`). |
| `project auto [caminho] [--apply]` | Detecta stack apenas por nomes estruturais de arquivos e propõe (ou aplica) perfil. |
| `project clean [caminho]` | Remove links gerenciados do workspace e o bloco em `.git/info/exclude`. |
| `project delete <id>` | Exclui logicamente um perfil de projeto para propagar no sync. |
| `curate [--apply]` | Executa o Curator híbrido para gerar plano revisável (ou aplicar direto, protegendo globais fixados). |
| `judge config` | Mostra a configuração do Judge e o status da chave de API. |
| `judge set [--backend] [--acp-harness] [--acp-args] [--http-base-url] [--model] [--fallback-models] [--prompt-mode] [--max-prompt-suggestions] [--hybrid-timeout-ms] [--auto-detect-projects] [--allow-description-edits] [--pin-groups] [--pin-skills]` | Atualiza a configuração do Judge no `vault.toml`. |
| `judge set-key --stdin` | Salva a chave da API HTTP do Judge em arquivo `0600`. |
| `judge models` | Descobre modelos disponíveis no harness ACP ou endpoint HTTP configurado. |
| `judge plans` | Lista os planos recentes do Judge. |
| `judge apply <plan-id> [--actions 0,2,3]` | Aplica ações selecionadas (ou pré-selecionadas) de um plano. |

### Telemetria, Conflitos, Hooks, Tokens e MCP
| Comando | Descrição |
| --- | --- |
| `usage [--cold-days <30>]` | Mostra estatísticas de uso, skills ociosas e orçamento de tokens por harness. |
| `outcome --skill <s> --harness <h> --result <aceito\|retrabalho\|revertido\|abandonado\|bloqueado> [--rounds] [--check] [--duration-s] [--model-family]` | Registra telemetria de desfecho (somente metadados). |
| `experiment --id <id> [--metric] [--threshold] [--deadline] [--verdict] [--date]` | Declara ou encerra um experimento. |
| `backfill [--reset]` | Lê transcrições locais em modo somente leitura e importa JSONL legado do `telemetria.py`. |
| `conflicts list` / `conflicts resolve <id> --resolution <keep_local\|accept_remote\|import\|dismiss>` | Lista ou resolve conflitos de sync e drift. |
| `hooks install [--dry-run]` | Instala hooks passivos não-destrutivos nos harnesses detectados. |
| `hook --harness <h> --event <e>` | Receptor interno rápido de hook (lê JSON stdin, grava spool `0600`, zero rede). |
| `token create <label> [--role <client\|admin>]` / `token list` / `token revoke <id-ou-label>` | Gerencia tokens de API revogáveis com hash. |
| `mcp` | Executa servidor MCP stdio JSON-RPC 2.0 opcional (8 ferramentas). |
| `mcp install --harness <h> [--bridge] [--dry-run]` | Instala configuração MCP no harness preservando os demais servidores. |
| `mcp-bridge` | Ponte stdio local que encaminha chamadas JSON-RPC para `/mcp` na VPS usando `auth-token` `0600`. |
| `tui` | Abre a interface interativa de terminal (Ratatui). |

---

## 2. Abas e atalhos da TUI

### Abas
`1` Painel · `2` Skills · `3` Advisor · `4` Grupos · `5` Conflitos · `6` Máquinas

### Teclas globais
- `Tab` / `→` / `l` (exceto em Conflitos) e `Shift-Tab` / `←`: alterna abas.
- `1`–`6`: salta direto para a aba.
- `s`: sincroniza com o servidor remoto.
- `a`: aplica o Vault nos harnesses.
- `?` / `F1`: abre ajuda.
- `q`: sair.

### Aba Skills (`2`) e aba Advisor (`3`)
- `j` / `↓`, `k` / `↑`: move a seleção.
- `/`: filtro de busca (`Skills`) · `f`: alterna filtro de status · `o`: alterna ordenação.
- `Space`: ativa/desativa (`Skills`) ou desativa (`Advisor`).
- `d`: alterna `native` ↔ `on_demand` (`Skills`) ou move para `on_demand` (`Advisor`).
- `B`: move em lote todas as skills nativas nunca usadas para `on_demand` (`Advisor`).
- `Enter` / `e`: abre o editor não-modal embutido (`Skills`).
- `E`: abre no `$EDITOR` externo (`Skills`).
- `g`: adiciona a skill a um grupo (`Skills`).
- `x`: remove o artefato (com modal de confirmação).

### Atalhos do editor não-modal embutido
- `Ctrl+S`: salvar no Vault e commitar no Git
- `Ctrl+F`: buscar (`Enter` próxima ocorrência, `Esc` fecha busca)
- `Ctrl+Z` / `Ctrl+Y`: desfazer / refazer (até 100 passos)
- `Ctrl+K`: cortar linha atual · `Ctrl+D`: duplicar linha atual
- `Ctrl+B`: alternar arquivos do bundle
- `Ctrl+E`: abrir no `$EDITOR` externo e recarregar ao voltar
- `Ctrl+Q` / `Esc`: fechar (pergunta se deseja salvar, descartar ou cancelar quando houver mudanças)

---

## 3. Rotas da Web UI

Todas as telas possuem botões `<` / `>` de voltar/avançar no cabeçalho, seletor de idioma (`PT-BR` / `EN`), colunas ordenáveis (persistidas em `sessionStorage`) e ações inline via `fetch` que preservam a posição de rolagem.

| Rota | Finalidade |
| --- | --- |
| `/login` | Login por token com opção **"Manter conectado neste dispositivo (1 ano)"** (`Max-Age=31536000; HttpOnly; SameSite=Lax`, `+ Secure` em HTTPS). |
| `/` | Painel: KPIs, orçamento de tokens por harness, skills mais usadas e ociosas. |
| `/catalog` | Catálogo completo com filtros, busca, ações inline `Sob demanda`/`Nativa`/`Desativar`/`Reativar`, ações em lote e checagem upstream. |
| `/advisor` | Recomendações de limpeza e economia de tokens com aplicação em lote para skills nunca usadas. |
| `/groups` | Criar, ativar/desativar, ajustar modo de entrega e excluir grupos lógicos. |
| `/projects` | Criar, editar e excluir perfis de projeto (padrões, hashes, grupos, enables/disables, flag `sensitive`). |
| `/judge` | Configurar Judge ACP/HTTP, chave de API (`0600`), descoberta de modelos, grupos/skills globais fixados, modo do roteador de prompt, disparar `curate` e revisar/aplicar/descartar/reverter planos. |
| `/artifact/{kind}/{id}` | Editor Markdown/YAML com preview ao vivo, metadados, novo arquivo no bundle, histórico Git, rollback, entrega/ativação/remoção. |
| `/import` | Importar repositórios externos do GitHub ou criar nova skill do zero. |
| `/conflicts` | Resolver conflitos de sync e drift dos harnesses. |
| `/machines` | Máquinas conectadas e gestão de tokens de API revogáveis (`client` / `admin`). |
| `/telemetry` | Consolidado de desfechos e experimentos. |

---

## 4. API REST v1

Todos os endpoints `/api/v1/*` (exceto `/api/v1/healthz` e `/healthz`) exigem `Authorization: Bearer <token>` ou cookie `sm_session` válido.

| Método e Rota | Descrição |
| --- | --- |
| `GET /healthz`, `GET /api/v1/healthz` | Liveness e versão em JSON. |
| `GET /api/v1/sync/manifest` | Manifest atual do servidor para diff. |
| `POST /api/v1/sync/push` | Envia bundles e atualizações do Vault (limite de 64 MiB). |
| `POST /api/v1/sync/pull` | Baixa bundles solicitados do servidor. |
| `POST /api/v1/events/batch` | Envia lotes de eventos passivos de uso. |
| `POST /api/v1/events/reset-backfill` | Limpa eventos `transcript_backfill` anteriores antes de novo scan. |
| `POST /api/v1/outcomes/batch` | Envia lotes de registros de desfecho. |
| `POST /api/v1/machines/heartbeat` | Reporta saúde e metadados da máquina. |
| `GET /api/v1/machines` | Lista máquinas registradas. |
| `GET /api/v1/usage` | Resumo de uso, skills ociosas e orçamento por harness. |
| `GET /api/v1/catalog` | Entradas filtradas do catálogo. |
| `GET /api/v1/advisor` | Recomendações de limpeza. |
| `GET /api/v1/groups` | Grupos de skills configurados. |
| `GET /api/v1/projects` | Perfis de projeto configurados. |
| `GET /api/v1/judge/config` | Configuração atual do Judge (nunca retorna segredos). |
| `GET /api/v1/judge/plans` | Planos recentes do Judge. |
| `GET /api/v1/judge/jobs` | Jobs recentes na fila do Judge. |
| `POST /api/v1/judge/jobs/enqueue` | Enfileira job de `curate` ou descoberta de modelos para um daemon local. |
| `POST /api/v1/judge/jobs/claim` | Reivindica o próximo job da fila (usado pelo daemon local). |
| `POST /api/v1/judge/jobs/{id}/complete` | Finaliza job reivindicado com plano ou modelos descobertos. |
| `POST /api/v1/judge/jobs/{id}/fail` | Marca job como falho com mensagem de erro. |
| `GET /api/v1/judge/models` | Modelos descobertos em cache. |
| `POST /api/v1/judge/models/report` | Envia modelos descobertos pelo daemon local. |
| `GET /api/v1/conflicts` | Conflitos de sync e drift abertos. |
| `POST /api/v1/preview` | Renderiza preview Markdown para HTML. |
| `POST /mcp` | Endpoint MCP Streamable HTTP opcional (quando `--enable-mcp` está ativo). |

---

## 5. Ferramentas MCP (8) e arquivos de configuração

Versão do protocolo: `2025-03-26` (JSON-RPC 2.0).

| Ferramenta | Argumentos obrigatórios | Finalidade |
| --- | --- | --- |
| `skill_search` | — | Busca artefatos (`query`, `kind`, `delivery`), retornando metadados, tokens e uso. |
| `skill_read` | `id` | Lê `SKILL.md` ou arquivo do bundle sob demanda (registra uso `McpRead`). |
| `skill_save` | `id`, `content` | Cria ou atualiza arquivo no Vault e faz commit no Git. |
| `skill_import_github` | `url` | Importa skill(s) de `owner/repo` ou URL do GitHub para o Vault. |
| `skill_usage_report` | — | KPIs, skills mais usadas e orçamento de tokens por harness (`cold_days` opcional). |
| `skill_drift_status` | — | Lista conflitos abertos de sync e drift local. |
| `skill_set_delivery` | `id` | Altera `delivery` (`native`/`on_demand`) ou `enabled` (`true`/`false`). |
| `skill_outcome_record` | `skill`, `result` | Registra desfecho somente metadados (`aceito`, `retrabalho`, `revertido`, `abandonado`, `bloqueado`). |

Arquivos gerenciados por `skill-meister mcp install --harness <h>`:

| Harness | Arquivo de configuração |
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
| `pi` | `~/.pi/agent/extensions` (exige bridge via extensão TS) |

---

## 6. Arquivo de configuração (`config.toml`)

Caminho padrão: `~/.config/skill-meister/config.toml` (Linux/macOS) ou `%APPDATA%\skill-meister\config.toml` (Windows).

```toml
machine_id = "<uuid>"
machine_name = "minha-maquina"
# language = "pt-BR"           # opcional: "pt-BR" ou "en"
# vault_dir = "/custom/vault"  # padrão: <data_dir>/vault
# data_dir = "/custom/data"    # padrão: ~/.local/share/skill-meister

[sync]
# omp_skills_dir = "/home/user/OMP-Skills"
server_url = "https://<sua-vps>.ts.net:8445"
# token_file = "/caminho/para/auth-token"  # padrão: <data_dir>/auth-token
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

### Atualização automática de skills

A cada ciclo de sincronização, o daemon detecta edições nos arquivos do Vault, inclusive por links dos clientes. Ele atualiza o índice e repara os links das skills nativas mesmo sem conexão. A entrega sob demanda, a desativação e as restrições de cliente continuam valendo. O servidor recebe as revisões no ciclo de quem editou. Os outros computadores as recebem no próximo ciclo de cada um.

Para acompanhar também um checkout Git do OMP-Skills, defina `omp_skills_dir` com o caminho absoluto em `[sync]` e reinicie o daemon. O monitor lê `catalogo.json`, as skills cadastradas e seus arquivos auxiliares. Alterações em arquivos rastreados dispensam commit. Para arquivos novos, use `git add` nos arquivos da skill. Enquanto houver arquivo não rastreado ou link simbólico na pasta, o monitor adia a importação dessa skill. A remoção da pasta não apaga a skill do Vault.

Use `skill-meister sync --apply` para antecipar um ciclo e `skill-meister apply --dry-run` para conferir os links. Em conflito entre máquinas, consulte `skill-meister conflicts`. Se o checkout e o Vault mudaram separadamente, o daemon preserva os dois e registra a divergência no log. Concilie os arquivos das duas pastas para restabelecer uma base comum. A sincronização não escreve no checkout Git. Uma sessão já aberta pode exigir recarga para reler o catálogo.

### Recuperação do token de administrador

1. Enquanto ainda tiver o token de administrador, entre por HTTPS e abra **Máquinas → Recuperação de token**. Informe o token atual outra vez.
2. Escaneie o QR no seu autenticador ou use a configuração manual. O servidor gera o QR localmente. Guarde a chave de recuperação de 64 caracteres em local seguro, separado do autenticador. A chave aparece uma vez.
3. Cole a chave salva e confirme um código de seis dígitos em até dez minutos. O token atual continua válido.
4. Se perder o token, escolha **Recuperar token de administrador** em **Entrar**. Informe a chave e um código novo. Salve o novo token e faça login novamente. Revise os tokens em **Máquinas**.

A recuperação troca o token vinculado à chave e invalida imediatamente todas as sessões que o utilizam. Clientes que usam esse mesmo token precisam do novo valor. Recomenda-se um token de perfil `client` por máquina. Eles continuam válidos. Só administradores gerenciam tokens no painel.

Cada código vale uma vez. Após cinco erros com a mesma chave, aguarde 15 minutos. O servidor mantém o hash da chave e a semente TOTP cifrada. A chave e o autenticador só são pedidos na recuperação. O login habitual continua por token.

**Troca de aparelho ou perda da chave.** Se ainda tiver o token, execute `skill-meister token list` no servidor. Use o UUID exato em `skill-meister token reset-recovery <id>` e refaça o cadastro no painel. O comando desativa a recuperação anterior sem mudar o token.

**Sem configuração prévia ou sem os dois fatores e sem o token.** No terminal privado do servidor, use `skill-meister token create novo-admin --role admin`. Guarde o resultado em um gerenciador de senhas. Confirme o acesso antes de revogar o antigo pelo UUID com `skill-meister token revoke <id>`. Na instalação Docker, prefixe os comandos com `docker exec skill-meister`. Não cole segredos em conversas ou logs.

### Histórico de sincronização

Em `/sync-log`, filtre pelo nome da skill. Cada linha mostra a revisão observada pelo servidor, a origem registrada, a política de entrega e a primeira confirmação de cada máquina em UTC. O catálogo inicial indica quando o histórico começou. As máquinas informam o recebimento após verificar a cópia local no ciclo automático ou em `sync --apply`. Uma confirmação registra o recebimento da revisão, inclusive para skills sob demanda ou desativadas. Ela não indica uso. “Sem confirmação” também pode significar que a máquina pulou uma versão, está offline ou ainda não foi atualizada. O histórico não grava o corpo das skills.
