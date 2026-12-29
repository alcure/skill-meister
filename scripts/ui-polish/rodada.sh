#!/usr/bin/env bash
# Uma rodada de captura num comando: trava de dados, seed, build, servidor, captura e quadros por tela.
# Uso: bash scripts/ui-polish/rodada.sh <área> <rodada> [filtro-regex] [--modes=light,dark,...]
#   <área>    pasta de trabalho em .ui-polish/<área>/ (fora do git)
#   <rodada>  r0, r1…  As capturas vão para .ui-polish/<área>/shots/<rodada>/
#   filtro    regex sobre o id das telas; passe só as telas ainda não aprovadas
# Variáveis: SEM_SEED=1 pula o seed.
# A saída é curta de propósito; o log completo fica em .ui-polish/<área>/cap-<rodada>.log.
set -euo pipefail
root="$(git rev-parse --show-toplevel)"; cd "$root"
here="scripts/ui-polish"
# shellcheck source=/dev/null
. "$here/config.sh"
area="${1:?área}"; rodada="${2:?rodada}"; shift 2
filtro="."; modes=()
for a in "$@"; do case "$a" in --modes=*) modes=("$a");; *) filtro="$a";; esac; done
dir=".ui-polish/$area"; out="$dir/shots/$rodada"; log="$dir/cap-$rodada.log"
mkdir -p "$out"; : > "$log"
URL="$(bash "$here/thread.sh" url)"; PORT="${URL##*:}"
export URL PORT HOST="${HOST:-localhost}" BOARD_ROWS="${BOARD_ROWS:-}"

etapa() { # etapa <nome> <comando> [args...]: calada; na falha mostra o fim do log e para a rodada.
  local nome="$1" comando="$2"; shift 2
  [ -n "$comando" ] || return 0
  bash -c "$comando" "$nome" "$@" >> "$log" 2>&1 || { echo "$nome falhou:"; tail -8 "$log"; exit 1; }
}

etapa "trava de dados (PRECHECK_CMD)" "${PRECHECK_CMD:-}"
if [ -z "${SEM_SEED:-}" ]; then
  files=()
  for f in "$here"/seeds/*; do [ -f "$f" ] && files+=("$f"); done
  [ ${#files[@]} -eq 0 ] || etapa seed "${SEED_CMD:-}" "${files[@]}"
fi
etapa "build (BUILD_CMD)" "${BUILD_CMD:-}"

bash "$here/thread.sh" server >> "$log" 2>&1 || { echo "servidor fora do ar:"; tail -5 "$log"; exit 1; }

esperadas="$(node "$here/capture.mjs" x "$filtro" --list | cut -f1)"
UI_BASE_URL="$URL" node "$here/capture.mjs" "$out" "$filtro" "${modes[@]}" >> "$log" 2>&1 || echo "captura terminou com erro (veja $log)"
bash "$here/board.sh" "$out" "$filtro" >> "$log" 2>&1 || echo "board.sh falhou (veja $log)"

n=0; faltam=(); iguais=()
for id in $esperadas; do
  n=$((n + 1))
  [ -e "$out/_tela-$id.png" ] || faltam+=("$id")
  if [ -f "$out/$id--light.png" ] && cmp -s "$out/$id--light.png" "$out/$id--dark.png" 2>/dev/null; then iguais+=("$id"); fi
done
echo "$rodada · $area: $((n - ${#faltam[@]})) de $n telas com quadro em $root/$out/_tela-<id>.png"
[ ${#faltam[@]} -eq 0 ] || echo "sem quadro: ${faltam[*]}"
falhas="$(grep -E '^falha ' "$log" || true)"
if [ -n "$falhas" ]; then
  echo "captura falhou em (no quadro, a imagem da falha sai com borda vermelha):"; echo "$falhas" | sed 's/^falha /  /'
fi
[ ${#iguais[@]} -eq 0 ] || echo "escuro idêntico ao claro (o tema não foi aplicado: veja THEME em config.mjs): ${iguais[*]}"
avisos="$(grep -E '^aviso ' "$log" | sed -E 's/^aviso [^ ]+--[^ :]+: /aviso /' | sort | uniq -c | sort -rn | head -12 || true)"
if [ -n "$avisos" ]; then echo "avisos (contagem · o quê):"; echo "$avisos"; fi
