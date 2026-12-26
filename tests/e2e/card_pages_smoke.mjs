#!/usr/bin/env node
import {chromium} from 'playwright';
import fs from 'node:fs/promises';
import assert from 'node:assert/strict';

const base = process.env.WALLOS_UPSTREAM_TEST_URL;
const fixture = JSON.parse(await fs.readFile(process.env.WALLOS_UPSTREAM_FIXTURE_FILE, 'utf8'));
assert.equal(fixture.username, 'agent-ui-test');
const browser = await chromium.launch({headless:true});
try {
  const page = await browser.newPage({viewport:{width:1366,height:768},serviceWorkers:'block'});
  await page.context().addCookies([{name:'PHPSESSID',value:fixture.sessions['1'].id,url:base}]);
  const errors = [];
  page.on('pageerror', err => errors.push(err.name));
  page.on('response', r => { if (r.url().startsWith(base) && r.status() >= 400) errors.push(r.status()); });
  const cards = page.locator('#subscriptions .subscription-container');
  const top = page.locator('.card-pager').first();
  const match = async (count, position) => {
    await page.waitForFunction(([count,position]) => {
      const current = document.querySelector('.card-pager [data-card-position]');
      return current?.textContent === position &&
        document.querySelectorAll('#subscriptions .subscription-container').length === count &&
        !document.querySelector('#subscriptions[aria-busy]');
    }, [count,position], {timeout:8000});
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth+1),true);
  };
  const names = () => cards.locator('.subscription[data-name]').evaluateAll(nodes => nodes.map(n => n.dataset.name));
  await page.goto(base + '/subscriptions.php?set_language=zh_cn');
  await page.waitForFunction(() => window.WallosSubscriptionsReady);
  await match(48,'1 / 3');
  const first = await names();
  assert(first[0].includes('& Tools'));
  assert.equal(await page.evaluate(() => canReorderSubscriptions()),false);
  await top.locator('[data-card-nav=next]').click();
  await match(48,'2 / 3');
  const second = await names();
  await page.setViewportSize({width:320,height:820});
  await page.locator('.card-pager').last().locator('[data-card-nav=next]').click();
  await match(23,'3 / 3');
  const last = await names();
  assert.equal(new Set([...first,...second,...last]).size,119);
  const input = page.locator('#search');
  const pending = page.waitForRequest(r => r.method()==='POST' && r.url().includes('subscriptions/get.php'));
  await input.fill('Account 001 &');
  const sent = await pending;
  assert(!sent.url().includes('Account'), 'search term must not appear in URLs');
  await match(1,'1 / 1');
  assert.equal((await names())[0],'Account 001 & Tools');
  await input.fill('Account 1');
  await input.fill('Account 002');
  await input.fill('Account 118');
  await page.waitForFunction(() => document.querySelector('#subscriptions .subscription')?.dataset.name === 'Account 118 & Tools');
  await input.fill('Not found');
  await match(0,'1 / 1');
  await page.locator('.search .clear-search').first().click();
  await match(48,'1 / 3');
  await top.locator('[data-card-nav=mode]').click();
  await match(119,'1 / 1');
  assert.equal(await page.evaluate(() => canReorderSubscriptions()), true);
  await input.fill('Account 019');
  assert.equal(await page.locator('#subscriptions .subscription-container:visible').count(),1);
  await input.fill('');
  await top.locator('[data-card-nav=mode]').click();
  await match(48,'1 / 3');
  await page.setViewportSize({width:1440,height:900});
  await page.evaluate(() => setSortOption('price'));
  await page.waitForFunction(() => document.querySelector('#subscriptions .subscription')?.dataset.name === 'Account 119 & Tools');
  await match(48,'1 / 3');
  const legacy = await (await page.request.get(base+'/endpoints/subscriptions/get.php?format=json')).json();
  assert.equal(legacy.visible_count,119,'legacy fragments keep all cards');
  assert.deepEqual(errors,[]);
  console.log('PASS: 119 rows across 3 pages, full-list sort and search, narrow viewport, reorder, legacy fragment.');
} finally {
  await browser.close();
}
