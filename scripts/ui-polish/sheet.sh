#!/usr/bin/env bash
# Monta pranchas (contact sheets) das capturas: uma ou mais por modo.
# Uso: bash scripts/ui-polish/sheet.sh <pasta-das-capturas> [filtro-regex]
#
# Com muitas capturas, uma prancha única fica enorme (lenta de montar, pesada para abrir e
# ilegível para o jurado). Por isso cada modo é dividido em páginas de até SHEET_PAGE
# capturas (padrão 9 no desktop, 8 no tablet, 7 no celular): `_sheet-<modo>-<n>.png`.
# O filtro (regex sobre o nome do arquivo) monta só um grupo de telas, ex.: '^16[0-4]-'.
# Variáveis: SHEET_PAGE (capturas por página), SHEET_TIMEOUT (segundos por página, padrão 120).
set -euo pipefail
dir="$1"
filter="${2:-.}"
timeout_s="${SHEET_TIMEOUT:-120}"

rm -f "$dir"/_sheet-*.png

# sheet <modo> <colunas> <geometria> <por-página>
sheet() {
  local mode="$1" tile="$2" geo="$3" per="${SHEET_PAGE:-$4}"
  local files=()
  while IFS= read -r f; do files+=("$f"); done < <(
    find "$dir" -maxdepth 1 -name "*--$mode.png" ! -name '_sheet-*' -printf '%f\n' |
      grep -E -- "$filter" | sort | sed "s|^|$dir/|"
  )
  ((${#files[@]})) || return 0
  local page=1
  for ((i = 0; i < ${#files[@]}; i += per)); do
    # Reduz cada captura antes de montar e limita a memória: evita o montage travar com
    # capturas longas (`full: true`) ou em 2x.
    timeout "$timeout_s" magick montage -limit memory 1GiB -limit map 2GiB \
      "${files[@]:i:per}" -resize "${geo%%+*}" -tile "$tile" -geometry "$geo" \
      -background '#888' "$dir/_sheet-$mode-$page.png" ||
      echo "prancha $mode-$page falhou ou passou de ${timeout_s}s" >&2
    page=$((page + 1))
  done
}

sheet light 3x 960x600+6+6 9
sheet dark 3x 960x600+6+6 9
sheet laptop 3x 960x600+6+6 9
sheet tablet 4x 410x590+6+6 8
sheet tablet-landscape 4x 590x410+6+6 8
sheet mobile 7x 390x844+6+6 7
ls "$dir"/_sheet-*.png 2>/dev/null || echo "nenhuma prancha montada" >&2
