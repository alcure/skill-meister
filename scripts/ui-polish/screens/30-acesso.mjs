// Só a primeira etapa de cada formulário. Nenhum segredo, QR ou valor de acesso em tela.
export default [
  {id: '30-maquinas', path: '/machines'},
  {id: '31-conflitos', path: '/conflicts'},
  {id: '32-sincronizacao', path: '/sync-log'},
  {id: '33-login', path: '/login'},
  {id: '34-recuperar', path: '/recover'},
  {id: '35-autenticador', path: '/machines/recovery'},
  {id: '36-novo-token', path: '/machines', act: page => page.locator('[data-dialog="create-token"]').click()},
];
