// Captura fixa de telas para a revisão visual (UI polish). Só navega e clica em gatilhos de
// abertura (diálogos, painéis); não grava dados: toda requisição de escrita fica bloqueada
// (`guardWrites` em lib.mjs), salvo o que a tela simular. Este arquivo é o motor; as telas ficam
// em `screens/*.mjs` (uma área por arquivo, carregados em ordem numérica do nome), os helpers em
// `lib.mjs` (HTTP) e `tauri.mjs` (IPC do Tauri) e o que depende do projeto (URL, login, contas,
// formatos, tema) em `config.mjs`.
// Uso: node scripts/ui-polish/capture.mjs <saida> [filtro-de-tela] [--modes=light,dark,tablet,mobile]
//      node scripts/ui-polish/capture.mjs x [filtro] --list [--json]   (lista as telas; sem navegador)
// Sai `<id>--<modo>.png`. Tela que falha sai como `<id>--<modo>.FAIL.png` e uma linha `falha …`;
// o que merece conferência sai como linha `aviso …` (erro de JS, escrita bloqueada, IPC sem mock).
// Formatos padrão: claro e escuro em 1440×900, tablet 820×1180 (2x), celular 390×844 (2x);
// opcionais `laptop` (1366×768) e `tablet-landscape` (1180×820, 2x). `MODES` em config.mjs troca
// a lista inteira (app de mesa, por exemplo).
// Ambiente: CHROMIUM_PATH e PLAYWRIGHT_MODULE (opcionais), UI_BASE_URL e o que config.mjs ler.
// Filtro: regex sobre o id, ex.: '^(16[0-9])-'.
// Tema: o contexto sai com `prefers-color-scheme` do modo; app que escolhe o tema por classe ou
// localStorage define `THEME` em config.mjs.
//
// Área nova: crie `screens/<primeiro-id>-<slug>.mjs` na próxima dezena livre depois do maior id
// (uma faixa de 10 ids por área). Comece com um comentário de cabeçalho (escopo, seed, o que
// nunca é clicado) e `export default [ ...telas ]`. Campos de cada tela:
//   id, path       nome do arquivo e rota
//   route          rota lógica para a cobertura, quando `path` não identifica a tela (página única)
//   full: true     página longa (estica pela rolagem interna)
//   act(page)      abre diálogo, painel ou estado de erro depois de carregar
//   as: '<chave>'  outra conta (ACCOUNTS em config.mjs); sem `as`, a conta padrão
//   setup(page)    roda antes de navegar; mockApi/mockIpc para estados que não dá para gravar
//   status: 404    a tela é a própria página de erro (sem isso, resposta >= 400 é falha)
//   isWrite(req)   o que conta como escrita só nesta tela (padrão: IS_WRITE de config.mjs)
import { existsSync, readdirSync, rmSync } from 'node:fs';
import { mkdir } from 'node:fs/promises';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

import * as cfg from './config.mjs';
import { guardWrites, playwright } from './lib.mjs';

const { BASE } = cfg;

const touch = { deviceScaleFactor: 2, isMobile: true, hasTouch: true };
const VIEWPORTS = cfg.MODES ?? {
  light: { viewport: { width: 1440, height: 900 }, colorScheme: 'light' },
  dark: { viewport: { width: 1440, height: 900 }, colorScheme: 'dark' },
  laptop: { viewport: { width: 1366, height: 768 }, colorScheme: 'light' },
  tablet: { viewport: { width: 820, height: 1180 }, colorScheme: 'light', ...touch },
  'tablet-landscape': { viewport: { width: 1180, height: 820 }, colorScheme: 'light', ...touch },
  mobile: { viewport: { width: 390, height: 844 }, colorScheme: 'light', ...touch },
};

const out = resolve(process.argv[2] ?? 'ui-shots');
const filter = process.argv[3] && !process.argv[3].startsWith('--') ? process.argv[3] : null;
const modesArg = process.argv.find((a) => a.startsWith('--modes='));
const MODES = modesArg
  ? modesArg.slice(8).split(',')
  : (cfg.DEFAULT_MODES ?? (cfg.MODES ? Object.keys(cfg.MODES) : ['light', 'dark', 'tablet', 'mobile']));
