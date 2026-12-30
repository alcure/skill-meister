# Skill Meister

O Axum gera o HTML em `crates/sm-web/src/views.rs`, nos módulos de `src/views/` e em `src/router/recovery.rs`. O binário inclui CSS e JavaScript de `assets/`. A produção funciona sem Node, fontes remotas ou serviços de design. O [guia](guia.md) reúne padrões das três áreas.

As capturas exigem Linux com tmux, ImageMagick 7, Rust, Python 3.11+, Node e Playwright com Chromium. Se necessário, exporte `PLAYWRIGHT_MODULE` com a pasta da sua instalação. Use uma porta local livre por worktree.

```sh
bash scripts/ui-polish/thread.sh prep 49541
node scripts/ui-polish/cobertura.mjs
bash scripts/ui-polish/rodada.sh catalogo r0 '^1'
bash scripts/ui-polish/validar.sh --testes web
. scripts/ui-polish/config.sh
UI_BASE_URL="$(bash scripts/ui-polish/thread.sh url)" node scripts/ui-polish/flows.mjs
```

O preparo cria um ambiente privado em `.ui-polish/harness`. A trava confere os caminhos de configuração, banco e cofre, além da origem do processo. Cada rodada alimenta o cofre fictício, recompila o binário e reinicia apenas a instância de teste quando preciso. Os formulários de escrita ficam bloqueados durante as capturas. A prévia Markdown usa uma requisição de leitura via POST.

O relatório, as imagens e o ambiente de teste ficam fora do Git. Use as dezenas 10 para o uso diário, 20 para organização e 30 para acesso e sincronização. O teste de aceitação inclui busca, seleção, ordenação, teclado, prévia, dois idiomas, estado vazio, confirmações de entrega, formulários de acesso e ausência de rolagem horizontal da página.

Os testes de gravação e recuperação abrem instâncias temporárias próprias com a conta `harness`. Exigem Chromium, chromedriver e uv. O teste do editor verifica a rolagem nos dois sentidos, a atualização das propriedades e do histórico, a expiração da sessão em outra aba e a retomada do rascunho. Evite definir caminhos de configuração e dados de outra instância.

```sh
cargo build --locked -p skill-meister
env -u SKILL_MEISTER_DATA_DIR -u SKILL_MEISTER_CONFIG uv run --no-project --with selenium python scripts/test-editor.py
cargo build --release --locked -p skill-meister
env -u SKILL_MEISTER_DATA_DIR -u SKILL_MEISTER_CONFIG uv run --no-project --with selenium --with pyotp --with pillow --with zxing-cpp python scripts/test-token-recovery.py
```
