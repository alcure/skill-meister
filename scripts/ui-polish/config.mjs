import { readFileSync } from 'node:fs';

export const BASE = process.env.UI_BASE_URL ?? 'http://127.0.0.1:49541';
export const LOCALE = 'pt-BR';
export const DEFAULT_MODES = ['light', 'dark', 'tablet', 'mobile'];
export const THEME = (context, scheme) =>
  context.addInitScript((s) => localStorage.setItem('sm-theme', s), scheme);

export async function LOGIN(context) {
  const port = readFileSync('.ui-polish/porta', 'utf8').trim();
  if (BASE !== 'http://127.0.0.1:' + port) throw new Error('Servidor fora do ambiente de teste');
  const token = readFileSync('.ui-polish/harness/session', 'utf8').trim();
  await context.addCookies([
    {name: 'sm_session', value: token, url: BASE, httpOnly: true, sameSite: 'Lax'},
    {name: 'sm_lang', value: LOCALE, url: BASE},
  ]);
  const result = await context.request.get('/api/v1/catalog', {maxRedirects: 0});
  if (!result.ok() || !(await result.json()).some(item => item.meta.id === 'revisar-codigo')) {
    throw new Error('O catálogo de teste não está disponível');
  }
}

// A prévia é renderizada no servidor e nunca salva o documento.
export const IS_WRITE = (request) =>
  !['GET', 'HEAD', 'OPTIONS'].includes(request.method()) &&
  !(request.method() === 'POST' && request.url() === BASE + '/api/v1/preview');

export async function SETUP(page) {
  await page.route('**/*', route => new URL(route.request().url()).origin === BASE
    ? route.fallback() : route.abort());
}
