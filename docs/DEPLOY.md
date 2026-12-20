# Deploying Skill Meister

## VPS (Docker + Tailscale Serve)

1. Copy the repository (excluding `target/` and `.git/`) to `/opt/skill-meister/src` and run:
   ```bash
   docker compose up -d --build
   ```
2. Expose privately over Tailscale HTTPS (tailnet-only):
   ```bash
   tailscale serve --bg --https=8445 http://127.0.0.1:49400
   ```
3. Mint revocable API tokens inside the container (store each in `0600` files, never commit):
   ```bash
   docker exec skill-meister skill-meister token create omarchy --role client
   docker exec skill-meister skill-meister token create mac-mini --role client
   docker exec skill-meister skill-meister token create admin-web --role admin
   ```

## Client Setup (Linux, macOS, Windows)

1. Install the `skill-meister` binary and save the machine token to `~/.local/share/skill-meister/auth-token` (`chmod 600`).
2. Initialize pointing at the VPS:
   ```bash
   skill-meister init --server-url https://<your-vps>.ts.net:8445 --machine-name <name>
   skill-meister sync --apply
   skill-meister hooks install
   skill-meister service install
   ```
