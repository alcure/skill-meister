// Cobertura do polimento: rotas do app sem nenhuma tela registrada em `screens/`.
// Uso: node scripts/ui-polish/cobertura.mjs [prefixo-de-rota]     ex.: /admin
// As rotas vêm de ROUTES_CMD (config.sh), uma por linha, com segmento dinâmico como [id], :id,
// {id} ou <int:id>. Sem ROUTES_CMD, tenta o app router do Next.js (app/**/page.* ou src/app/**/page.*).
// Heurística: casa a rota com o `route` (ou, sem ele, o `path`) de cada tela. Telas com `path`
// calculado por função e sem `route` não entram na conta e aparecem no fim.
// Sem prefixo, cada grupo mostra só as primeiras rotas; com prefixo, todas.
import { execFileSync, execSync } from 'node:child_process';
import { existsSync, readdirSync } from 'node:fs';
import { dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const root = execSync('git rev-parse --show-toplevel', { encoding: 'utf8' }).trim();
const prefix = process.argv[2] ?? '';
const POR_GRUPO = 6;

// O comando roda no mesmo ambiente dos outros scripts: o que config.sh exporta vale aqui.
const sh = (script) =>
  execFileSync('bash', ['-c', `. "$1"; ${script}`, 'cobertura', join(here, 'config.sh')], {
    cwd: root,
    encoding: 'utf8',
    maxBuffer: 64 * 1024 * 1024,
  });
const temRotas = sh('printf %s "${ROUTES_CMD:-}"').trim();

function nextRoutes() {
  const app = ['src/app', 'app', 'apps/web/src/app', 'apps/web/app']
    .map((d) => join(root, d))
    .find(existsSync);
  if (!app) throw new Error('sem ROUTES_CMD em config.sh e sem pasta app/ do Next.js');
  const acc = [];
  const walk = (dir) => {
    for (const e of readdirSync(dir, { withFileTypes: true })) {
      if (e.isDirectory()) {
        if (!e.name.startsWith('_') && e.name !== 'api') walk(join(dir, e.name));
      } else if (/^page\.(tsx|jsx|ts|js|mdx)$/.test(e.name)) acc.push(dir);
    }
  };
  walk(app);
  return acc.map(
    (d) =>
      `/${relative(app, d)
        .split('/')
        .filter((s) => s && !/^\(.*\)$/.test(s) && !s.startsWith('@'))
        .join('/')}`
  );
}

const raw = temRotas ? sh('eval "$ROUTES_CMD"').split('\n') : nextRoutes();
const routes = [...new Set(raw.map((r) => r.trim()).filter((r) => r.startsWith('/')))].sort();
const dyn = (seg) => /^\[.*\]$/.test(seg) || /^:/.test(seg) || /^\{.*\}$/.test(seg) || /^<.*>$/.test(seg);

const list = execFileSync('node', [join(here, 'capture.mjs'), 'x', '--list'], {
  encoding: 'utf8',
  cwd: root,
});
const screens = [];
const computed = new Set();
for (const line of list.split('\n')) {
  const [id, path, file] = line.split('\t');
  if (!id || !file) continue;
  if (!path.startsWith('/')) computed.add(file);
  else screens.push(path.split(/[?#]/)[0].replace(/\/$/, '').split('/'));
}
function covered(route) {
  const r = route.replace(/\/$/, '').split('/');
  return screens.some((s) => {
    for (let i = 0; i < r.length; i++) {
      if (/^\[\[?\.\.\./.test(r[i]) || r[i] === '*' || /^<path:/.test(r[i])) return true;
      if (s[i] === undefined) return false;
      if (!dyn(r[i]) && r[i] !== s[i]) return false;
    }
    return s.length === r.length;
  });
}
const scope = routes.filter((r) => r.startsWith(prefix));
const missing = scope.filter((r) => !covered(r));
const groups = new Map();
for (const r of missing) {
  const key = r.split('/').slice(0, 3).join('/') || '/';
  groups.set(key, [...(groups.get(key) ?? []), r]);
}
console.log(`${scope.length - missing.length} de ${scope.length} rotas com tela registrada; ${missing.length} sem.`);
for (const [key, rs] of [...groups].sort((a, b) => b[1].length - a[1].length)) {
  console.log(`\n${key} (${rs.length})`);
  const mostra = prefix ? rs : rs.slice(0, POR_GRUPO);
  for (const r of mostra) console.log(`  ${r}`);
  if (mostra.length < rs.length) console.log(`  … mais ${rs.length - mostra.length} (passe o prefixo para ver todas)`);
}
if (computed.size) console.log(`\nÁreas com rota calculada (confira à mão): ${[...computed].join(', ')}`);
