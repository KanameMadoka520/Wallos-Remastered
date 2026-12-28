// Use only the temporary server and seeded account created by tests/run.py.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { chromium } from 'playwright';

const url = process.env.WALLOS_BASE_URL;
assert(process.env.WALLOS_UPSTREAM_FIXTURE_FILE && new URL(url).hostname === '127.0.0.1',
  'Run with python3 tests/run.py i18n_interactions_smoke');
const browser = await chromium.launch({ headless: true });
const languages = { en: 'zh-CN', zh_cn: 'en-US', zh_tw: 'en-US' };
const missing = /Translation Missing|i18n String Missing|Wallos i18n: unknown key/i;
const problems = [];

async function openContext(locale) {
  const context = await browser.newContext({
    viewport: { width: 1440, height: 900 }, locale, reducedMotion: 'reduce', serviceWorkers: 'block',
  });
  await context.addCookies([
    { url, name: 'PHPSESSID', value: 'wallos-agent-ui-fixture' },
    { url, name: 'swipeHintCount', value: '3' },
  ]);
  await context.route('**/*', route =>
    route.request().url().startsWith(url + '/') ? route.continue() : route.abort());
  const page = await context.newPage();
  page.setDefaultTimeout(7500);
  page.on('pageerror', e => problems.push(e.message));
  page.on('console', msg => { if (missing.test(msg.text())) problems.push(msg.text()); });
  return { context, page };
}

