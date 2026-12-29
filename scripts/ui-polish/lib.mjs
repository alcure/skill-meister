// Helpers das telas de captura, usados por duas ou mais áreas em `screens/`.
// Helper de uma área só mora no próprio arquivo da área. O IPC do Tauri fica em `tauri.mjs`.
import { createRequire } from 'node:module';
import { resolve } from 'node:path';

import * as cfg from './config.mjs';

export { BASE } from './config.mjs';

// Carrega o Playwright do projeto (pasta do package.json: NODE_DIR em config.mjs, padrão a raiz)
// ou de PLAYWRIGHT_MODULE, para projeto que não o tem como dependência.
export function playwright() {
  const require = createRequire(resolve(process.cwd(), cfg.NODE_DIR ?? '.', 'package.json'));
  const alvo = process.env.PLAYWRIGHT_MODULE || 'playwright';
  try {
    return require(alvo);
  } catch {
    throw new Error(
      `Playwright não encontrado ('${alvo}'): instale no projeto (npm i -D playwright) ou aponte ` +
        'PLAYWRIGHT_MODULE para a pasta de uma instalação existente.'
    );
  }
}

// Simula respostas sem tocar no servidor (estados que não dá para gravar: erro, integração
// conectada, lista vazia). `mocks` mapeia um padrão de URL (glob do Playwright) para uma função
// que recebe a requisição e devolve a resposta:
//   objeto ou lista        → JSON
//   texto                  → fragmento HTML (HTMX, Turbo e afins)
//   { status, json|body }  → resposta completa (aceita também contentType e headers)
//   await mockApi(page, { '**/api/users*': () => [], '**/pessoas/buscar/*': () => '<li>Nenhum resultado</li>',
//                         '**/api/billing*': () => ({ status: 500, json: {} }) })
// Para APIs em lote (tRPC, GraphQL), intercepte a URL e monte a resposta no formato delas.
export async function mockApi(page, mocks) {
  for (const [pattern, fn] of Object.entries(mocks)) {
    await page.route(pattern, async (route) => {
      const r = await fn(route.request());
      if (typeof r === 'string')
        return route.fulfill({ contentType: 'text/html; charset=utf-8', body: r });
      if (r && typeof r === 'object' && 'status' in r && ('json' in r || 'body' in r))
        return route.fulfill(r);
      return route.fulfill({ json: r });
    });
  }
}

// Bloqueia gravações: toda requisição de escrita para `apiGlob` fica pendurada (nada chega ao
// servidor), salvo as que `mocks` simular (mesmo formato do mockApi). O capture.mjs já aplica o
// padrão em toda tela (qualquer origem, tudo que não é GET/HEAD/OPTIONS); chame daqui só para
// juntar mocks. GraphQL/tRPC e buscas por POST são leitura: passe `isWrite`.
export async function guardWrites(page, { apiGlob = '**/*', mocks = {}, isWrite } = {}) {
  const write = isWrite ?? ((req) => !['GET', 'HEAD', 'OPTIONS'].includes(req.method()));
  await page.route(apiGlob, (route) => {
    const req = route.request();
    if (!write(req)) return route.fallback();
    // Sem resposta: a gravação nunca chega ao servidor.
    console.log(`aviso escrita bloqueada: ${req.method()} ${new URL(req.url()).pathname}`);
  });
  // Registrado depois, o mock tem precedência sobre o bloqueio.
  await mockApi(page, mocks);
}

// Clica num botão pelo nome acessível e espera o diálogo abrir.
export async function abreDialogo(page, nome) {
  await page.getByRole('button', { name: nome }).first().click();
  await page.getByRole('dialog').first().waitFor({ timeout: 10000 });
}
