#!/usr/bin/env node
// Only tests/run.py supplies a new installation. Never point at a live server.
import {chromium} from 'playwright';
import assert from 'node:assert/strict';
import {randomUUID} from 'node:crypto';
const base = process.env.WALLOS_NEW_TEST_URL || '';
assert.match(base, /^http:\/\/127\.0\.0\.1:\d+$/);
const browser = await chromium.launch({headless: true});
try {
  const page = await browser.newPage({viewport: {width: 1366, height: 768}, serviceWorkers: 'block'});
  const errors = [];
  page.on('pageerror', error => errors.push(error.name));
  // A page can fit the viewport while a form clips one of its own children.
  let checkedLayouts = 0;
  async function checkPublicLayout(path) {
    for (const language of ['zh_cn', 'en', 'ar', 'de']) {
      const response = await page.goto(base + '/' + path + '.php?set_language=' + language);
      assert(response.ok() && new URL(page.url()).pathname === '/' + path + '.php');
      const picker = page.locator('.public-page-language-switcher-inline select');
      assert.equal(await picker.inputValue(), language);
      for (const width of [320, 390, 768, 1024, 1366]) {
        await page.setViewportSize({width, height: 812});
        const problems = await page.evaluate(async () => {
          await document.fonts.ready;
          await new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done)));
          const errors = [];
          const frame = document.querySelector('.public-auth-panel-frame').getBoundingClientRect();
          const fields = document.querySelectorAll('.public-auth-form input, .public-auth-form select, .public-auth-form .button, .public-page-language-switcher-inline');
          for (const field of fields) {
            const b = field.getBoundingClientRect();
            if (!b.width || !b.height) continue;
            if (b.left < frame.left - 1 || b.right > frame.right + 1 || b.left < -1 || b.right > innerWidth + 1) {
              errors.push(field.id || field.className || field.tagName);
            }
          }
          if (document.documentElement.scrollWidth > innerWidth + 1) errors.push('document');
          return errors;
        });
        assert.deepEqual(problems, [], path + '/' + language + ' at ' + width + 'px: ' + problems.join(' '));
        checkedLayouts++;
      }
    }
  }
  const options = async () => (await page.request.get(base + '/api/users/login_options.php')).json();
  const first = await options();
  assert(first.success && first.registration && first.no_users, 'refuse registration on an existing installation');
  await page.goto(base);
  await page.waitForURL(/registration\.php/);
  await checkPublicLayout('registration');
  const blocked = await browser.newPage({serviceWorkers: 'block'});
  blocked.on('pageerror', error => errors.push(error.name));
  await blocked.addInitScript(() => {
    for (const storage of ['localStorage', 'sessionStorage']) {
      Object.defineProperty(window, storage, {get() { throw new DOMException('Denied', 'SecurityError'); }});
    }
  });
  await blocked.goto(base + '/registration.php?set_language=en');
  await Promise.all([blocked.waitForEvent('load'), blocked.locator('#public-page-language').selectOption('zh_cn')]);
  assert.equal(await blocked.locator('#registration-language').inputValue(), 'zh_cn');
  await blocked.close();
  // Capture the data before registration.js consumes it on the next load.
  await page.addInitScript(() => {
    if (location.pathname === '/registration.php') {
      window.savedDraft = JSON.parse(sessionStorage.getItem('wallos.registration.language'));
    }
  });
  const fields = {username: 'fresh-owner', email: 'demo@example.invalid', firstname: 'Fresh', lastname: 'Owner', password: randomUUID()};
  for (const [name, value] of Object.entries({...fields, confirm_password: fields.password})) {
    await page.locator('#' + name).fill(value);
  }
  await page.locator('#currency').selectOption({value: 'CNY'});
  for (const language of ['en', 'zh_cn']) {
    await Promise.all([page.waitForEvent('load'), page.locator('#public-page-language').selectOption(language)]);
    assert.equal(await page.locator('#registration-language').inputValue(), language);
    assert(!page.url().includes('set_language'));
    const expected = {username: fields.username, firstname: fields.firstname, lastname: fields.lastname, email: fields.email, currency: 'CNY'};
    assert.deepEqual(await page.evaluate(() => window.savedDraft?.values), expected);
    for (const [field, value] of Object.entries(expected)) {
      assert.equal(await page.locator('#' + field).inputValue(), value);
    }
    assert(await page.evaluate(() => !sessionStorage.getItem('wallos.registration.language') &&
      !['username','email','firstname','lastname','currency','password','confirm_password'].some(id => localStorage.getItem(id))));
    for (const field of ['password', 'confirm_password']) {
      assert.equal(await page.locator('#' + field).inputValue(), '');
      await page.locator('#' + field).fill(fields.password);
    }
  }
  console.log('PASS: one-use registration draft, no shared fields or saved passwords, storage denied.');
  await page.locator('input[type="submit"]').click();
  await page.waitForURL(/login\.php\?registered=true/);
  const installed = await options();
  assert(!installed.no_users && !installed.registration, 'after first login the registration policy applies');
  await checkPublicLayout('passwordreset');
  await checkPublicLayout('login');
  await page.goto(base + '/login.php?set_language=zh_cn');
  console.log('PASS:', checkedLayouts, 'public form layouts including RTL and narrow frame clipping.');
  await page.locator('#username').fill(fields.username);
  await page.locator('#password').fill(fields.password);
  await page.locator('input[type="submit"]').click();
  await page.waitForURL(/index\.php/);
  assert.equal((await page.locator('#user').textContent()).trim(), fields.username);
  const response = await page.goto(base + '/admin.php');
  assert.equal(response.status(), 200);
  assert(await page.locator('#admin-users').count(), 'first account can administer its instance');
  await page.goto(base + '/subscriptions.php');
  await page.locator('.empty-page [data-subscription-action="open-add-subscription"]').click();
  await page.locator('#subscription-form.is-open').waitFor();
  await page.locator('#subscription-form #name').fill('First subscription');
  await page.locator('#subscription-form #price').fill('15');
  const categories = page.locator('#category');
  const none = await categories.getAttribute('data-empty-category');
  assert(Number(none)>0, 'seeded fallback category');
  await page.locator('#category-picker-toggle').click();
  const fallback = page.locator('#category-picker-panel input[value="'+none+'"]');
  const choice = page.locator('#category-picker-panel input:not([value="'+none+'"])').first();
  await fallback.check();
  await choice.check();
  assert(!(await fallback.isChecked()), 'a real category replaces the fallback');
  await fallback.check();
  assert(!(await choice.isChecked()), 'the fallback clears other categories');
  await page.keyboard.press('Escape');
  const select = page.locator('#subscription-form select[name="currency_id"]');
  assert.match(await select.locator('option:checked').innerText(),/CNY|¥|人民币/);
  await page.locator('#start_date').fill(new Date().toISOString().slice(0, 10));
  await page.locator('#next_payment').fill(new Date(Date.now() + 28 * 86400000).toISOString().slice(0, 10));
  const invalid = await page.locator('#subs-form :invalid').evaluateAll(fields => fields.map(f => f.id));
  assert.deepEqual(invalid, [], 'all other required fields have valid first-use defaults');
  await page.locator('#save-button').click();
  await page.locator('#subscriptions .subscription-container').first().waitFor({timeout:10000});
  await page.reload();
  assert.equal(await page.locator('#subscriptions .subscription-container').count(), 1);
  assert.deepEqual(errors, []);
  console.log('PASS: new installation, first account, registration policy, sign-in, admin access and first persisted subscription.');
} finally {
  await browser.close();
}
