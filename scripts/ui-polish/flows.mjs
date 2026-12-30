// Acceptance checks against the disposable server. Only /preview reaches the server via POST.
import assert from 'node:assert/strict';
import { BASE, LOGIN, IS_WRITE, SETUP } from './config.mjs';
import { playwright } from './lib.mjs';

const browser = await playwright().chromium.launch(
  process.env.CHROMIUM_PATH ? {executablePath: process.env.CHROMIUM_PATH} : {}
);
try {
  for (const [width, height, lang, colorScheme] of [[1440,900,'pt-BR','light'], [390,844,'en','dark']]) {
    const context = await browser.newContext({
      baseURL: BASE, viewport: {width,height}, hasTouch: width < 500, colorScheme, locale: lang, reducedMotion: 'reduce',
    });
    await LOGIN(context);
    await context.addCookies([{name: 'sm_lang', value: lang, url: BASE}]);
    const page = await context.newPage();
    page.setDefaultTimeout(4500);
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.route('**/*', route => {
      if (!IS_WRITE(route.request())) return route.fallback();
      errors.push('Unexpected write');
      return route.abort();
    });
    await SETUP(page);
    const el = selector => page.locator(selector);
    const click = selector => el(selector).click();
    const cancelReplacement = async (submit, target) => {
      const dialog = page.waitForEvent('dialog');
      page.once('dialog', prompt => prompt.dismiss());
      const [prompt] = await Promise.all([dialog, click(submit)]);
      assert.equal(prompt.type(), 'confirm');
      assert.ok(prompt.message().toLowerCase().includes(target));
    };
    const checkWidth = async () =>
      assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), page.url());
    const go = async path => {
      assert.equal((await page.goto(path)).status(), 200);
      assert.equal(await el('html').getAttribute('lang'), lang);
      await checkWidth();
    };
    const mobile = width < 970;
    await go('/');
    if (mobile) await click('.nav-toggle');
    await click('#sm-theme-toggle');
    const chosen = colorScheme === 'dark' ? 'light' : 'dark';
    assert.equal(await el('html').getAttribute('data-theme'), chosen);
    const menu = el('.nav-section').first();
    await menu.locator('summary').click();
    assert.ok(await menu.locator('a[href="/projects"]').isVisible());
    const system = el('.nav-section').last();
    if (mobile) await system.locator('summary').tap();
    else await system.locator('summary').click();
    assert.ok(await system.locator('a[href="/machines"]').isVisible());
    assert.equal(await menu.evaluate(m => m.open), false);
    await page.keyboard.press('Escape');
    assert.equal(await system.evaluate(m => m.open), false);
    if (mobile) await page.keyboard.press('Escape');
    if (mobile) {
      assert.equal(await el('#top-skills tbody tr:visible').count(),5);
      await click('.expand-usage');
      assert.equal(await el('#top-skills tbody tr:visible').count(),8);
    }
    await page.keyboard.press('/');
    assert.equal(await page.evaluate(() => document.activeElement.name), 'q');
    await page.keyboard.type('revisar-codigo');
    await page.keyboard.press('Enter');
    await page.waitForURL('**/catalog?q=revisar-codigo');
    assert.equal(await el('.sm-row-check').count(), 1);
    assert.equal(await el('html').getAttribute('data-theme'), chosen);
    await click('.catalog-table .item a');
    await page.waitForURL('**/artifact/skill/revisar-codigo');
    await el('#sm-preview h1').first().waitFor({state: 'attached'});
    if (mobile) {
      await click('#sm-tab-preview');
      assert.ok(await el('#sm-preview h1').first().isVisible());
      await el('#sm-tab-preview').press('ArrowLeft');
      assert.ok(await el('#sm-editor').isVisible());
    }
    await click('[data-dialog="sm-properties"]');
    assert.ok(await el('#sm-properties').isVisible());
    await checkWidth();
    await page.keyboard.press('Escape');
    await click('.file-menu summary');
    await click('[data-dialog="sm-new-file"]');
    await el('#sm-file-name').fill('SKILL.md');
    await cancelReplacement('#sm-new-file [type=submit]', 'skill.md');
    assert.ok(await el('#sm-new-file').isVisible());
    await click('#sm-new-file [data-close-dialog]');
    assert.ok(await el('.file-menu summary').evaluate(e => document.activeElement === e));
    const original = await el('#sm-editor').inputValue();
    const draft = '# Rascunho\n\n**Teste de edição**';
    await el('#sm-editor').fill(draft);
    await el('#sm-preview strong').waitFor({state:'attached'});
    await el('#sm-editor').press('Control+f');
    await el('#sm-find-input').fill('edição');
    await page.keyboard.press('Enter');
    assert.equal(await el('#sm-editor').evaluate(e => e.value.slice(e.selectionStart, e.selectionEnd)), 'edição');
    await page.keyboard.press('Escape');

    // Simulate a successful status toggle without mutating the fixture.
    const article = await page.content();
    await page.route('**/artifact/skill/revisar-codigo/toggle', route =>
      route.fulfill({contentType:'text/html', body:article.replace('id="sm-artifact-state"', 'id="sm-artifact-state" data-updated')}));
    await click('#sm-artifact-state summary');
    await click('#sm-artifact-state form[action$="/toggle"] button');
    await el('#sm-artifact-state[data-updated]').waitFor();
    assert.equal(await el('#sm-editor').inputValue(), draft);
    await el('#sm-editor').fill('# Segunda edição');
    await el('#sm-preview h1').filter({hasText:'Segunda edição'}).waitFor({state:'attached'});
    const savePath = '**/artifact/skill/revisar-codigo/save';
    await page.route(savePath, route => route.fulfill({status:503}), {times:1});
    await el('#sm-editor').press('Control+s');
    await el('#sm-save-status.notice-warn').waitFor();
    assert.equal(await el('#sm-editor').inputValue(), '# Segunda edição');
    assert.ok(await el('#sm-unsaved').isVisible());
    await page.route(savePath, route => route.fulfill({status:303,headers:{location:'/login'}}), {times:1});
    await click('#sm-save');
    await el('#sm-save-status').filter({hasText:/sessão expirada|session expired/i}).waitFor();
    assert.equal(await el('#sm-editor').inputValue(), '# Segunda edição');
    await checkWidth();

    // Return the read-only fixture after the next keystroke, without a real write.
    await el('#sm-editor').fill(original);
    let finishSave;
    const pendingSave = new Promise(resolve => { finishSave = resolve; });
    const savedPath = '/artifact/skill/revisar-codigo?file=SKILL.md&saved=1';
    await page.route(savePath, async route => {
      await pendingSave;
      await route.fulfill({status:303,headers:{location:savedPath}});
    }, {times:1});
    await click('#sm-save');
    await el('#sm-save:disabled').waitFor();
    await el('#sm-editor').fill('# Terceira edição');
    finishSave();
    await el('#sm-save:enabled').waitFor();
    assert.ok(await el('#sm-save-status:not(.notice-warn)').isVisible());
    assert.ok(await el('#sm-editor').evaluate(e => e.defaultValue) === original);
    assert.equal(await el('#sm-editor').inputValue(), '# Terceira edição');
    assert.ok(await el('#sm-unsaved').isVisible());
    await el('#sm-preview h1').filter({hasText:'Terceira edição'}).waitFor({state:'attached'});
    if (mobile) {
      await click('#sm-tab-preview');
      assert.ok(await el('#sm-preview h1').isVisible());
      await click('#sm-tab-edit');
      assert.equal(await el('#sm-editor').inputValue(), '# Terceira edição');
    }

    const exitWarning = page.waitForEvent('dialog');
    page.once('dialog', dialog => dialog.accept());
    await go('/catalog');
    assert.equal((await exitWarning).type(), 'beforeunload');
    assert.equal(await el('#sm-bulk-form').isVisible(), false);
    if (mobile) await el('.mobile-sort select').selectOption('2:asc');
    else await el('th:nth-child(3) button').press('Enter');
    const states = await el('tbody td:nth-child(3)').evaluateAll(cells => cells.map(c => c.dataset.sortValue));
    assert.deepEqual([...new Set(states)], ['1','2','3']);
    if (mobile) {
      await el('.mobile-sort select').selectOption('5:desc');
    } else {
      const sort = el('th:nth-child(6) button');
      await sort.press('Enter');
      await sort.press('Enter');
    }
    const first = el('.catalog-table .item a').first();
    assert.equal(await first.textContent(), 'revisar-codigo');
    await page.reload();
    assert.equal(await first.textContent(), 'revisar-codigo');
    await el('.sm-row-check').first().check();
    assert.ok(await el('#sm-select-all').evaluate(e => e.indeterminate));
    assert.ok(await el('#sm-bulk-form').isVisible());
    await page.keyboard.press('/');
    assert.equal(await page.evaluate(() => document.activeElement.name), 'q');
    if (mobile) {
      await el('.filter-switch').tap();
      assert.ok(await el('#catalog-options select[name=group]').isVisible());
      await el('.filter-switch').tap();
    }
    const action = el('#sm-bulk-form select[name=action]');
    await action.selectOption('add_group');
    assert.ok(await el('select[name=group_id]').isVisible());
    await checkWidth();
    await action.selectOption('on_demand');
    assert.ok(await el('select[name=group_id]').isHidden());
    const catalog = await (await context.request.get('/catalog')).text();
    let sent;
    await page.route('**/catalog/bulk', route => {
      sent = new URLSearchParams(route.request().postData());
      return route.fulfill({contentType:'text/html', body:catalog});
    });
    await click('#sm-bulk-form [type=submit]');
    await el('#sm-bulk-form').waitFor({state:'hidden'});
    assert.equal(sent.get('action'), 'on_demand');
    assert.deepEqual(sent.getAll('ids'), ['skill:revisar-codigo']);
    await el('#sm-select-all').check();
    assert.equal(await el('.sm-row-check:checked').count(), await el('.sm-row-check').count());
    await click('[data-clear-selection]');
    assert.equal(await el('.sm-row-check:checked').count(), 0);
    await el('.action-menu summary').last().click();
    await checkWidth();
    await page.keyboard.press('Escape');
    const phrase = 'à + b & c #1';
    await go('/catalog?q=' + encodeURIComponent(phrase));
    assert.ok(await el('.empty-results').isVisible());
    const href = await el('.catalog-tabs a').nth(1).getAttribute('href');
    assert.equal(new URL(href, BASE).searchParams.get('q'), phrase);
    await click('.empty-results a');
    await page.waitForURL('**/catalog');
    if (mobile) await click('.filter-switch');
    await el('select[name=group]').selectOption('design');
    if (mobile) await click('.apply-filters');
    await page.waitForURL(/group=design/);
    assert.equal(await el('.sm-row-check').count(),4);
    await page.goBack();
    assert.equal(await el('select[name=group]').inputValue(), '');
    assert.ok(await el('.sm-row-check').count() > 4);
    await page.goForward();
    assert.equal(await el('select[name=group]').inputValue(), 'design');
    assert.equal(await el('.sm-row-check').count(), 4);
    await el('input[name=q]').fill('test');
    await click('.search-clear');
    assert.equal(await el('input[name=q]').inputValue(), '');
    await go('/import');
    await el('.source-switch label').last().click();
    assert.ok(await el('[action="/import/new"]').isVisible());
    assert.ok(await el('[action="/import/github"]').isHidden());
    await el('#artifact-id').fill('Revisar Codigo');
    await el('#description').fill('Teste');
    await cancelReplacement('[action="/import/new"] [type=submit]', 'revisar-codigo');
    await checkWidth();
    await go('/groups');
    await click('[data-dialog="org-new-group"]');
    await el('#org-new-group [name=name]').fill('Design');
    await cancelReplacement('#org-new-group [type=submit]', 'design');
    await checkWidth();
    await el('#org-new-group [data-close-dialog]').first().click();
    await go('/projects');
    await click('[data-dialog="org-new-project"]');
    await el('#org-new-project [name=name]').fill('Teste');
    await el('#org-new-project [name=id]').fill('relatorios');
    await cancelReplacement('#org-new-project [type=submit]', 'relatorios');
    await page.keyboard.press('Escape');
    await el('.org-edit').last().click();
    assert.ok(await el('dialog[open] [name=id]').evaluate(input => input.readOnly && input.value.length > 0));
    await checkWidth();
    await page.keyboard.press('Escape');
    await go('/judge');
    await click('[data-dialog="org-settings"]');
    const backend = el('[name=backend]');
    const acp = el('[name=acp_harness]');
    const previous = await acp.inputValue();
    await backend.selectOption('http');
    assert.ok(await acp.isHidden());
    assert.ok(await el('[name=http_base_url]').isVisible());
    assert.equal(await el('.org-settings').evaluate(f => new FormData(f).get('acp_harness')), previous);
    await backend.selectOption('acp');
    assert.ok(await acp.isVisible());
    assert.equal(await acp.inputValue(), previous);
    await checkWidth();
    await page.keyboard.press('Escape');
    await go('/machines');
    await click('a[href="#tokens-title"]');
    assert.ok(await el('#tokens-title').evaluate(h => {
      const rect = h.getBoundingClientRect();
      return rect.top >= document.querySelector('.topbar').getBoundingClientRect().bottom && rect.bottom <= innerHeight;
    }));
    await click('[data-dialog="create-token"]');
    assert.ok(await el('#role-hint').isVisible());
    assert.equal(await el('#token-role').inputValue(), 'client');
    await checkWidth();
    await page.keyboard.press('Escape');
    await go('/conflicts');
    await el('.original-diff summary').first().click();
    assert.ok(await el('.original-diff pre').first().isVisible());
    assert.equal(await el('.access-conflict').first().locator('form[action$="/resolve"]').count(), 3);
    await checkWidth();
    await go('/sync-log');
    const details = el('.receipt-details').first();
    const summary = details.locator('summary');
    assert.ok(await el('.access-receipts .state-warn').first().isVisible());
    assert.ok(await details.locator('time').first().isHidden());
    await summary.press('Enter');
    const receipt = details.locator('.access-receipts > div').first();
    assert.ok(await receipt.locator('time').isVisible());
    const target = await summary.boundingBox();
    assert.ok(target.height >= 44 && target.y + target.height <= (await receipt.boundingBox()).y);
    await checkWidth();
    await go('/sync-log?skill=nao-encontrada');
    assert.ok(await el('.access-empty').isVisible());
    for (const [path, field] of [['/login', '#token'], ['/recover', '#key'], ['/machines/recovery', '#token']]) {
      await go(path);
      await el(field + ':focus').waitFor();
      assert.ok(await el('#sm-theme-toggle').isVisible());
      assert.ok(await el('a.language').isVisible());
    }
    assert.deepEqual(errors, []);
    await context.close();
    console.log('ok', lang, width, 'navigation, search, sorting, selection, editing, dialogs, sync and access');
  }
} finally {
  await browser.close();
}