const listMode = process.argv.includes('--list');
const jsonMode = process.argv.includes('--json');

const screensDir = join(dirname(fileURLToPath(import.meta.url)), 'screens');
const screenFiles = readdirSync(screensDir)
  .filter((f) => f.endsWith('.mjs'))
  .sort(new Intl.Collator('en', { numeric: true }).compare);
const SCREENS = [];
const screenFile = new Map();
for (const file of screenFiles) {
  const { default: telas } = await import(pathToFileURL(join(screensDir, file)).href);
  for (const tela of telas) {
    SCREENS.push(tela);
    screenFile.set(tela, file);
  }
}
const wanted = (s) => !filter || new RegExp(filter).test(s.id);
const rota = (s) => s.route ?? (typeof s.path === 'function' ? s.path.toString() : s.path);

if (listMode) {
  const shown = SCREENS.filter(wanted);
  if (jsonMode) {
    console.log(
      JSON.stringify(
        shown.map((s) => ({ id: s.id, path: rota(s), as: s.as, full: s.full, file: screenFile.get(s) })),
        null,
        1
      )
    );
  } else {
    for (const s of shown) console.log(`${s.id}\t${rota(s)}\t${screenFile.get(s)}`);
  }
  process.exit(0);
}

const desconhecidos = MODES.filter((m) => !VIEWPORTS[m]);
if (desconhecidos.length) {
  console.error(`modo desconhecido: ${desconhecidos.join(', ')} (há: ${Object.keys(VIEWPORTS).join(', ')})`);
  process.exit(2);
}

const loginPath = cfg.LOGIN && typeof cfg.LOGIN === 'object' ? cfg.LOGIN.path : null;

async function login(context, account, key) {
  if (typeof cfg.LOGIN === 'function') return cfg.LOGIN(context, account);
  const L = cfg.LOGIN;
  if (!account?.user || !account?.password)
    throw new Error(`conta '${key}' sem usuário ou senha: veja config.mjs`);
  const page = await context.newPage();
  await page.goto(L.path, { waitUntil: 'domcontentloaded', timeout: 60000 });
  await page.locator(L.user).first().fill(account.user);
  await page.locator(L.password).first().fill(account.password);
  await page.locator(L.submit).first().click();
  // `done` vale sobre o caminho, não sobre a URL inteira (onde o "//" do esquema casa com quase tudo).
  await page.waitForURL((u) => L.done.test(u.pathname), { timeout: 30000 }).catch(() => {
    throw new Error(`login da conta '${key}' falhou: ainda em ${new URL(page.url()).pathname}`);
  });
  await page.waitForLoadState('networkidle', { timeout: 20000 }).catch(() => {});
  await page.close();
}

/** Captura de página inteira: estica a viewport pela rolagem do container interno. */
async function expandToScroll(page) {
  const extra = await page.evaluate(() => {
    let max = 0;
    for (const el of document.querySelectorAll('*')) {
      const st = getComputedStyle(el);
      if (!/(auto|scroll)/.test(st.overflowY)) continue;
      const d = el.scrollHeight - el.clientHeight;
      if (d > max && el.clientHeight > 300) max = d;
    }
    return max;
  });
  if (extra > 0) {
    const vp = page.viewportSize();
    await page.setViewportSize({ width: vp.width, height: Math.min(vp.height + extra + 8, 7000) });
    await page.waitForTimeout(500);
  }
  await page.evaluate(() => {
    for (const el of document.querySelectorAll('*')) if (el.scrollTop) el.scrollTop = 0;
    window.scrollTo(0, 0);
  });
  await page.waitForTimeout(200);
}

async function settle(page) {
  await page.waitForLoadState('networkidle', { timeout: 20000 }).catch(() => {});
  if (cfg.LOADING_SELECTORS)
    await page
      .waitForFunction((sel) => !document.querySelector(sel), cfg.LOADING_SELECTORS, {
        timeout: 8000,
      })
      .catch(() => {});
  await page.addStyleTag({
    content: `*,*::before,*::after{transition:none!important;animation:none!important;caret-color:transparent!important}${cfg.EXTRA_CSS ?? ''}`,
  });
  await page.waitForTimeout(600);
}