try {
  for (const [lang, browserLanguage] of Object.entries(languages)) {
    const { context, page } = await openContext(browserLanguage);
    const server = JSON.parse(readFileSync(new URL('../../core/i18n/' + lang + '.json', import.meta.url)));
    const goto = async name => {
      const response = await page.goto(url + '/' + name + '.php?set_language=' + lang + '&subscription_page=all');
      assert.equal(response.status(), 200);
      assert.equal(new URL(page.url()).pathname, '/' + name + '.php');
      assert.equal(await page.locator('html').getAttribute('lang'), lang);
      assert.doesNotMatch(await page.content(), missing);
    };
    const label = key => page.evaluate(k => window.i18n[k], key);

    await goto('subscriptions');
    assert.equal(await page.evaluate(() => new Intl.DateTimeFormat(wallosLocale).resolvedOptions().locale),
      { en: 'en', zh_cn: 'zh-CN', zh_tw: 'zh-TW' }[lang]);
    const edit = page.locator('#subscriptions .subscription-container li.edit').first();
    assert.equal(await edit.getAttribute('title'), server.edit_subscription);
    await page.evaluate(() => fetchSubscriptions());
    assert.equal(await edit.getAttribute('title'), server.edit_subscription, 'partial refresh changed language');
    const preview = page.waitForRequest('**/endpoints/subscription/paid.php');
    await page.locator('[data-paid-action="mark"]').first().evaluate(button => button.click());
    assert.equal((await preview).postDataJSON().preview, true);
    const cancel = page.locator('dialog.paid-confirm [value="cancel"]');
    assert.equal(await cancel.textContent(), server.cancel);
    assert.equal(await page.locator('dialog.paid-confirm [value="confirm"]').textContent(), await label('paid_mark'));
    await page.setViewportSize({ width: 320, height: 640 });
    const narrow = await page.locator('dialog.paid-confirm').evaluate(dialog => {
      const buttons = [...dialog.querySelectorAll('button')];
      const date = dialog.querySelector('time');
      return dialog.scrollWidth <= dialog.clientWidth &&
        buttons.every(b => b.scrollWidth <= b.clientWidth && b.offsetTop === buttons[0].offsetTop) &&
        (!date || date.getClientRects().length === 1);
    });
    assert(narrow, 'payment preview must fit a 320px viewport');
    await cancel.click();
    await page.locator('dialog.paid-confirm').waitFor({ state: 'detached' });
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.locator('#subscription-bulk-toolbar summary').evaluate(button => button.click());
    assert.equal(await page.locator('#subscription-bulk-select-page').textContent(),
      { en: 'Select current page', zh_cn: '选择当前页', zh_tw: '選取目前頁面' }[lang]);
    const messages = await page.evaluate(() => [
      getRequestQueueNoticeMessages('pending', 3).body,
      getRequestQueueNoticeMessages('pending', 1).title,
      getRequestQueueNoticeMessages('success').body,
    ]);
    assert(messages[0].includes('3'));
    for (const s of messages) {
      assert.doesNotMatch(s, /[%{]|Translation Missing/);
      assert.equal(/\p{Script=Han}/u.test(s), lang !== 'en');
    }

    await page.route('**/endpoints/logos/*', route => route.fulfill({ json: { success: true, results: [] } }));
    await goto('logos');
    assert.equal(await page.locator('#search-form select').getAttribute('aria-label'), server.source);
    await page.locator('#search').fill('no-matching-logo');
    await page.locator('#search-form input[type=submit]').click();
    await page.waitForFunction(() => document.getElementById('image-results').textContent);
    assert.equal(await page.locator('#image-results').textContent(), await label('no_results_found'));

    await goto('profile');
    // Simulate file metadata only. Never send an import request.
    await page.locator('#import-data-file').evaluate(input => {
      Object.defineProperty(input, 'files', { value: [{ size: 112 * 1024 * 1024 + 1 }] });
      input.dispatchEvent(new Event('change'));
    });
    const error = await page.locator('#errorToast').textContent();
    assert(error.includes((await label('import_data_too_large')).replace('{limit}', '112 MiB')));
    assert.doesNotMatch(error, missing);

    await goto('calendar');
    assert.equal(await page.locator('#calendarMonthSelect').getAttribute('aria-label'), server.month);
    assert.equal(await page.locator('#calendarYearSelect').getAttribute('aria-label'), server.year);

    for (const route of ['index', 'stats']) {
      await goto(route);
      const formulas = await page.locator('[data-metric-explanation]').evaluateAll(buttons =>
        buttons.map(button => {
          button.click();
          const title = document.getElementById('metric-explanation-title').textContent;
          const formula = document.getElementById('metric-explanation-formula').textContent;
          closeMetricExplanationModal();
          return { title, formula };
        }));
      assert(formulas.length > 0);
      for (const { title, formula } of formulas) {
        assert(formula && formula !== '-' && formula !== title, route + ': missing formula for ' + title);
        assert.equal(/\p{Script=Han}/u.test(formula), lang !== 'en', formula);
      }
    }

    await goto('admin');
    const audit = await page.evaluate(() => {
      renderAdminMaintenanceActionLogs([{ success: true }, { success: false }]);
      const statuses = Array.from(document.querySelectorAll('#adminMaintenanceActionLogs .maintenance-recommendation-badge'),
        node => node.textContent);
      const details = [0, 1].map(missing => {
        renderAdminSubscriptionImageAuditSummary({ missing_original_rows: missing });
        return document.getElementById('adminSubscriptionImageAuditSummary').textContent;
      });
      return { statuses, details };
    });
    assert.deepEqual(audit.statuses, [server.maintenance_action_success, server.maintenance_action_failed]);
    assert(audit.details[0].includes(server.subscription_image_audit_health_ok_detail));
    assert(audit.details[1].includes(server.subscription_image_audit_health_problem_detail));
    for (const route of ['settings', 'agent', 'about']) await goto(route);
    await context.close();
    console.log('[OK] Interactive translations:', lang, 'with browser locale', browserLanguage);
  }

  // The English base travels with the UI bundle, even when the optional locale request fails.
  const { context, page } = await openContext('zh-CN');
  let interrupted = false;
  await page.route('**/scripts/i18n/zh_cn.js*', route => {
    interrupted = true;
    return route.abort();
  });
  await page.goto(url + '/subscriptions.php?set_language=zh_cn&subscription_page=all');
  assert(interrupted);
  await page.locator('[data-paid-action="mark"]').first().evaluate(button => button.click());
  const button = page.locator('dialog.paid-confirm [value="cancel"]');
  assert.equal(await button.textContent(), 'Cancel');
  await button.click();
  await context.close();
  assert.deepEqual(problems, []);
  console.log('[OK] English fallback when the optional language request fails');
} finally {
  await browser.close();
}
