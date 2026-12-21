#!/usr/bin/env bash
set -euo pipefail

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PROFILE=""
SKIP_BUILD=0
ENABLE_MCP=0
LANG_CODE=""
NON_INTERACTIVE=0

usage() {
  cat <<'EOF'
Usage: ./scripts/install.sh [options]

Options:
  --profile <full|terminal>  Installation profile: full (CLI + TUI + Daemon + Icon + Menu/Bar + Web launcher)
                             or terminal (CLI + TUI + Daemon + Hooks only)
  --skip-build               Reuse existing target/release/skill-meister binary
  --enable-mcp               Install skill-meister stdio MCP entries into detected harnesses
  --lang <en|pt-BR>          Override installer language
  --non-interactive          Default to terminal profile if --profile is omitted without prompting
  -h, --help                 Show this help message
EOF
}

while [ $# -gt 0 ]; do
  case "$1" in
    --profile)
      PROFILE="${2:-}"
      shift 2
      ;;
    --profile=*)
      PROFILE="${1#*=}"
      shift
      ;;
    --skip-build)
      SKIP_BUILD=1
      shift
      ;;
    --enable-mcp)
      ENABLE_MCP=1
      shift
      ;;
    --lang)
      LANG_CODE="${2:-}"
      shift 2
      ;;
    --non-interactive)
      NON_INTERACTIVE=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

if [ -z "$LANG_CODE" ]; then
  case "${LC_ALL:-${LANG:-en}}" in
    pt*|PT*) LANG_CODE="pt-BR" ;;
    *) LANG_CODE="en" ;;
  esac
fi

is_pt() { [ "$LANG_CODE" = "pt-BR" ]; }

if [ -z "$PROFILE" ]; then
  if [ "$NON_INTERACTIVE" -eq 0 ] && [ -t 0 ]; then
    echo ""
    if is_pt; then
      echo "Skill Meister by Alcure — Escolha o modo de instalação:"
      echo "  1) Completa (CLI + TUI + Daemon + Hooks + Ícone + Menu/Barra + Acesso Web)"
      echo "  2) Somente terminal (CLI + TUI + Daemon + Hooks)"
      read -r -p "Opção [1]: " choice
    else
      echo "Skill Meister by Alcure — Choose installation profile:"
      echo "  1) Full (CLI + TUI + Daemon + Hooks + App Icon + Menu/Bar Widget + Web Launcher)"
      echo "  2) Terminal only (CLI + TUI + Daemon + Hooks)"
      read -r -p "Option [1]: " choice
    fi
    case "${choice:-1}" in
      2|t|T|terminal|Terminal) PROFILE="terminal" ;;
      *) PROFILE="full" ;;
    esac
  else
    PROFILE="terminal"
  fi
fi

case "$PROFILE" in
  full|terminal) ;;
  *)
    echo "Invalid profile '$PROFILE'. Use 'full' or 'terminal'." >&2
    exit 2
    ;;
esac

if is_pt; then
  echo "Instalando Skill Meister (perfil: $PROFILE)..."
else
  echo "Installing Skill Meister (profile: $PROFILE)..."
fi

if [ "$SKIP_BUILD" -eq 0 ]; then
  export PATH="$HOME/.cargo/bin:$PATH"
  (cd "$REPO_DIR" && cargo build --release --bin skill-meister)
fi

BIN_SRC="$REPO_DIR/target/release/skill-meister"
[ -x "$BIN_SRC" ] || { echo "Binary missing at $BIN_SRC" >&2; exit 1; }

BIN_DIR="$HOME/.local/bin"
mkdir -p "$BIN_DIR"
install -m 0755 "$BIN_SRC" "$BIN_DIR/skill-meister"
ln -sf "$BIN_DIR/skill-meister" "$BIN_DIR/sm"

OS="$(uname -s)"

# Restart or install background daemon service cleanly.
if [ "$OS" = "Linux" ] && command -v systemctl >/dev/null 2>&1; then
  if [ -f "$HOME/.config/systemd/user/skill-meister.service" ]; then
    systemctl --user restart skill-meister.service || true
  else
    "$BIN_DIR/skill-meister" service install || true
  fi
elif [ "$OS" = "Darwin" ]; then
  PLIST="$HOME/Library/LaunchAgents/com.alcure.skill-meister.plist"
  if [ -f "$PLIST" ]; then
    launchctl unload "$PLIST" 2>/dev/null || true
    launchctl load -w "$PLIST"
  else
    "$BIN_DIR/skill-meister" service install || true
  fi
fi

if [ "$ENABLE_MCP" -eq 1 ]; then
  for h in claude codex grok omp mcode cursor antigravity opencode hermes; do
    "$BIN_DIR/skill-meister" mcp install --harness "$h" || true
  done
fi

if [ "$PROFILE" = "full" ]; then
  if [ "$OS" = "Linux" ]; then
    ICON_BASE="$HOME/.local/share/icons/hicolor"
    for sz in 16 32 64 128 256 512; do
      src="$REPO_DIR/assets/icons/skill-meister-${sz}.png"
      if [ -f "$src" ]; then
        mkdir -p "$ICON_BASE/${sz}x${sz}/apps"
        install -m 0644 "$src" "$ICON_BASE/${sz}x${sz}/apps/skill-meister.png"
      fi
    done
    rm -f "$ICON_BASE/scalable/apps/skill-meister.svg"

    APPS_DIR="$HOME/.local/share/applications"
    mkdir -p "$APPS_DIR"
    if command -v omarchy-launch-tui >/dev/null 2>&1; then
      TUI_EXEC="omarchy-launch-tui $BIN_DIR/skill-meister tui"
    else
      TUI_EXEC="$BIN_DIR/skill-meister tui"
    fi
    sed -e "s|__BIN__|$BIN_DIR/skill-meister|g" -e "s|__TUI_EXEC__|$TUI_EXEC|g" \
      "$REPO_DIR/desktop/linux/skill-meister.desktop.in" > "$APPS_DIR/skill-meister.desktop"
    command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$APPS_DIR" || true
    command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -f -t "$ICON_BASE" >/dev/null 2>&1 || true

    # Install Omarchy shell bar plugin when running Omarchy.
    if command -v omarchy >/dev/null 2>&1 && [ -d "$HOME/.config/omarchy" ]; then
      export OMARCHY_PATH="${OMARCHY_PATH:-/usr/share/omarchy}"
      PLUGIN_DIR="$HOME/.config/omarchy/plugins/alcure.skill-meister"
      rm -rf "$PLUGIN_DIR"
      mkdir -p "$PLUGIN_DIR"
      cp -r "$REPO_DIR/desktop/omarchy/"* "$PLUGIN_DIR/"
      omarchy plugin validate "$PLUGIN_DIR"
      if [ -f "$HOME/.config/omarchy/shell.json" ] && grep -q "akitaonrails.ai-usagebar" "$HOME/.config/omarchy/shell.json"; then
        omarchy bar put alcure.skill-meister --after akitaonrails.ai-usagebar || omarchy bar put alcure.skill-meister --section right
      else
        omarchy bar put alcure.skill-meister --section right
      fi
    fi
  elif [ "$OS" = "Darwin" ]; then
    bash "$REPO_DIR/desktop/macos/install-menubar.sh"
  fi
fi

if is_pt; then
  echo "Concluído! Use 'skill-meister tui' (terminal), 'skill-meister open' (Web UI) ou o menu/barra (perfil completo)."
else
  echo "Done! Use 'skill-meister tui' (terminal), 'skill-meister open' (Web UI), or the menu/bar widget (full profile)."
fi
