"""Exercise the local daemon, disposable loopback server and two isolated clients."""

import json
import os
from pathlib import Path
import socket
import sqlite3
import urllib.request
import subprocess
import sys
import tempfile
import time
from contextlib import contextmanager

BIN = Path(sys.argv[1] if len(sys.argv) > 1 else "target/release/skill-meister").resolve()


def run(home, *cmd, daemon=False):
    env = dict(os.environ, HOME=str(home), SKILL_MEISTER_CONFIG=str(home / "config.toml"))
    if daemon:
        return subprocess.Popen([BIN, *cmd], env=env, stdout=subprocess.DEVNULL)
    return subprocess.check_output([BIN, *cmd], env=env, text=True)


@contextmanager
def service(home, *args):
    proc = run(home, *args, daemon=True)
    try:
        yield
    finally:
        proc.terminate()
        proc.wait(timeout=10)


def eventually(check, seconds=22):
    until = time.monotonic() + seconds
    while not check():
        if time.monotonic() > until:
            raise AssertionError("timed out waiting for automatic update")
        time.sleep(0.1)


def main(root):
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        addr = "127.0.0.1:%d" % sock.getsockname()[1]
    server, a, b = [root / name for name in ("server", "first", "second")]
    repo = root / "repo"
    for home in (server, a, b):
        (home / "data").mkdir(parents=True)
        (home / ".agents").mkdir()
        (home / ".claude").mkdir()
        cfg = f'machine_id = "test-{home.name}"\nmachine_name = "{home.name}"\ndata_dir = "{home}/data"\n[sync]\nsync_interval_secs = 15\n'
        if home != server:
            cfg += f'server_url = "http://{addr}"\n'
        if home == a:
            cfg += f'omp_skills_dir = "{repo}"\n'
        (home / "config.toml").write_text(cfg)
    token = run(server, "token", "create", "test")
    for home in (a, b):
        (home / "data/auth-token").write_text(token)
    repo.mkdir()
    skills = [dict(name=k, path=k, component="test") for k in ("sample", "other")]
    for item in skills:
        src = repo / item["path"]
        src.mkdir()
        (src / "SKILL.md").write_text("---\nname: " + src.name + "\n---\ninitial")
    catalog = repo / "catalogo.json"
    catalog.write_text(json.dumps(dict(skills=skills)))
    for cmd in (["init", "-q"], ["add", "."], ["-c", "user.name=Test", "-c", "user.email=test@localhost",
                                                   "commit", "-qm", "init"]):
        subprocess.run(["git", "-C", repo, *cmd], check=True)
    run(a, "import", "omp-skills", repo)
    src = repo / "sample/SKILL.md"
    src.write_text("edited before first scan")
    first = a / ".agents/skills/sample/SKILL.md"
    second = b / ".agents/skills/sample/SKILL.md"
    def receipts():
        with sqlite3.connect(server / "data/skill-meister.db") as db:
            return db.execute("""SELECT rev, count(machine) FROM skill_history h
                LEFT JOIN skill_receipts r ON h.seq=r.event WHERE skill='sample'
                GROUP BY h.seq ORDER BY h.seq""").fetchall()

    with service(server, "serve", "--bind", addr):
        time.sleep(0.5)
        with service(a, "daemon"):
            eventually(lambda: first.is_file() and first.read_text() == src.read_text())
            eventually(lambda: (server / "data/vault/artifacts/skill/sample/bundle/SKILL.md").is_file())
            run(b, "sync", "--apply")
            assert second.read_text() == src.read_text()
            first.parent.unlink()
            src.write_text("edited during daemon")
            eventually(lambda: first.is_file() and first.read_text() == src.read_text())
            time.sleep(0.5)
            eventually(lambda: receipts() == [(2, 2), (3, 1)])
            run(b, "sync", "--apply")
            assert second.read_text() == src.read_text()
            assert receipts() == [(2, 2), (3, 2)]
            req = urllib.request.Request(f"http://{addr}/sync-log?skill=sample",
                                         headers={"Authorization": "Bearer " + token.strip()})
            with urllib.request.urlopen(req) as response:
                body = response.read().decode()
                assert "sample" in body and "first" in body and "second" in body
                assert "edited during daemon" not in body
        skills[0]["clients"] = ["codex"]
        catalog.write_text(json.dumps(dict(skills=skills)))
        run(a, "sync", "--apply")
        run(b, "sync", "--apply")
        assert all(not (h / ".claude/skills/sample").exists() for h in (a, b))
        (a / ".agents/skills/other/SKILL.md").write_text("")
        first.write_text("valid direct change")
        run(a, "sync", "--apply")
        run(b, "sync", "--apply")
        assert second.read_text() == first.read_text()
        first.write_text("remote change")
        run(a, "sync")
        for version in (1, 2):
            second.write_text(f"local version {version}")
            report = json.loads(run(b, "--json", "sync"))
            assert report["conflicts"] == 1 and report["pushed"] == 0, report
        run(a, "sync")
        assert first.read_text() == "remote change" and second.read_text() == "local version 2"
    print("PASS: live daemon, link repair, two clients, client restrictions, incomplete edit, conflict")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        main(Path(tmp))
