// Uso cotidiano. Apenas abrir, pesquisar e selecionar, sem salvar ou alterar entrega.
export default [
  {id: '10-painel', path: '/'},
  {id: '11-catalogo', path: '/catalog'},
  {id: '12-selecao', path: '/catalog', act: async page => {
    const checks = page.locator('.sm-row-check');
    await checks.nth(0).check();
    await checks.nth(1).check();
  }},
  {id: '13-busca-vazia', path: '/catalog?q=sem-correspondencia'},
  {id: '14-consultor', path: '/advisor'},
  {id: '15-editor', path: '/artifact/skill/revisar-codigo'},
  {id: '16-importar', path: '/import'},
  {id: '17-propriedades', path: '/artifact/skill/revisar-codigo',
    act: page => page.locator('[data-dialog="sm-properties"]').click()},
  {id: '18-criar', path: '/import', act: page => page.locator('.source-switch label').last().click()},
];
