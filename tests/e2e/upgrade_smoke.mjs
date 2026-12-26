#!/usr/bin/env node
// Only seed disposable integration records; never authenticate a real account.
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import { chromium } from 'playwright';

const base = process.env.WALLOS_UPSTREAM_TEST_URL || 'http://127.0.0.1:18284';
const fixture = JSON.parse(await fs.readFile(process.env.WALLOS_UPSTREAM_FIXTURE_FILE, 'utf8'));
const key = JSON.parse(await fs.readFile(process.env.WALLOS_AGENT_TEST_KEY_FILE, 'utf8')).token;
const browser = await chromium.launch({ headless: true });
let checks = 0;
const check = (condition, label) => { assert(condition, label); checks++; console.log('[OK]', label); };
const requestId = () => `upgraded-${crypto.randomUUID()}`;

try {
  const context = await browser.newContext({ serviceWorkers: 'block' });
  await context.addCookies([{ name: 'PHPSESSID', value: fixture.sessions['1'].id, url: base }]);
  const tool = async (name, args = {}) => {
    const response = await context.request.post(base + '/api/agent/v1/index.php', {
      headers: { Authorization: 'Bearer ' + key }, data: { tool: name, arguments: args },
    });
    assert.equal(response.status(), 200, name);
    const body = await response.json();
    assert(body.success, name);
    return body.result;
  };
  assert.equal((await tool('wallos_context')).account.username, 'agent-ui-test', 'Refuse writes outside disposable fixture');
  const today = new Intl.DateTimeFormat('sv-SE', {timeZone: 'Asia/Shanghai'}).format(new Date());
  const name = 'Studio & reports ' + crypto.randomUUID().slice(0, 5);
  const pageRef = (await tool('wallos_references_save', {
    kind: 'subscription_pages', data: {name: 'Group ' + crypto.randomUUID().slice(0, 6), color:'#427ebd'}, request_id:requestId(),
  })).reference.id;
  const sub = (await tool('wallos_subscriptions_create', {
    data: {name, price: 18.65, currency_id:100, start_date:today, next_payment:today,
      cycle:3, frequency:1, category_id:100, payer_user_id:100, payment_method_id:100,
      subscription_page_id:pageRef, auto_renew:false}, request_id:requestId(),
  })).subscription;
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  page.setDefaultTimeout(7500);
  const goto = async path => {
    await page.goto(base + '/' + path, {waitUntil:'networkidle'});
    assert(!page.url().includes('login.php'), 'Authentication required');
  };
  const locator = q => page.locator(q);
  const testWidth = async width => {
    await page.setViewportSize({width, height:width < 700 ? 812 : 900});
    await page.waitForTimeout(300);
    check(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth+1), 'no page overflow at ' + width);
  };
  await goto('subscriptions.php?subscription_page=' + pageRef);
  check(await locator(`[data-page-filter="${pageRef}"] .page-color-dot`).count() === 1, 'MCP page color is visible on the web');
  const folderTotal = locator(`[data-page-filter="${pageRef}"] .page-monthly`);
  check((await folderTotal.innerText()).includes("18.65"), "full folder total is shown before filtering");
  await testWidth(320);
  const tabList = locator('#subscription-page-tabs');
  const endTab = tabList.locator('[data-page-filter="unassigned"]');
  const arrows = locator('.folder-scroll');
  check(await arrows.last().isVisible(), 'narrow folder strip exposes scroll buttons');
  const visibleTab = tab => tab.evaluate(e => {
    const rect = e.getBoundingClientRect();
    const parent = e.parentElement.getBoundingClientRect();
    return rect.left >= parent.left - 1 && rect.right <= parent.right + 1;
  });
  const activeTab = tabList.locator('.is-active');
  check(await visibleTab(activeTab), 'selected folder scrolls into view after resizing');
  await activeTab.focus();
  await page.keyboard.press('End');
  check(await visibleTab(endTab) && await endTab.evaluate(e => e === document.activeElement),
    'End key reveals last folder without changing the filter');
  await page.keyboard.press('Home');
  check(await visibleTab(tabList.locator('[data-page-filter="all"]')) && await arrows.first().isDisabled(),
    'Home key exposes first folder');
  // A browser can leave all but a sliver of a focused button outside the strip.
  const tabs = tabList.locator('[data-page-filter]');
  const total = await tabs.count();
  for (const [key, step] of [['Tab', 1], ['Shift+Tab', -1]]) {
    for (let n = 1; n < total; n++) {
      await page.keyboard.press(key);
      const tab = tabs.nth(step === 1 ? n : total - 1 - n);
      assert(await tab.evaluate(e => e === document.activeElement) && await visibleTab(tab),
        key + ' exposes focused folder ' + n + ' without selecting it');
    }
    check(await activeTab.getAttribute('data-page-filter') === String(pageRef),
      key + ' reveals each folder without changing the selected filter');
  }
  await page.keyboard.press('End');
  await testWidth(390);
  check(await visibleTab(endTab) && await endTab.evaluate(e => e === document.activeElement),
    'viewport resize preserves the focused folder');
  await testWidth(320);
  await page.keyboard.press('Home');
  await arrows.last().click();
  check(await tabList.evaluate(e => e.scrollLeft > 0) && await activeTab.getAttribute('data-page-filter') === String(pageRef),
    'scrolling the strip preserves the selected folder');
  await testWidth(1440);
  await locator('[data-subscription-action="open-pages-manager"]').click();
  const picker = locator(`[data-page-id="${pageRef}"] .page-color-picker`);
  check(await picker.getAttribute('data-color') === '#427ebd', 'manager loads the existing color');
  for (const width of [1366,390,1440]) {
    await testWidth(width);
    check(await picker.evaluate(e => e.getBoundingClientRect().right <= innerWidth), 'picker fits the dialog');
  }
  await picker.locator('input').fill('#244361');
  await locator(`[data-page-id="${pageRef}"] [data-subscription-action="save-page"]`).click();
  await page.waitForFunction(id => document.querySelector(`[data-page-filter="${id}"] .page-color-dot`)?.style.getPropertyValue('--page-color') === '#244361', pageRef);
  check((await tool('wallos_references_list', {kind:'subscription_pages'})).references?.some(p=>p.id === pageRef && p.color === '#244361'), 'web color edit visible to MCP');
  await locator('.close-form[data-subscription-action="close-pages-manager"]').click();
  const mark = locator(`[data-paid-action="mark"][data-subscription-id="${sub.id}"]`).first();
  const payments = async () => (await tool('wallos_payments_list', {subscription_id:sub.id})).payments;
  const preview = async button => {
    await button.click();
    await locator('dialog.paid-confirm').waitFor();
    check((await locator('dialog.paid-confirm').innerText()).includes('18.65'), 'confirmation shows effective amount');
  };
  await preview(mark);
  await locator('dialog.paid-confirm [value="cancel"]').click();
  check((await payments()).length === 0, 'cancelling never changes the ledger');
  await preview(mark);
  await locator('dialog.paid-confirm [value="confirm"]').click();
  await locator(`[data-paid-action="undo"][data-subscription-id="${sub.id}"]`).first().waitFor();
  check((await payments()).length === 1, 'card marks exactly one payment');
  await goto('calendar.php?month=' + Number(today.slice(5,7)) + '&year=' + today.slice(0,4));
  const tile = locator(`.calendar-subscription-title[data-subscription-id="${sub.id}"][data-occurrence="${today}"]`);
  check(await tile.count() === 1, 'one calendar tile per account, subscription and date');
  await tile.click();
  check((await locator('#subscriptionModalContent h3').innerText()).includes(name), 'calendar decodes subscription names once');
  await preview(locator('#calendar-paid-actions [data-paid-action="undo"]'));
  await Promise.all([page.waitForNavigation(),locator('dialog.paid-confirm [value="confirm"]').click()]);
  check((await payments()).length === 0, 'calendar undo removes just the marked payment');
  await locator('.export-ical').click();
  await locator('#subscriptions_calendar [data-action="rotate"]').click();
  await locator('#iCalendarUrl').waitFor();
  const url = new URL(await locator('#iCalendarUrl').inputValue());
  check(url.origin === new URL(base).origin && [...url.searchParams.keys()].join() === 'token' &&
    url.searchParams.get('token').startsWith('wcal_'), 'iCal link contains only its own credential');
  check((await context.request.get(url.href)).status() === 200, 'generated iCal URL loads');
  page.once('dialog', dialog => dialog.accept());
  await locator('#subscriptions_calendar [data-action="revoke"]').click();
  await locator('#iCalendarUrl').waitFor({state:'hidden'});
  check((await context.request.get(url.href)).status() === 401, 'revoked iCal URL fails');
  await goto('index.php');
  await locator(`.dashboard-subscription-trigger[data-subscription-id="${sub.id}"]`).first().click();
  await preview(locator('#details-paid-actions [data-paid-action="mark"]'));
  await locator('dialog.paid-confirm [value="cancel"]').click();
  check((await payments()).length === 0, 'dashboard preview is non-mutating');
  // A payment recorded without advancing the schedule is complete for this
  // due date. A subsequent filter or page switch must retain folder totals.
  const current = (await tool('wallos_subscriptions_get', {id:sub.id})).subscription;
  await tool('wallos_payments_create', {
    subscription_id:sub.id, expected_version:current.version, request_id:requestId(),
    data:{due_date:today,paid_at:today,amount_original:18.65,currency_id:100,payment_method_id:100},
  });
  const marked = await tool('wallos_subscriptions_overview', {payment_status:'paid',subscription_page_id:pageRef});
  check(marked.subscriptions.length === 1 && marked.subscriptions[0].id === sub.id,'MCP filters payments by exact due date');
  await goto('index.php');
  check(await locator('.upcoming-subscriptions [data-subscription-id="'+sub.id+'"]').count()===0, 'dashboard hides paid due date');
  await goto('subscriptions.php?subscription_page='+pageRef+'&paidStatus=paid');
  const currentCard = locator('#subscriptions .subscription[data-id="'+sub.id+'"]');
  check(await currentCard.locator('.subscription-due-paid').isVisible(), 'full page shows the current paid status');
  await locator('#filtermenu-button').click();
  await locator('[data-filter-submenu="paid_status"]').click();
  check(await locator('[data-paidstatus="paid"].selected').isVisible(), 'filter reflects the URL selection');
  await locator('[data-paidstatus="unpaid"]').click();
  await currentCard.waitFor({state:'detached'});
  check((await folderTotal.innerText()).includes("18.65"), 'AJAX keeps the full folder amount with no matching subscription');
  await locator('#clear-filters .filter-clear').click();
  await currentCard.locator('.subscription-due-paid').waitFor();
  check(await currentCard.count()===1, 'clearing payment filter restores one card');
  await goto('settings.php#settings-ai');
  await locator('#ai_profile').selectOption('0');
  await locator('#ai_profile_name').fill('Local mock profile');
  await locator('#ai_api_key').fill('NotARealSecretForTesting');
  await locator('#ai_model').fill('synthetic-model');
  await locator('#saveAiSettings').click();
  await page.waitForFunction(() => Number(document.querySelector('#ai_profile').value)>0);
  await page.reload({waitUntil:'networkidle'});
  check(! (await page.content()).includes('NotARealSecretForTesting') && await locator('#ai_api_key').inputValue()==='',
    'saved provider credential stays out of HTML');
  for (const width of [1920,1366,390]) await testWidth(width);
  page.once('dialog', dialog => dialog.accept());
  await locator('#deleteAiProfile').click();
  await page.waitForFunction(() => document.querySelector('#ai_profile').value === '0');
  check(errors.length === 0, 'no runtime errors ' + errors.join(', '));
  console.log('PASS:',checks,'upgrade browser checks.');
} finally {
  await browser.close();
}
