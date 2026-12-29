// Organização do catálogo e dos perfis. Não chamar modelos nem submeter formulários.
export default [
  {id: '20-grupos', path: '/groups'},
  {id: '21-projetos', path: '/projects'},
  {id: '22-juiz', path: '/judge'},
  {id: '23-telemetria', path: '/telemetry'},
  {id: '24-novo-grupo', path: '/groups', act: page => page.locator('[data-dialog="org-new-group"]').click()},
  {id: '25-editar-projeto', path: '/projects', act: page => page.locator('.org-edit').last().click()},
  {id: '26-configurar', path: '/judge', act: page => page.locator('[data-dialog="org-settings"]').click()},
];
