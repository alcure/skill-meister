"""Dados de demonstração para o servidor isolado de ui-polish (Python 3.11+)."""

import json
import os
import sqlite3
import subprocess
import tempfile
import tomllib
from datetime import UTC, datetime, timedelta
from pathlib import Path

HOME = Path.cwd() / ".ui-polish/harness"
DATA = HOME / "data"
VAULT = DATA / "vault"
DATABASE = DATA / "skill-meister.db"

# ID, descrição, coleção, usos, clientes habilitados (vazio = todos).
SKILLS = [
    ("revisar-codigo", "Identifica regressões e sugere testes para cada alteração.", "Código", 148, ""),
    ("testes-de-api", "Confere respostas HTTP, paginação e cenários de erro.", "Código", 93, "codex claude omp"),
    ("notas-de-versao", "Resume mudanças desde a última versão publicada.", "Escrita", 72, ""),
    ("acessibilidade", "Verifica contraste, foco e navegação por teclado.", "Design", 61, "cursor codex claude"),
    ("documentar-api", "Cria exemplos de requisição e resposta em Markdown.", "Escrita", 47, "codex claude pi"),
    ("analisar-logs", "Agrupa falhas por serviço e horário.", "Infra", 38, "omp codex opencode"),
    ("resumir-reuniao", "Separa as decisões das tarefas pendentes.", "Escrita", 29, "claude grok"),
    ("consultas-sql", "Explica o plano de execução de uma consulta.", "Dados", 22, "codex cursor"),
    ("revisar-texto", "Simplifica instruções e corrige inconsistências.", "Escrita", 12, "claude antigravity"),
    ("otimizar-imagens", "Compara formatos de imagem e tamanhos de arquivo.", "Design", 7, "cursor claude"),
    ("mapear-rotas", "Lista rotas e parâmetros aceitos pelo servidor.", "Código", 5, "omp pi"),
    ("auditar-pacotes", "Verifica bibliotecas sem uso no projeto.", "Infra", 3, "codex opencode"),
    ("exportar-csv", "Valida o cabeçalho e a codificação de planilhas.", "Dados", 0, ""),
    ("gerar-diagramas", "Representa as dependências entre módulos.", "Design", 0, "cursor codex"),
    ("traduzir-guia", "Traduz guias para o inglês mantendo os exemplos.", "Escrita", 0, "claude"),
    ("migrar-estilos", "Converte estilos antigos para as variáveis do tema.", "Design", 0, "cursor"),
]

REVIEW = """# Revisão de código

Comece pela mudança que mais afeta quem usa o produto. Confirme o comportamento esperado antes de sugerir uma correção.

## Onde olhar

- Compare a mudança com a versão anterior.
- Verifique os estados de erro e os dados ausentes.
- Confira se os atalhos continuam funcionando.

## Como testar

Execute os testes do módulo alterado. Para o editor, inclua um arquivo com títulos, listas e trechos de código.

```sh
cargo test -p sm-web
```

## Como relatar um problema

Indique o **arquivo e a linha**, explique o impacto e descreva a menor sequência que reproduz a falha.

### Exemplo

Ao voltar para a lista, a busca perde o filtro ativo. Pesquise uma skill, abra o editor e volte para conferir o resultado.

## Antes de concluir

Use o arquivo `checklist.md` para registrar o que ainda precisa de verificação.
"""


def check_sandbox():
    expected = {"HOME": HOME, "SKILL_MEISTER_CONFIG": HOME / "config.toml",
                "SKILL_MEISTER_DATA_DIR": DATA}
    if (any(os.getenv(k) != str(path) or path.resolve() != path for k, path in expected.items())
            or any(p.is_symlink() for p in HOME.rglob("*"))
            or not DATABASE.is_file() or not (VAULT / "vault.toml").is_file()):
        raise SystemExit("O seed exige o ambiente isolado de ui-polish.")
    cfg = tomllib.loads((HOME / "config.toml").read_text())
    if (cfg.get("machine_name") != "harness" or cfg.get("sync", {}).get("server_url")
            or Path(cfg.get("vault_dir", VAULT)) != VAULT or Path(cfg.get("data_dir", DATA)) != DATA):
        raise SystemExit("A configuração deve apontar para o cofre de teste local.")


def cli(*args):
    subprocess.run([os.environ["SM_BIN"], *args], check=True, stdout=subprocess.DEVNULL)


