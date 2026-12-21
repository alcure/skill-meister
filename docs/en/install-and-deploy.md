# Install & Deploy

[← README](../../README.md) · [Português (Brasil)](../pt-BR/install-and-deploy.md) · [Architecture →](architecture.md)

This guide covers building and installing Skill Meister on Linux, macOS, and Windows, deploying the central VPS server with Docker, setting up automatic startup, and configuring desktop integrations.

---

## 1. Choose an Installation Profile

Both installers ask you interactively (or accept flags) to choose between two profiles:

| Profile | Included |
| --- | --- |
| **`terminal`** | `skill-meister` + `sm` binary, background daemon service, 0-token passive hooks, TUI, and CLI |
| **`full`** | Everything in `terminal`, plus app icons, OS launcher/menu/top-bar widget, tray, and 1-click Web UI launcher |

### Linux & macOS

```bash
# Interactive prompt (defaults to Full)
./scripts/install.sh

# Non-interactive flags
./scripts/install.sh --profile full --enable-mcp
./scripts/install.sh --profile terminal --lang en
./scripts/install.sh --profile full --skip-build   # reuse target/release/skill-meister
```

Available flags in `scripts/install.sh`:
- `--profile <full|terminal>`: choose profile without prompting.
- `--skip-build`: reuse an existing `target/release/skill-meister`.
- `--enable-mcp`: register `skill-meister mcp` in detected harnesses (`claude`, `codex`, `grok`, `omp`, `mcode`, `cursor`, `antigravity`, `opencode`, `hermes`).
- `--lang <en|pt-BR>`: override installer language.
- `--non-interactive`: if `--profile` is omitted, default to `terminal` without prompting.

The script installs `skill-meister` and a symlink `sm` to `~/.local/bin`, installs or restarts the daemon service, and (on `full`) installs desktop integrations.

### Windows (PowerShell)

```powershell
.\scripts\install.ps1
.\scripts\install.ps1 -Profile full -EnableMcp
.\scripts\install.ps1 -Profile terminal -Lang en -SkipBuild
```

Installs to `%LOCALAPPDATA%\SkillMeister\skill-meister.exe` (with `sm.cmd`), registers the daemon service, and on `full` creates Start Menu shortcuts (`Skill Meister Web`, `Skill Meister TUI`) and a Startup tray shortcut (`desktop/windows/skill-meister-tray.ps1`).

---

## 2. Deploy the Central VPS Server (Docker)

Skill Meister works 100% locally, or with a central VPS server that keeps all your machines synchronized and hosts the remote Web UI.

1. Copy the repository (excluding `target/` and `.git/`) to `/opt/skill-meister` on your VPS and start the container:

   ```bash
   docker compose up -d --build
   ```

   By default `docker-compose.yml` binds `127.0.0.1:49400` on the host, mounts `./data:/data` (`SKILL_MEISTER_DATA_DIR=/data`), and runs:

   ```text
   serve --bind 0.0.0.0:49400 --enable-mcp
   ```

2. Expose privately over HTTPS using Tailscale Serve (tailnet-only — recommended):

   ```bash
   tailscale serve --bg --https=8445 http://127.0.0.1:49400
   ```

   Check the health endpoint:

   ```bash
   curl -fsS https://<your-vps>.ts.net:8445/healthz
   ```

3. Mint revocable API tokens inside the container (never commit tokens; store them in `0600` files):

   ```bash
   # One client token per machine
   docker exec skill-meister skill-meister token create workstation --role client
   docker exec skill-meister skill-meister token create laptop --role client

   # Separate admin token for Web UI login and token management
   docker exec skill-meister skill-meister token create admin-web --role admin
   ```

> **Note:** Plaintext tokens are shown **only once** at creation time. SQLite stores only a hash and metadata (`label`, `role`, creation time, revocation state). You can inspect or revoke tokens at any time via `skill-meister token list` / `skill-meister token revoke <id-or-label>` or in the Web UI under `/machines`.

---

## 3. Connect Each Client Machine

1. Save the machine's client token in an owner-only file:

   ```bash
   mkdir -p ~/.local/share/skill-meister
   chmod 700 ~/.local/share/skill-meister
   printf '%s' '<CLIENT_TOKEN>' > ~/.local/share/skill-meister/auth-token
   chmod 600 ~/.local/share/skill-meister/auth-token
   ```

2. Initialize, sync, install passive hooks, and start the background daemon:

   ```bash
   skill-meister init --server-url https://<your-vps>.ts.net:8445 --machine-name <name>
   skill-meister sync --apply
   skill-meister hooks install
   skill-meister service install
   skill-meister doctor
   ```

3. Open the Web UI from the browser (or `skill-meister open`) and log in with your `admin` token. Check **"Keep me signed in on this device (1 year)"** to store an `HttpOnly; SameSite=Lax` cookie (`Max-Age=31536000`, plus `Secure` automatically on HTTPS). Your language choice (`sm_lang`) also persists for 1 year.

---

## 4. Automatic Startup (Daemon & Desktop Menus)

`skill-meister service install` configures the native OS background manager:

- **Linux (`systemd --user`)**: installs `~/.config/systemd/user/skill-meister.service`. To keep syncing even when logged out on headless/desktop machines, enable linger:
  ```bash
  loginctl enable-linger "$USER"
  systemctl --user status skill-meister.service
  ```
- **macOS (`launchd`)**: installs `~/Library/LaunchAgents/com.alcure.skill-meister.plist` (`RunAtLoad` + `KeepAlive`). Check status with:
  ```bash
  skill-meister service status
  launchctl list | grep skill-meister
  ```
- **Windows**: registers a background task/startup entry managed by `skill-meister service status`.

### Desktop Integrations (`full` profile)

- **Linux `.desktop`**: installs `~/.local/share/applications/skill-meister.desktop` and PNG icons (`16`–`512 px`) into `~/.local/share/icons/hicolor/`.
- **Omarchy top-bar plugin**: copies `desktop/omarchy/` to `~/.config/omarchy/plugins/alcure.skill-meister`, validates with `omarchy plugin validate`, and places it in the top bar. Displays the duotone mascot icon, active skill count, and estimated prompt token budget with quick actions for Advisor, Groups, Projects, Sync, TUI, and Web UI.
  > If you replace an older icon and still see a cached SVG in the bar, run `omarchy restart shell`.
- **macOS Menu Bar & Dock**: `desktop/macos/install-menubar.sh` compiles `SkillMeisterMenuBar.swift` into `~/Applications/Skill Meister.app`, loads `~/Library/LaunchAgents/com.alcure.skill-meister-menubar.plist` (`RunAtLoad: true`), and lets you drag the app into the macOS Dock.
- **Windows Tray**: `desktop/windows/skill-meister-tray.ps1` launches at login from the user's Startup folder with a system tray menu showing live status and quick launchers.
