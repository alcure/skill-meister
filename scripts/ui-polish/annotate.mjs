// Monta um comparativo "antes / depois" anotado (bolinhas numeradas, setas
// vermelhas e legenda), usado no fechamento da área (r0 → final de cada tela).
// Uso: node scripts/ui-polish/annotate.mjs <spec.json> [<spec.json> ...]
//
// spec: {
//   "title": "Início — rodada 1",
//   "out": "caminho/saida.png",
//   "before": { "src": "r0/01-inicio--light.png", "label": "ANTES (rodada 0)" },
//   "after":  { "src": "r2/01-inicio--light.png", "label": "DEPOIS (rodada 2)" },
//   "crop": { "x": 0, "y": 0, "w": 1440, "h": 900 },        // opcional, em px da captura
//   "marks": [ { "after": [x, y], "before": [x, y], "from": [dx, dy], "text": "..." } ]
// }
// Coordenadas em px da captura original. `from` desloca a bolinha em relação ao
// alvo (padrão [-90, -60]); `before` é opcional (marca o mesmo ponto no antes).
//
// Ambiente: CHROMIUM_PATH e PLAYWRIGHT_MODULE opcionais, como no capture.mjs.
// Dicas:
// - `imgW`/`imgH` são o tamanho da captura (padrão 1440×900); celular usa `imgW: 780`.
// - `crop.x` na largura da navegação lateral quando só o conteúdo mudou; 0 quando ela também mudou.
// - Aponte a seta para a borda do elemento, não para o meio do texto. O `from` vale para
//   os dois lados: escolha um deslocamento que caiba também no "antes".
// - Nomeie a spec com a rodada e o id da captura (`r1-80`, `final-80`), na pasta da área
//   (`.ui-polish/<área>/annot/`), para uma comparação não sobrescrever outra.
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

import { playwright } from './lib.mjs';

const { chromium } = playwright();

const RED = '#e8364f';
const PANEL_W = 1180;

function esc(text) {
  return String(text).replace(/[&<>"]/g, (c) => `&#${c.charCodeAt(0)};`);
}

function panel(side, spec, crop, scale) {
  const marks = spec.marks
    .map((m, i) => ({ n: i + 1, at: m[side], from: m.from ?? [-90, -60] }))
    .filter((m) => m.at);
  const svg = marks
    .map(({ n, at, from }) => {
      const tx = (at[0] - crop.x) * scale;
      const ty = (at[1] - crop.y) * scale;
      const cx = tx + from[0];
      const cy = ty + from[1];
      const len = Math.hypot(tx - cx, ty - cy) || 1;
      // A linha começa na borda da bolinha e para antes da ponta da seta.
      const sx = cx + ((tx - cx) / len) * 20;
      const sy = cy + ((ty - cy) / len) * 20;
      return `<line x1="${sx}" y1="${sy}" x2="${tx}" y2="${ty}" stroke="${RED}" stroke-width="3.5" marker-end="url(#head)"/>
        <circle cx="${cx}" cy="${cy}" r="19" fill="${RED}" stroke="#fff" stroke-width="3"/>
        <text x="${cx}" y="${cy + 7}" text-anchor="middle" font-size="20" font-weight="700" fill="#fff">${n}</text>`;
    })
    .join('');
  const src = pathToFileURL(resolve(spec.base, spec[side].src)).href;
  const w = crop.w * scale;
  const h = crop.h * scale;
  return `<section>
    <h2>${esc(spec[side].label)}</h2>
    <div class="frame" style="width:${w}px;height:${h}px">
      <img src="${src}" style="left:${-crop.x * scale}px;top:${-crop.y * scale}px;width:${spec.imgW * scale}px">
      <svg width="${w}" height="${h}" viewBox="0 0 ${w} ${h}">
        <defs><marker id="head" markerWidth="6" markerHeight="6" refX="5" refY="3" orient="auto"><path d="M0,0 L6,3 L0,6 z" fill="${RED}"/></marker></defs>
        ${svg}
      </svg>
    </div>
  </section>`;
}

function html(spec) {
  const crop = spec.crop ?? { x: 0, y: 0, w: spec.imgW, h: spec.imgH };
  // Telas estreitas (celular) ficam lado a lado; as largas, uma sobre a outra.
  const sideBySide = crop.w < crop.h;
  const scale = Math.min(1, (sideBySide ? (PANEL_W - 40) / 2 : PANEL_W) / crop.w);
  const legend = spec.marks
    .map((m, i) => `<li><b>${i + 1}</b><span>${esc(m.text)}</span></li>`)
    .join('');
  return `<!doctype html><html><head><meta charset="utf-8"><style>
    body{margin:0;background:#0d0e10;color:#e7e8ea;font:15px/1.45 Inter,system-ui,sans-serif;padding:28px;width:${PANEL_W}px}
    h1{font-size:20px;margin:0 0 18px;font-weight:600}
    h2{font-size:13px;letter-spacing:.06em;color:#9a9ca3;margin:22px 0 8px;font-weight:600}
    .frame{position:relative;overflow:hidden;border-radius:10px;border:1px solid #2a2c31}
    .frame img{position:absolute;max-width:none}
    .frame svg{position:absolute;inset:0;overflow:visible}
    ol{list-style:none;padding:0;margin:24px 0 0;display:grid;grid-template-columns:1fr 1fr;gap:12px 28px}
    li{display:flex;gap:10px;align-items:flex-start}
    li b{flex:none;width:26px;height:26px;border-radius:50%;background:${RED};color:#fff;display:grid;place-items:center;font-size:13px}
  </style></head><body><h1>${esc(spec.title)}</h1>
  <div style="display:${sideBySide ? 'flex' : 'block'};gap:40px">${panel('before', spec, crop, scale)}${panel('after', spec, crop, scale)}</div>
  <ol>${legend}</ol></body></html>`;
}

const browser = await chromium.launch(
  process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : {}
);
const page = await browser.newPage({ viewport: { width: PANEL_W + 56, height: 900 } });
for (const file of process.argv.slice(2)) {
  const spec = JSON.parse(readFileSync(file, 'utf8'));
  spec.base = dirname(resolve(file));
  spec.imgW = spec.imgW ?? 1440;
  spec.imgH = spec.imgH ?? 900;
  // Página em arquivo: about:blank não carrega imagens file://.
  const htmlPath = resolve(spec.base, `${spec.out}.html`);
  writeFileSync(htmlPath, html(spec));
  await page.goto(pathToFileURL(htmlPath).href, { waitUntil: 'load' });
  await page.screenshot({ path: resolve(spec.base, spec.out), fullPage: true });
  console.log('ok', resolve(spec.base, spec.out));
}
await browser.close();
