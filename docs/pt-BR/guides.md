# Guias práticos

[← Arquitetura](architecture.md) · [English](../en/guides.md) · [Referência →](reference.md)

Fluxos do dia a dia no Skill Meister. Para flags e endpoints completos, veja [Referência](reference.md).

---

## 1. Importar skills do GitHub (e acompanhar atualizações)

O Skill Meister não traz skills privadas. Importe repositórios externos pela CLI, Web UI (`/import`) ou MCP (`skill_import_github`):

```bash
# Importar um repositório GitHub em uma coleção
skill-meister import github owner/repo --collection tooling --visibility private

# Ou informar a URL completa
skill-meister import github https://github.com/owner/repo --collection community

# Verificar se há novos commits upstream em todas as skills externas
skill-meister check-updates
```

Após importar, execute `skill-meister apply` (ou `skill-meister sync --apply`) para materializar nos harnesses. Use `--dry-run` antes para revisar as mudanças.

---

## 2. Otimizar o orçamento de tokens com o Advisor

Toda skill em modo `native` injeta seus metadados no catálogo do prompt em cada turno. Skills em `on_demand` continuam pesquisáveis e legíveis via `skill-meister read <slug>` ou MCP `skill_read`, custando zero tokens fixos no prompt.

```bash
# Ver uso, skills ociosas e orçamento de tokens por harness
skill-meister usage --cold-days 30

# Ver recomendações de limpeza (ociosas, nunca usadas, alto retrabalho/revert)
skill-meister advisor --cold-days 30

# Mover de uma vez todas as skills nativas nunca usadas para sob demanda
skill-meister advisor --apply-on-demand

# Ajustar uma skill específica
skill-meister set-delivery minha-skill-fria on_demand
skill-meister disable skill-antiga       # mantém salva no Vault
skill-meister remove skill-obsoleta --reason "substituída"
```

Na Web UI (`/catalog` e `/advisor`), ações inline (`Sob demanda`, `Nativa`, `Desativar`, `Reativar`, ações em lote) são aplicadas via `fetch` sem recarregar a página nem voltar ao topo, e os cabeçalhos das tabelas ordenam de forma ascendente/descendente persistindo a escolha.

---

## 3. Organizar skills em grupos lógicos

Grupos permitem ativar, desativar ou mudar o modo de entrega de várias skills juntas e reutilizá-las em perfis por projeto:

```bash
skill-meister group create backend --name "Backend" --members rust-api,sql-tuning
skill-meister group add backend docker-debug
skill-meister group disable backend
skill-meister group enable backend
skill-meister group list
```

Excluir um grupo (`skill-meister group delete backend`) nunca apaga as skills membros do Vault.

---

## 4. Configurar perfis de skills por projeto

Mantenha skills específicas fora do prompt global e ative-as **apenas** nos repositórios correspondentes:

```bash
skill-meister project create meu-app \
  --name "Meu App" \
  --patterns "**/meu-app" \
  --path ~/code/meu-app \
  --groups backend \
  --enable skill-extra \
  --disable skill-ruidosa

# Aplicar manualmente (também roda automaticamente no hook SessionStart!)
skill-meister project apply ~/code/meu-app

# Ou detectar a stack apenas por nomes estruturais de arquivos (sem ler código ou segredos)
skill-meister project auto ~/code/meu-app
skill-meister project auto ~/code/meu-app --apply

# Remover links gerenciados do workspace (mantém skills commitadas pelo usuário)
skill-meister project clean ~/code/meu-app
```

**Como funciona a materialização:**
- Os links/cópias são gravados em `.claude/skills`, `.agents/skills`, `.cursor/skills`, `.omp/skills`, `.gemini/skills` e `.opencode/skills`.
- Todo caminho gerenciado entra em `.git/info/exclude` (incluindo arquivos `.git` de worktrees), mantendo `git status` limpo.
- Override local opcional: crie um arquivo `.skill-meister.toml` na raiz do repositório.
- Use `--sensitive` em workspaces confidenciais ou jurídicos para bloquear qualquer escalonamento de prompt para LLM externa.

