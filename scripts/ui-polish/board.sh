#!/usr/bin/env bash
# Monta um quadro por tela com todos os formatos dela (nome no topo), para a tela ser julgada de uma vez.
# Sai `_tela-<id>.png` na própria pasta. Formato cuja captura falhou entra com a imagem da falha
# (`.FAIL.png`) e borda vermelha.
# Uso: bash scripts/ui-polish/board.sh <pasta-das-capturas> [filtro-regex-do-id]
#
# Os originais continuam na pasta: o quadro serve para comparar formatos; para ler
# detalhe (texto de 12 px, borda no escuro), abra a captura do modo.
# Variáveis: BOARD_ROWS (linhas separadas por "|", cada uma com "<modo>:<largura em px>"; o padrão
# é claro e escuro em cima e tablet, tablet paisagem, laptop e celular embaixo; vem de config.sh
# quando chamado pelo rodada.sh) e BOARD_TIMEOUT (segundos, padrão 120).
set -euo pipefail
dir="$1"
filter="${2:-.}"
spec="${BOARD_ROWS:-light:1200 dark:1200|tablet:900 tablet-landscape:900 laptop:1200 mobile:450}"
timeout_s="${BOARD_TIMEOUT:-120}"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

ids=$(find "$dir" -maxdepth 1 -name '*--*.png' ! -name '_*' -printf '%f\n' |
  sed 's/--.*$//' | sort -u | grep -E -- "$filter" || true)
[ -n "$ids" ] || { echo "nenhuma captura" >&2; exit 0; }

lim=(-limit memory 1GiB -limit map 2GiB)
IFS='|' read -ra linhas <<< "$spec"
for id in $ids; do
  rm -f "$dir/_tela-$id.png"
  rows=()
  for linha in "${linhas[@]}"; do
    itens=()
    # Cada formato na largura de leitura dele (não na mesma altura): página longa
    # (`full: true`) fica legível em vez de virar miniatura.
    for par in $linha; do
      m="${par%%:*}"; bw="${par##*:}"
      if [ -f "$dir/$id--$m.png" ]; then
        itens+=('(' "$dir/$id--$m.png" -resize "${bw}x" ')')
      elif [ -f "$dir/$id--$m.FAIL.png" ]; then
        itens+=('(' "$dir/$id--$m.FAIL.png" -resize "${bw}x" -bordercolor '#d00000' -border 8 ')')
      fi
    done
    ((${#itens[@]})) || continue
    row="$tmp/row-${#rows[@]}.png"
    # +smush junta lado a lado com 12 px de intervalo; -smush empilha.
    magick "${lim[@]}" "${itens[@]}" -background '#888' -gravity north +smush 12 "$row" && rows+=("$row")
  done
  ((${#rows[@]})) || { echo "quadro $id: nenhum formato de BOARD_ROWS foi capturado" >&2; continue; }
  timeout "$timeout_s" magick "${lim[@]}" "${rows[@]}" -background '#888' -gravity west \
    -smush 12 -bordercolor '#888' -border 12 -gravity north -splice 0x44 \
    -gravity northwest -font DejaVu-Sans-Bold -fill '#111' -pointsize 26 -annotate +14+10 "$id" +repage \
    "$tmp/out.png" && mv "$tmp/out.png" "$dir/_tela-$id.png" ||
    echo "quadro $id falhou ou passou de ${timeout_s}s" >&2
done
ls "$dir"/_tela-*.png
