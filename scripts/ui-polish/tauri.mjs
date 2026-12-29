// IPC simulado do Tauri 2, para capturar o frontend de um app Tauri aberto no navegador (servidor
// do Vite, sem o processo Rust). Sem isto, todo `invoke` falha e as telas saem vazias. Como o
// backend não existe, nada é gravado nem enviado: comando sem mock é rejeitado e sai no log como
// `aviso ipc sem mock: <comando>`, que é a lista do que falta simular.
//
//   await mockIpc(page, {
//     get_config: { profile: 'completo' },               // valor fixo
//     list_items: ({ filtro }) => itens(filtro),         // função dos argumentos do invoke
//     save_item: null,                                   // comando sem retorno
//     'plugin:dialog|open': '/tmp/exemplo.pdf',          // plugins: 'plugin:<nome>|<comando>'
//   })
// Chamadas seguintes na mesma página empilham: a mais recente responde primeiro, e a função que
// devolve `undefined` passa a vez para a camada de baixo (use `null` para "sem retorno").
// Os eventos (`listen`, `emit`) funcionam dentro da página; `emitIpc` dispara um de fora.
const camadas = new WeakMap();

export async function mockIpc(page, handlers = {}, { label = 'main' } = {}) {
  const pilha = camadas.get(page);
  if (pilha) {
    pilha.unshift(handlers);
    return;
  }
  const nova = [handlers];
  camadas.set(page, nova);
  const avisados = new Set();
  await page.exposeBinding('__uiPolishIpc', async (_origem, cmd, args) => {
    for (const camada of nova) {
      if (!(cmd in camada)) continue;
      const h = camada[cmd];
      const r = typeof h === 'function' ? await h(args ?? {}, cmd) : h;
      if (r !== undefined) return r;
    }
    const nome = typeof args?.path === 'string' ? `${cmd} ${args.path.split('?')[0]}` : cmd;
    if (!avisados.has(nome)) {
      avisados.add(nome);
      console.log(`aviso ipc sem mock: ${nome}`);
    }
    throw new Error(`ui-polish: '${nome}' sem mock`);
  });
  await page.addInitScript(shim, label);
}

// Dispara um evento do backend (`emit` do Rust) para os `listen` da página; espera haver ouvinte.
export async function emitIpc(page, event, payload) {
  await page.waitForFunction((e) => window.__uiPolishIpcEventos?.ouvintes(e) > 0, event, {
    timeout: 15000,
  });
  await page.evaluate(([e, p]) => window.__uiPolishIpcEventos.emite(e, p), [event, payload]);
}

// Roda dentro da página, antes do app: o mínimo de `window.__TAURI_INTERNALS__` que
// `@tauri-apps/api` 2.x usa (invoke, callbacks, janela atual e plugin de eventos).
function shim(label) {
  const callbacks = new Map();
  const ouvintes = new Map();
  const registra = (cb, once = false) => {
    const id = crypto.getRandomValues(new Uint32Array(1))[0];
    callbacks.set(id, (dado) => {
      if (once) callbacks.delete(id);
      return cb?.(dado);
    });
    return id;
  };
  const emite = (event, payload) => {
    for (const id of [...(ouvintes.get(event) ?? [])]) callbacks.get(id)?.({ event, id, payload });
  };
  const evento = (cmd, a) => {
    if (cmd === 'plugin:event|listen') {
      if (!ouvintes.has(a.event)) ouvintes.set(a.event, []);
      ouvintes.get(a.event).push(a.handler);
      return a.handler;
    }
    if (cmd === 'plugin:event|unlisten') {
      const lista = ouvintes.get(a.event) ?? [];
      const i = lista.indexOf(a.eventId);
      if (i >= 0) lista.splice(i, 1);
      return null;
    }
    emite(a.event, a.payload);
    return null;
  };
  window.isTauri = true;
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label }, currentWebview: { windowLabel: label, label } },
    callbacks,
    transformCallback: registra,
    unregisterCallback: (id) => callbacks.delete(id),
    runCallback: (id, dado) => callbacks.get(id)?.(dado),
    convertFileSrc: (path, protocol = 'asset') =>
      `${protocol}://localhost/${encodeURIComponent(path)}`,
    invoke: async (cmd, args = {}) =>
      cmd.startsWith('plugin:event|') ? evento(cmd, args) : window.__uiPolishIpc(cmd, args),
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = {
    unregisterListener: (_event, id) => callbacks.delete(id),
  };
  window.__uiPolishIpcEventos = {
    ouvintes: (event) => (ouvintes.get(event) ?? []).length,
    emite,
  };
}