---

## 5. Configurar o Judge híbrido ACP / HTTP e o Curator

O Judge analisa metadados do catálogo, telemetria de uso e sinais estruturais para gerar **planos revisáveis** (`pending_review`) — nada muda em silêncio sem sua aprovação. Você também pode **fixar grupos ou skills globais** para que nem o Curator nem o Advisor os desativem ou rebaixem.

### Opção A: Harness ACP local (padrão, usa sua autenticação existente)

O padrão é o backend `acp` usando `omp` com `--mode=acp --no-tools --no-session` (nunca passa `--model` na linha de comando; troca o modelo via `session/set_config_option`). Para outros harnesses (`opencode`, `mcode`), o padrão é `<harness> acp`.

```bash
skill-meister judge set --backend acp --acp-harness omp
skill-meister judge set --model <modelo-principal> --fallback-models <modelo-b>,<modelo-c>
skill-meister judge set --pin-groups core,globais --pin-skills skill-meister
skill-meister judge models
```

### Opção B: API HTTP compatível com OpenAI

Funciona com OpenRouter (URL base padrão `https://openrouter.ai/api/v1`) ou qualquer endpoint compatível:

```bash
skill-meister judge set --backend http --http-base-url https://openrouter.ai/api/v1 --model <modelo>
printf '%s' '<API_KEY>' | skill-meister judge set-key --stdin
skill-meister judge models
```

A chave fica em arquivo `0600` dentro de `data_dir` e nunca aparece em respostas de API nem em logs.

### Executar, revisar, aplicar ou reverter um plano

```bash
skill-meister curate              # gera um plano pending_review
skill-meister judge plans         # lista planos recentes
skill-meister judge apply <plan-id> --actions 0,2,3
```

Pela Web UI (`/judge`), você também pode disparar `curate` e descoberta de modelos: a VPS enfileira um `judge_job`, o daemon local coleta em até 10 segundos, executa o ACP localmente e devolve o plano para revisão, aplicação seletiva, descarte ou rollback Git.

---

## 6. Roteador de prompt (`fast_only` vs `hybrid` vs `off`)

Com os hooks passivos (`UserPromptSubmit` / `beforeSubmitPrompt`) instalados, o Skill Meister pode sugerir até `max_prompt_suggestions` (padrão `3`) skills `on_demand` relevantes:

- **`fast_only` (padrão)**: ranking local SQLite FTS5 BM25 (<5 ms, 0 tokens de LLM, zero rede).
- **`hybrid`**: roda BM25 primeiro e escala prompts ambíguos (truncados em 400 caracteres) ao Judge ACP/HTTP dentro de `hybrid_timeout_ms` (padrão `2500`). **Sempre bloqueado** em projetos marcados `sensitive = true`.
- **`off`**: desativa sugestões durante o prompt.

```bash
skill-meister judge set --prompt-mode fast_only --max-prompt-suggestions 3
```

---

## 7. Ativar integração MCP opcional

O MCP é **opcional**. A telemetria passiva funciona sem ele; ative o MCP quando quiser que agentes pesquisem e leiam skills `on_demand` via `skill_search` / `skill_read` ou gerenciem skills pelo chat.

```bash
# Servidor stdio local direto (lê Vault + SQLite locais)
skill-meister mcp install --harness claude
skill-meister mcp install --harness omp --dry-run

# Ou ponte stdio local encaminhando para /mcp na VPS com o auth-token 0600
skill-meister mcp install --harness codex --bridge
```

Harnesses suportados: `claude`, `codex`, `grok`, `omp`, `mcode`, `cursor`, `antigravity`, `opencode`, `hermes` (e `pi` informa o caminho para extensão TS). Entradas MCP já existentes nos arquivos de configuração são preservadas integralmente.
