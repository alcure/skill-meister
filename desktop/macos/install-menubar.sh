#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_DIR="$(cd "$SCRIPT_DIR/../.." && pwd)"
BUILD_BIN="$(mktemp -t skill-meister-menubar.XXXXXX)"
trap 'rm -f "$BUILD_BIN"' EXIT

command -v swiftc >/dev/null || {
  echo "swiftc not found. Install Command Line Tools: xcode-select --install" >&2
  exit 1
}

ICON_PNG="$REPO_DIR/assets/icons/skill-meister-1024.png"
if [ ! -f "$ICON_PNG" ]; then
  echo "Icon not found at $ICON_PNG" >&2
  exit 1
fi

echo "Building Skill Meister menu bar app..."
swiftc -O -parse-as-library "$SCRIPT_DIR/SkillMeisterMenuBar.swift" -o "$BUILD_BIN"

mkdir -p "$HOME/Applications" "$HOME/Library/LaunchAgents"
APP_DIR="$HOME/Applications/Skill Meister.app"
python3 "$SCRIPT_DIR/package-app.py" "$BUILD_BIN" "$ICON_PNG" "$APP_DIR" "0.1.0"

LABEL="com.alcure.skill-meister-menubar"
PLIST="$HOME/Library/LaunchAgents/$LABEL.plist"
EXEC_PATH="$APP_DIR/Contents/MacOS/skill-meister-menubar"

cat > "$PLIST" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>$LABEL</string>
  <key>ProgramArguments</key>
  <array>
    <string>$EXEC_PATH</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <false/>
  <key>ProcessType</key>
  <string>Interactive</string>
</dict>
</plist>
EOF

launchctl unload "$PLIST" 2>/dev/null || true
launchctl load -w "$PLIST"
echo "Installed $APP_DIR and loaded $LABEL"
