# Instalação e Deploy

[← README](../../README.pt-BR.md) · [English](../en/install-and-deploy.md) · [Arquitetura →](architecture.md)

Este guia cobre a compilação e instalação do Skill Meister em Linux, macOS e Windows, o deploy da VPS central com Docker, a inicialização automática e as integrações de desktop.

---

## 1. Escolha o perfil de instalação

Os instaladores perguntam de forma interativa (ou aceitam flags) entre dois perfis:

| Perfil | O que inclui |
| --- | --- |
| **`terminal`** | Binário `skill-meister` + `sm`, serviço daemon em segundo plano, hooks passivos de 0 tokens, TUI e CLI |
| **`full`** | Tudo do `terminal`, mais ícones do app, lançador/menu/widget de barra superior, tray e abertura rápida da Web UI |

### Linux e macOS

```bash
# Menu interativo (padrão: Completa)
./scripts/install.sh

# Flags não-interativas
./scripts/install.sh --profile full --enable-mcp
./scripts/install.sh --profile terminal --lang pt-BR
./scripts/install.sh --profile full --skip-build   # reutiliza target/release/skill-meister
```

Flags disponíveis em `scripts/install.sh`:
- `--profile <full|terminal>`: escolhe o perfil sem perguntar.
- `--skip-build`: reutiliza o binário `target/release/skill-meister` existente.
- `--enable-mcp`: registra `skill-meister mcp` nos harnesses detectados (`claude`, `codex`, `grok`, `omp`, `mcode`, `cursor`, `antigravity`, `opencode`, `hermes`).
- `--lang <en|pt-BR>`: define o idioma do instalador.
- `--non-interactive`: se `--profile` não for passado, usa `terminal` sem prompt.

O script instala `skill-meister` e o symlink `sm` em `~/.local/bin`, instala ou reinicia o serviço do daemon e (no modo `full`) configura as integrações gráficas.

### Windows (PowerShell)

```powershell
.\scripts\install.ps1
.\scripts\install.ps1 -Profile full -EnableMcp
.\scripts\install.ps1 -Profile terminal -Lang pt-BR -SkipBuild
```

Instala em `%LOCALAPPDATA%\SkillMeister\skill-meister.exe` (com `sm.cmd`), registra o serviço do daemon e, no perfil `full`, cria atalhos no Menu Iniciar (`Skill Meister Web`, `Skill Meister TUI`) e na pasta Inicializar para o tray (`desktop/windows/skill-meister-tray.ps1`).

---

## 2. Deploy do servidor central na VPS (Docker)

O Skill Meister funciona 100% localmente, ou com uma VPS central que mantém todas as máquinas sincronizadas e hospeda a Web UI remota.

1. Copie o repositório (excluindo `target/` e `.git/`) para `/opt/skill-meister` na VPS e suba o container:

   ```bash
   docker compose up -d --build
   ```

   Por padrão o `docker-compose.yml` expõe `127.0.0.1:49400` no host, monta `./data:/data` (`SKILL_MEISTER_DATA_DIR=/data`) e executa:

   ```text
   serve --bind 0.0.0.0:49400 --enable-mcp
   ```

2. Exponha de forma privada em HTTPS via Tailscale Serve (restrito à tailnet — recomendado):

   ```bash
   tailscale serve --bg --https=8445 http://127.0.0.1:49400
   ```

   Confirme o healthcheck:

   ```bash
   curl -fsS https://<sua-vps>.ts.net:8445/healthz
   ```

3. Gere tokens revogáveis de API dentro do container (nunca faça commit de tokens; guarde em arquivos `0600`):

   ```bash
   # Um token client por máquina
   docker exec skill-meister skill-meister token create workstation --role client
   docker exec skill-meister skill-meister token create laptop --role client

   # Token admin separado para login na Web UI e gestão de tokens
   docker exec skill-meister skill-meister token create admin-web --role admin
   ```

> **Nota:** o token em texto puro é exibido **apenas uma vez** na criação. O SQLite armazena apenas hash e metadados (`label`, `role`, criação, revogação). Você pode listar ou revogar tokens com `skill-meister token list` / `skill-meister token revoke <id-ou-label>` ou na Web UI em `/machines`.

---

## 3. Conectar cada máquina cliente

1. Salve o token `client` da máquina em um arquivo restrito ao dono:

   ```bash
   mkdir -p ~/.local/share/skill-meister
   chmod 700 ~/.local/share/skill-meister
   printf '%s' '<TOKEN_CLIENT>' > ~/.local/share/skill-meister/auth-token
   chmod 600 ~/.local/share/skill-meister/auth-token
   ```

2. Inicialize, sincronize, instale os hooks passivos e ative o daemon:

   ```bash
   skill-meister init --server-url https://<sua-vps>.ts.net:8445 --machine-name <nome>
   skill-meister sync --apply
   skill-meister hooks install
   skill-meister service install
   skill-meister doctor
   ```

3. Abra a Web UI no navegador (ou via `skill-meister open`) e entre com seu token `admin`. Marque **"Manter conectado neste dispositivo (1 ano)"** para salvar um cookie `HttpOnly; SameSite=Lax` (`Max-Age=31536000`, mais `Secure` automaticamente em HTTPS). A escolha de idioma (`sm_lang`) também persiste por 1 ano.

---

## 4. Inicialização automática (daemon e menus de desktop)

`skill-meister service install` configura o gerenciador nativo de segundo plano do sistema:

- **Linux (`systemd --user`)**: instala `~/.config/systemd/user/skill-meister.service`. Para manter sincronizando mesmo sem sessão aberta, habilite o linger:
  ```bash
  loginctl enable-linger "$USER"
  systemctl --user status skill-meister.service
  ```
- **macOS (`launchd`)**: instala `~/Library/LaunchAgents/com.alcure.skill-meister.plist` (`RunAtLoad` + `KeepAlive`). Verifique com:
  ```bash
  skill-meister service status
  launchctl list | grep skill-meister
  ```
- **Windows**: registra o serviço/tarefa em segundo plano verificado por `skill-meister service status`.

### Integrações de desktop (perfil `full`)

- **Linux `.desktop`**: instala `~/.local/share/applications/skill-meister.desktop` e ícones PNG (`16`–`512 px`) em `~/.local/share/icons/hicolor/`.
- **Plugin de barra do Omarchy**: copia `desktop/omarchy/` para `~/.config/omarchy/plugins/alcure.skill-meister`, valida com `omarchy plugin validate` e adiciona na barra superior. Exibe o ícone duotone, a contagem de skills ativas e a estimativa de tokens no prompt, com menu rápido para Advisor, Grupos, Projetos, Sync, TUI e Web UI.
  > Se você atualizar um ícone antigo e continuar vendo um SVG em cache na barra, execute `omarchy restart shell`.
- **Menu Bar e Dock no macOS**: `desktop/macos/install-menubar.sh` compila `SkillMeisterMenuBar.swift` em `~/Applications/Skill Meister.app`, carrega `~/Library/LaunchAgents/com.alcure.skill-meister-menubar.plist` (`RunAtLoad: true`) e permite fixar o app no Dock do macOS.
- **Tray no Windows**: `desktop/windows/skill-meister-tray.ps1` sobe no login pela pasta Inicializar com menu de bandeja exibindo status ao vivo e atalhos rápidos.
