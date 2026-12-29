# O navegador e o Rust usam a conta de desenvolvimento. Só o servidor e o seed
# recebem HOME, banco e cofre isolados pelo harness.
HOST=127.0.0.1
HEALTH_PATH=/healthz
ENV_FILES=()
DEV_DIR=''
DEV_CMD='python3 scripts/ui-polish/harness.py serve'
INSTALL_CMD='cargo build --locked -p skill-meister && python3 scripts/ui-polish/harness.py init'
PRECHECK_CMD='python3 scripts/ui-polish/harness.py check'
SEED_CMD='python3 scripts/ui-polish/harness.py seed "$@"'
BUILD_CMD='cargo build --locked -p skill-meister && python3 scripts/ui-polish/harness.py refresh'
LINT_CMD='cargo fmt --all -- --check && for script in crates/sm-web/assets/*.js; do node --check "$script" || exit 1; done && cargo clippy -p sm-web --all-targets --no-deps -- -D warnings'
TYPECHECK_CMD='cargo check --locked -p sm-web --all-targets'
TEST_CMD='if [ "$TESTES" = "web" ]; then cargo test --locked -p sm-web; else cargo test --locked -p sm-web "$TESTES"; fi'
ROUTES_CMD='python3 scripts/ui-polish/harness.py routes'
BOARD_ROWS='light:1120 dark:1120|tablet:656 mobile:390'
BASE_BRANCH=ui-polish/integracao
if [[ -z ${PLAYWRIGHT_MODULE:-} && -d "$HOME/.local/share/ui-polish/node_modules/playwright" ]]; then
  export PLAYWRIGHT_MODULE="$HOME/.local/share/ui-polish/node_modules/playwright"
fi
