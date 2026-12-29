"""Linux-only QA fixture. The preview never uses the developer's config or Vault."""

import json
import os
from pathlib import Path
import re
import signal
import subprocess
import sys
import time
import tomllib


root = Path.cwd()
home = root / ".ui-polish/harness"
config = home / "config.toml"
session = home / "session"
db = home / "data/skill-meister.db"
vault = home / "data/vault"
binary = (Path(os.environ.get("CARGO_TARGET_DIR", "target")) / "debug/skill-meister").resolve()
env = dict(PATH=os.environ["PATH"], HOME=str(home), SKILL_MEISTER_CONFIG=str(config),
           SKILL_MEISTER_DATA_DIR=str(db.parent), SM_BIN=str(binary), SM_UI_TOKEN_FILE=str(session))
os.umask(0o077)


def require(condition, reason):
    if not condition:
        raise SystemExit(reason)


def check():
    for path in (home, session, config, db, vault):
        require(path.resolve() == path, "Symlink in the test fixture")
    if config.exists():
        data = tomllib.loads(config.read_text())
        require(data["machine_name"] == "harness" and not data.get("sync", {}).get("server_url")
                and not {"data_dir", "vault_dir"}.intersection(data), "Unexpected test config")


def main(action, *seeds):
    if action == "routes":
        code = (root / "crates/sm-web/src/router.rs").read_text()
        for path in re.findall(r'\.route\(\s*"([^"]+)",\s*get\(', code):
            if not path.startswith(("/static/", "/api/", "/lang/", "/healthz")):
                print(path)
        return
    check()
    if action == "init":
        home.mkdir(mode=0o700, parents=True, exist_ok=True)
        data = json.loads(subprocess.check_output(
            [binary, "--json", "init", "--machine-name", "harness"], env=env))
        require((data["config"], data["db"], data["vault"]) == tuple(map(str, (config, db, vault))),
                "Unexpected storage paths")
        if not session.exists():
            with session.open("xb") as output:
                subprocess.run([binary, "token", "create", "harness", "--role", "admin"],
                               stdout=output, env=env, check=True)
        return

    require(config.is_file() and db.is_file() and vault.is_dir() and session.is_file()
            and session.stat().st_mode & 0o077 == 0, "Run thread.sh prep with a clean harness")
    port = (home.parent / "porta").read_text().strip()
    require(port.isdecimal() and port == os.environ["PORT"], "Unexpected port")
    args = [str(binary), "serve", "--bind", "127.0.0.1:" + port]
    pid_file = home / "server.pid"
    if action == "serve":
        pid_file.write_text(str(os.getpid()))
        os.execve(binary, args, env)

    pid = int(pid_file.read_text())
    proc = Path("/proc") / str(pid)
    require((proc / "cmdline").read_bytes().decode().split("\0")[:-1] == args
            and (proc / "cwd").resolve() == root
            and f"SKILL_MEISTER_CONFIG={config}".encode() in (proc / "environ").read_bytes().split(b"\0"),
            "The listening process does not belong to this harness")
    if action == "seed":
        for seed in seeds:
            subprocess.run([sys.executable, seed], env=env, check=True)
    elif action == "refresh" and not (proc / "exe").samefile(binary):
        # The web assets are compiled into the executable. thread.sh starts the new build.
        os.kill(pid, signal.SIGTERM)
        for _ in range(100):
            if not proc.exists():
                return
            time.sleep(0.05)
        raise SystemExit("The previous preview is still running")


if __name__ == "__main__":
    main(*sys.argv[1:])
