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
  // Keep the first desktop row in the preload scanner. Images outside that
  // row remain lazy and should not be decoded when the list is initialized.
  const iconPolicy = await cards.evaluateAll(list => list.map(card =>
    [...card.querySelectorAll('.subscription-main img')].map(img => img.loading)));
  assert.ok(iconPolicy.some(row => row.length > 0));
  assert.ok(iconPolicy.every((row, i) => row.every(mode => mode === (i < 3 ? 'eager' : 'lazy'))));
  // A two-column desktop and a collapsed tablet can have similar card widths.
  // Compare the estimated extent with the same page fully laid out. Materialize
  // only this fixture and restore the normal rendering path before navigation.
  for (const width of [1440, 768]) {
    await page.setViewportSize({width, height: 900});
    if (width > 900) await page.locator('[data-subscription-columns="2"]').click();
    const drift = await page.evaluate(async () => {
      const root = document.getElementById('subscriptions');
      const settle = async () => {
        for (let i = 0; i < 6; i++) await new Promise(resolve => requestAnimationFrame(resolve));
        return root.getBoundingClientRect().height;
      };
      await document.fonts.ready;
      const before = await settle();
      const style = document.createElement('style');
      style.textContent = '#subscriptions .subscription { content-visibility: visible !important; }';
      document.head.append(style);
      const full = await settle();
      style.remove();
      await settle();
      return Math.abs(before / full - 1);
    });
    assert.ok(drift < 0.18, 'Unexpected scrollbar size change at ' + width + ': ' + drift);
  }
  await page.setViewportSize({width:1366,height:768});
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
  // Jump directly to distant rows, including a previous row after a reflow.
  // Leave three frames for layout, ResizeObserver delivery and the batched write.
  for (const [width, columns] of [[320, 1], [1366, 2], [1920, 3], [1440, 1]]) {
    await page.setViewportSize({width, height: 900});
    if (width > 900) await page.locator(`[data-subscription-columns="${columns}"]`).click();
    const geometry = await page.evaluate(async columns => {
      const cards = [...document.querySelectorAll('#subscriptions > .subscription-container')];
      const frame = () => new Promise(resolve => requestAnimationFrame(resolve));
      let visited = 0;
      const errors = [];
      for (const index of [0, 5, 6, 14, 53, 117, 118, 63, 8, 0]) {
        const card = cards[index];
        card.scrollIntoView({block:'center', behavior:'instant'});
        await frame();
        await frame();
        await frame();
        const rects = cards.map(c => c.getBoundingClientRect());
        const target = rects[index];
        if (target.top < innerHeight && target.bottom > 0) visited++;
        if (index === 0 && columns > 1) {
          // A deferred detail, image or font can increase the block size
          // before ResizeObserver can report a replacement span. The grid
          // must already have room during that very first layout.
          const padding = card.style.paddingBottom;
          card.style.paddingBottom = '175px';
          const grown = card.getBoundingClientRect();
          if (grown.height <= target.height || cards.slice(1, 7).some(next => {
            const box = next.getBoundingClientRect();
            return Math.min(grown.right, box.right) > Math.max(grown.left, box.left) + 1 &&
              Math.min(grown.bottom, box.bottom) > Math.max(grown.top, box.top) + 1;
          })) errors.push('overlap before the next observer callback');
          card.style.paddingBottom = padding;
        }
        rects.forEach((rect, i) => {
          if (rect.top >= innerHeight || rect.bottom <= 0) return;
          if (rect.left < -1 || rect.right > innerWidth+1) errors.push('width ' + i);
          if (rects.slice(i+1).some(other =>
            Math.min(rect.right, other.right) > Math.max(rect.left, other.left) + 1 &&
            Math.min(rect.bottom, other.bottom) > Math.max(rect.top, other.top) + 1)) {
            errors.push('overlap ' + i);
          }
        });
      }
      window.scrollTo({top:0, behavior:'instant'});
      return {visited, errors};
    }, columns);
    assert.deepEqual(geometry, {visited:10, errors:[]}, JSON.stringify({width,columns,geometry}));
  }
  // An old edit response cannot take over a new draft.
  assert.equal(await page.locator('#frequency option').count(), 1);
  let release;
  const gate = new Promise(resolve => { release = resolve; });
  let started;
  const pendingEdit = new Promise(resolve => { started = resolve; });
  await page.route('**/endpoints/subscription/get.php?*', async route => {
    const response = await route.fetch();
    started();
    await gate;
    await route.fulfill({response}).catch(() => {}); // expected abort on new draft
  }, {times:1});
  await cards.first().locator('.actions-expand').click();
  await cards.first().locator('.actions .edit').click();
  await pendingEdit;
  await page.locator('[data-subscription-action="open-add-subscription"]:visible').first().click();
  await page.locator('#subs-form #name').fill('Current draft');
  const replacements = page.locator('#replacement_subscription_id option');
  const setInactive = async value => {
    await page.locator('#subs-form label[for="inactive"]').click();
    assert.equal(await page.locator('#subs-form #inactive').isChecked(), value);
    assert.equal(await page.locator('#replacement_subscription_id').isVisible(), value);
  };
  assert.equal(await replacements.count(), 1);
  await setInactive(true);
  assert.equal(await replacements.count(), 120);
  assert.equal(await replacements.nth(1).textContent(), 'Account 001 & Tools');
  const selected = await replacements.nth(2).getAttribute('value');
  await page.locator('#replacement_subscription_id').selectOption(selected);
  await setInactive(false);
  await setInactive(true);
  assert.equal(await page.locator('#replacement_subscription_id').inputValue(), selected);
  assert.equal(await replacements.count(), 120);
  await setInactive(false);
  release();
  await page.waitForLoadState('networkidle');
  assert.equal(await page.locator('#subs-form #id').inputValue(), '');
  assert.equal(await page.locator('#subs-form #name').inputValue(), 'Current draft');
  assert.equal(await page.locator('#frequency option').count(), 366);
  assert.equal(await page.locator('#notify_days_before option[value="366"]').count(), 1);
  await page.locator('#subscription-form .close-form').click();
  await cards.first().locator('.actions-expand').click();
  await cards.first().locator('.actions .edit').click();
  await page.locator('#subscription-form.is-open').waitFor();
  assert.equal(await page.locator('#subs-form #id').inputValue(), await cards.first().getAttribute('data-id'));
  assert.equal(await page.locator('#frequency option').count(), 366);
  await page.locator('#subscription-form .close-form').click();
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