/** Antes de qualquer navegação: bloqueio de escrita e o que o projeto prepara em toda página. */
async function prepara(page, mode, screen) {
  await guardWrites(page, { isWrite: screen?.isWrite ?? cfg.IS_WRITE });
  if (cfg.SETUP) await cfg.SETUP(page, mode, screen);
}

const engine = cfg.BROWSER ?? 'chromium';
const browser = await playwright()[engine].launch(
  engine === 'chromium'
    ? {
        args: [`--lang=${cfg.LOCALE}`, `--unsafely-treat-insecure-origin-as-secure=${new URL(BASE).origin}`],
        ...(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : {}),
      }
    : {}
);
await mkdir(out, { recursive: true });

// Uma sessão por conta: entra uma vez e reaproveita o estado em todos os modos.
const storageStates = {};
if (cfg.LOGIN) {
  for (const key of ['default', ...Object.keys(cfg.ACCOUNTS ?? {})]) {
    if (key !== 'default' && !SCREENS.some((s) => s.as === key && wanted(s))) continue;
    const c = await browser.newContext({ baseURL: BASE, locale: cfg.LOCALE });
    try {
      await login(c, key === 'default' ? cfg.DEFAULT_ACCOUNT : cfg.ACCOUNTS[key], key);
    } catch (error) {
      console.log(`falha login: ${error.message.split('\n')[0]}`);
      await browser.close();
      process.exit(1);
    }
    storageStates[key] = await c.storageState();
    await c.close();
  }
}

let falhas = 0;
for (const mode of MODES) {
  const contexts = {};
  const ctxFor = async (key) => {
    if (!contexts[key]) {
      const c = await browser.newContext({
        ...VIEWPORTS[mode],
        baseURL: BASE,
        storageState: storageStates[key],
        locale: cfg.LOCALE,
        timezoneId: cfg.TIMEZONE,
      });
      if (cfg.THEME) await cfg.THEME(c, VIEWPORTS[mode].colorScheme ?? 'light', mode);
      contexts[key] = c;
    }
    return contexts[key];
  };
  if (cfg.WARMUP_PATH) {
    const warm = await (await ctxFor('default')).newPage();
    await prepara(warm, mode);
    await warm.goto(cfg.WARMUP_PATH, { waitUntil: 'domcontentloaded' });
    await settle(warm);
    await warm.close();
  }
  for (const screen of SCREENS) {
    if (!wanted(screen)) continue;
    const nome = `${screen.id}--${mode}`;
    const file = join(out, `${nome}.png`);
    const fail = join(out, `${nome}.FAIL.png`);
    // Recaptura na mesma pasta: o resultado antigo não pode passar por atual.
    rmSync(file, { force: true });
    rmSync(fail, { force: true });
    const page = await (await ctxFor(screen.as ?? 'default')).newPage();
    const erros = new Set();
    page.on('pageerror', (e) => erros.add(e.message.split('\n')[0]));
    try {
      await prepara(page, mode, screen);
      if (screen.setup) await screen.setup(page, mode);
      const path = typeof screen.path === 'function' ? await screen.path() : screen.path;
      const resp = await page.goto(path, { waitUntil: 'domcontentloaded', timeout: 60000 });
      const status = resp?.status() ?? 200;
      if (status >= 400 && status !== screen.status) throw new Error(`HTTP ${status} em ${path}`);
      await settle(page);
      if (
        loginPath &&
        new URL(page.url()).pathname.startsWith(loginPath) &&
        !String(path).startsWith(loginPath)
      )
        throw new Error(`${path} caiu no login (sessão ou permissão da conta)`);
      if (screen.act) {
        await screen.act(page, mode);
        await settle(page);
      }
      await page.mouse.move(0, 0);
      if (screen.full) await expandToScroll(page);
      await page.screenshot({ path: file, fullPage: screen.full ?? false });
      console.log('ok', file);
    } catch (error) {
      falhas += 1;
      console.log(`falha ${nome}: ${error.message.split('\n')[0]}`);
      await page.screenshot({ path: fail }).catch(() => {});
    }
    for (const e of erros) console.log(`aviso ${nome}: erro de JS: ${e}`);
    await page.close();
  }
  for (const c of Object.values(contexts)) await c.close();
}
await browser.close();
if (falhas || !existsSync(out)) process.exitCode = 1;