def catalog(db):
    # A CLI cria os hashes, o histórico Git, os índices de busca e os modos reais.
    known = dict(db.execute("SELECT id, meta_json FROM artifacts WHERE kind='skill'"))
    with tempfile.TemporaryDirectory(dir=HOME) as tmp:
        root = Path(tmp)
        skills = []
        for slug, description, collection, _, clients in SKILLS:
            if slug in known:
                continue
            skills.append(dict(name=slug, path=slug, component=collection, clients=clients.split() or None))
            folder = root / slug
            folder.mkdir()
            content = f"# {slug.replace('-', ' ').capitalize()}\n\n{description}\n"
            if slug == "revisar-codigo":
                content = REVIEW
                (folder / "checklist.md").write_text("# Checklist\n\n- Testes\n- Acessibilidade\n- Desempenho\n")
            (folder / "SKILL.md").write_text(f"---\nname: {slug}\ndescription: {description}\n---\n\n{content}")
        if skills:
            (root / "catalogo.json").write_text(json.dumps({"skills": skills}))
            cli("import", "omp-skills", root)

    for slug in ("analisar-logs", "consultas-sql", "resumir-reuniao", "traduzir-guia"):
        if slug not in known or json.loads(known[slug])["delivery"] != "on_demand":
            cli("set-delivery", slug, "on_demand")
    if "migrar-estilos" not in known or json.loads(known["migrar-estilos"])["enabled"]:
        cli("disable", "migrar-estilos")

    manifest = tomllib.loads((VAULT / "vault.toml").read_text())
    for group, name, purpose in [
        ("codigo", "Código", "Revisão e testes de serviços."),
        ("design", "Design", "Acessibilidade e recursos visuais."),
        ("escrita", "Escrita", "Guias e documentação de produto."),
        ("dados", "Dados", "Relatórios e consultas."),
    ]:
        if not any(g["id"] == group for g in manifest["groups"]):
            members = ",".join(s[0] for s in SKILLS if s[2] == name)
            cli("group", "create", group, "--name", name, "--description", purpose, "--members", members)
    for slug, name, groups in [("portal", "Portal do cliente", "codigo,design"),
                               ("manual", "Central de ajuda", "escrita,design"),
                               ("relatorios", "Relatórios internos", "codigo,dados")]:
        if not any(p["id"] == slug for p in manifest["projects"]):
            cli("project", "create", slug, "--name", name, "--patterns", f"**/{slug}",
                "--groups", groups, *(["--sensitive"] if slug == "relatorios" else []))


def activity(db):
    now = datetime.now(UTC)

    def ago(hours):
        return (now - timedelta(hours=hours)).isoformat(timespec="seconds").replace("+00:00", "Z")

    machines = [("Estação", "linux", "codex omp opencode pi"),
                ("Notebook", "macos", "claude cursor antigravity"), ("Escritório", "windows", "grok")]
    for i, (name, system, clients) in enumerate(machines):
        db.execute("""INSERT OR IGNORE INTO machines
            (machine_id,machine_name,os,harnesses_json,catalog_revision,last_seen_at,version)
            VALUES (?,?,?,?,?,?, '0.1.0')""",
            (str(i), name, system, json.dumps(clients.split()), 42 - i, ago(i * 3)))
        db.execute("""INSERT OR IGNORE INTO skill_receipts(event,machine,received)
            SELECT seq,?,seen FROM skill_history WHERE seq % 5 >= ?""", (str(i), i))

    for n, (slug, _, _, count, clients) in enumerate(SKILLS):
        choices = clients.split() or ["codex", "claude", "omp"]
        for j in range(count):
            client = choices[j % len(choices)]
            i = next(k for k, m in enumerate(machines) if client in m[2].split())
            stamp = ago((40 * 24 if slug == "auditar-pacotes" else n) + j * 5)
            key = f"demo-{slug}-{j}"
            db.execute("""INSERT OR IGNORE INTO usage_events
                (ingest_key,ts,skill_id,artifact_kind,harness,machine_id,machine_name,project_hash,source)
                VALUES (?,?,?,'skill',?,?,?,'0000000000000001','hook')""",
                (key, stamp, slug, client, str(i), machines[i][0]))
            if j % 3 == 0:
                result = "revertido" if j == 30 else "retrabalho" if j % 21 == 0 and j else "aceito"
                db.execute("""INSERT OR IGNORE INTO outcomes
                    (ingest_key,ts,skill,harness,resultado,rodadas) VALUES (?,?,?,?,?,?)""",
                    (key, stamp, slug, client, result, 1 + (j % 4 == 0)))
    for n in range(4):
        db.execute("""INSERT OR IGNORE INTO experiments (ingest_key,ts,exp_id,prazo)
            VALUES (?,?,?,?)""", (f"exp-{n}", ago(240), str(n), ago(24)[:10]))
        if n < 3:
            db.execute("""INSERT OR IGNORE INTO experiments (ingest_key,ts,exp_id,veredito,data_veredito)
                VALUES (?,?,?,'matou',?)""", (f"fim-{n}", ago(48), str(n), ago(48)[:10]))

    db.execute("""INSERT OR IGNORE INTO conflicts
        (id,conflict_kind,artifact_id,artifact_kind,local_hash,remote_hash,diff_text,created_at,status)
        VALUES ('demo','sync_divergence','testes-de-api','skill','a635bc9f13','eb821426c0',?,?,'open')""",
        ("@@ -3,1 +3,1 @@\n- Validar respostas HTTP.\n+ Validar respostas HTTP e paginação.", ago(2)))
    action = dict(index=0, kind="set_delivery", target_id="exportar-csv", summary="Mover para sob demanda",
                  reason="Nenhum uso registrado.", payload={"delivery": "on_demand"})
    db.execute("""INSERT OR IGNORE INTO judge_plans
        (id,scope,status,backend_used,model_used,summary,actions_json,created_at)
        VALUES ('demo','curate','pending_review','local_heuristic','','Reduzir o uso de tokens',?,?)""",
        (json.dumps([action]), ago(4)))
    db.execute("""INSERT OR IGNORE INTO judge_jobs
        (id,job_type,status,payload_json,claimed_by,result_plan_id,created_at,updated_at)
        VALUES ('demo','curate','completed','{}','Estação','demo',?,?)""", (ago(5), ago(4)))


if __name__ == "__main__":
    check_sandbox()
    with sqlite3.connect(DATABASE) as db:
        catalog(db)
        activity(db)
