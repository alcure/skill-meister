#!/usr/bin/env bash
# Prepara, serve e fecha a worktree de uma thread do polimento visual. Comandos em config.sh.
# Dentro da worktree da thread:
#   bash scripts/ui-polish/thread.sh prep <porta>   liga os arquivos de ambiente, instala e sobe o servidor
#   bash scripts/ui-polish/thread.sh server         garante o servidor no ar (idempotente)
#   bash scripts/ui-polish/thread.sh url            imprime a URL local
# Na worktree de integração (despachante), na branch BASE_BRANCH:
#   bash scripts/ui-polish/thread.sh close <branch> merge da branch, arquiva as notas e remove a worktree dela
# Se o login do app depende da URL pública (callback, cookie de domínio), passe a porta nas
# variáveis do DEV_CMD em config.sh ($PORT, $HOST e $URL estão definidos).
set -euo pipefail
root="$(git rev-parse --show-toplevel)"
main="$(git worktree list --porcelain | sed -n '1s/^worktree //p')"
state="$root/.ui-polish"
# shellcheck source=/dev/null
. "$root/scripts/ui-polish/config.sh"
cmd="${1:-}"; shift || true
slug="$(basename "$main" | tr -c 'A-Za-z0-9_\n-' '_')"
HOST="${HOST:-localhost}"

port() { cat "$state/porta" 2>/dev/null || { echo "sem porta: rode 'thread.sh prep <porta>'" >&2; exit 1; }; }
listening() { ss -ltnH "( sport = :$1 )" | grep -q .; }

server() {
  local p u s
  p="$(port)"; u="http://$HOST:$p"; s="ui-polish-$slug-$p"
  if listening "$p"; then
    # Porta ocupada por outro processo responderia a qualquer coisa: só vale o servidor desta thread.
    tmux has-session -t "=$s" 2>/dev/null ||
      { echo "porta $p em uso por outro processo (não é a sessão tmux $s): rode 'thread.sh prep <outra porta>'" >&2; exit 1; }
    echo "servidor no ar: $u"; return
  fi
  tmux kill-session -t "=$s" 2>/dev/null || true
  tmux new-session -d -s "$s" -c "$root/${DEV_DIR:-}" \
    "bash -c '. \"$root/scripts/ui-polish/config.sh\"; export PORT=$p HOST=$HOST URL=$u; eval \"\$DEV_CMD\" 2>&1 | tee -a \"$root/.dev-ui.log\"'"
  for _ in $(seq 1 90); do
    if curl -sf -o /dev/null --max-time 5 "$u${HEALTH_PATH:-/}"; then echo "servidor no ar: $u (tmux $s, log .dev-ui.log)"; return; fi
    sleep 2
  done
  echo "servidor não respondeu sem erro em 180 s; veja .dev-ui.log" >&2; tail -5 "$root/.dev-ui.log" >&2; exit 1
}

case "$cmd" in
  prep)
    p="${1:?porta}"
    listening "$p" && { echo "porta $p já está em uso" >&2; exit 1; }
    mkdir -p "$state"; echo "$p" > "$state/porta"
    excl="$(cd "$root" && realpath -m "$(git rev-parse --git-path info/exclude)")"
    for f in "${ENV_FILES[@]}"; do
      [ -e "$root/$f" ] || [ ! -e "$main/$f" ] || ln -s "$main/$f" "$root/$f"
      # Symlink para pasta escapa de regra de .gitignore terminada em "/": ignora pelo nome exato,
      # senão ele suja o `git status` e entra num `git add -A`.
      if [ -L "$root/$f" ] && ! git -C "$root" check-ignore -q "$f"; then
        mkdir -p "$(dirname "$excl")"; echo "/$f" >> "$excl"
      fi
    done
    (cd "$root" && PORT="$p" HOST="$HOST" URL="http://$HOST:$p" bash -c "$INSTALL_CMD")
    server
    echo "branch $(git branch --show-current) · base $(git merge-base HEAD "$BASE_BRANCH" 2>/dev/null | cut -c1-9)"
    ;;
  server) server ;;
  url) echo "http://$HOST:$(port)" ;;
  close)
    b="${1:?branch}"
    atual="$(git branch --show-current)"
    [ "$atual" = "$BASE_BRANCH" ] ||
      { echo "esta worktree está em '$atual': o close só integra em '$BASE_BRANCH' (BASE_BRANCH em config.sh)" >&2; exit 1; }
    [ -z "$(git status --porcelain)" ] || { echo "worktree de integração com alterações: resolva antes" >&2; exit 1; }
    wt="$(git worktree list --porcelain | awk -v b="refs/heads/$b" '/^worktree /{w=substr($0, 10)} $0=="branch " b{print w}')"
    [ -n "$wt" ] && [ -n "$(git -C "$wt" status --porcelain)" ] && { echo "$wt tem alterações sem commit" >&2; exit 1; }
    git merge --no-ff --no-edit "$b" || { echo "conflito no merge de $b: resolva e rode de novo" >&2; exit 1; }
    if [ -n "$wt" ]; then
      mkdir -p "$main/.ui-polish/arquivo"
      for d in "$wt"/.ui-polish/*/; do
        # Só as pastas de área (têm capturas); o resto (banco de teste, cache) some com a worktree.
        [ -d "$d/shots" ] || continue
        n="$(basename "$d")"
        # Área fechada mais de uma vez: sufixo até o segundo, senão o `mv` aninharia na pasta existente.
        if [ -e "$main/.ui-polish/arquivo/$n" ]; then n="$n-$(date +%Y%m%d-%H%M%S)"; fi
        mv "$d" "$main/.ui-polish/arquivo/$n"
      done
      p="$(cat "$wt/.ui-polish/porta" 2>/dev/null || true)"
      [ -n "$p" ] && tmux kill-session -t "=ui-polish-$slug-$p" 2>/dev/null || true
      rm -f "$wt/.ui-polish/porta"
      for f in "${ENV_FILES[@]}"; do
        if [ -L "$wt/$f" ]; then rm "$wt/$f"; fi
      done
      git worktree remove "$wt"
    fi
    echo "integrada: $b em $atual ($(git rev-parse --short HEAD)); notas em $main/.ui-polish/arquivo/"
    echo "falta: bash scripts/ui-polish/validar.sh e a linha da área em docs/ui-polish/areas.md"
    ;;
  *) sed -n '2,10p' "$0"; exit 1 ;;
esac
