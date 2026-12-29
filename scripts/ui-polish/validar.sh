#!/usr/bin/env bash
# Validação da rodada, uma etapa por vez (typecheck, testes e Chromium juntos podem esgotar a memória).
# Uso: bash scripts/ui-polish/validar.sh [--testes "<caminhos ou padrões>"] [arquivos...]
# Sem arquivos, usa os alterados desde o último commit. Só imprime o que falhou. Comandos em config.sh.
set -uo pipefail
root="$(git rev-parse --show-toplevel)"; cd "$root"
# shellcheck source=/dev/null
. scripts/ui-polish/config.sh
TESTES=""; files=()
while [ $# -gt 0 ]; do case "$1" in --testes) TESTES="$2"; shift 2;; *) files+=("$1"); shift;; esac; done
if [ ${#files[@]} -eq 0 ]; then
  mapfile -t files < <( { git diff --name-only HEAD; git ls-files --others --exclude-standard; } |
    grep -vE '^\.ui-polish/' | while read -r f; do [ -f "$f" ] && echo "$f"; done)
fi
FILES="${files[*]}"; export FILES TESTES
falhou=0; tmp="$(mktemp)"; trap 'rm -f "$tmp"' EXIT
etapa() { # etapa <nome> <comando>
  [ -n "$2" ] || return 0
  if bash -c "$2" > "$tmp" 2>&1; then echo "$1 ok"; else falhou=1; echo "$1:"; grep -iE 'error|fail|✗|×' "$tmp" | head -30; tail -6 "$tmp"; fi
}
[ -n "$FILES" ] && etapa lint "${LINT_CMD:-}"
etapa typecheck "${TYPECHECK_CMD:-}"
[ -n "$TESTES" ] && etapa testes "${TEST_CMD:-}"
exit $falhou
