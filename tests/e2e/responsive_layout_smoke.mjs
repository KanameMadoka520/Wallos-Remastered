#!/usr/bin/env node
// Renders only the disposable integration fixture.
import {chromium} from 'playwright';
import fs from 'node:fs/promises';
import assert from 'node:assert/strict';
const base = process.env.WALLOS_UPSTREAM_TEST_URL;
const fixture = JSON.parse(await fs.readFile(process.env.WALLOS_UPSTREAM_FIXTURE_FILE, 'utf8'));
assert.equal(fixture.username, 'agent-ui-test');
const browser = await chromium.launch({headless: true});
try {
  const ctx = await browser.newContext({serviceWorkers: 'block', reducedMotion: 'reduce'});
  await ctx.addCookies([{name:'PHPSESSID',value:fixture.sessions['1'].id,url:base}]);
  const page = await ctx.newPage();
  const errors = [];
  page.on('pageerror', e => errors.push(e.name));
  page.on('response', r => {
    if (r.url().startsWith(base + '/') && r.status() >= 400) errors.push([r.status(), new URL(r.url()).pathname]);
  });
  const settle = () => page.evaluate(async () => {
    await document.fonts.ready;
    await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  });
  const measureCards = async (label) => {
    const {overlap, count, visibleWidth, first, toolbar} = await page.evaluate(() => {
      const rect = e => e.getBoundingClientRect();
      const cards = [...document.querySelectorAll('#subscriptions > .subscription-container')].filter(e => e.offsetHeight > 0).map(rect);
      const overlap = cards.some((a,i) => cards.slice(i+1).some(b =>
        Math.min(a.right,b.right) - Math.max(a.left,b.left) > 1 &&
        Math.min(a.bottom,b.bottom) - Math.max(a.top,b.top) > 1));
      const toolbar = [...document.querySelectorAll('#main-actions .inline-row > button, [data-subscription-columns]')].every(e => {
        const r = rect(e);
        return r.width >= 24 && r.right <= innerWidth && r.left >= 0 && r.height < 116;
      });
      return {overlap, toolbar, count: cards.length, first: cards[0]?.top, visibleWidth: document.documentElement.scrollWidth <= innerWidth + 1};
    });
    assert(count >= 9 && visibleWidth && !overlap && toolbar && first < 465, JSON.stringify({label, count, visibleWidth, overlap, toolbar, first}));
  };
  const sheetsByPage = {
    subscriptions: ['subscription-layout', 'subscription-management', 'logo-catalog-search'],
    settings: ['ai-category-translation', 'webpush-settings', 'logo-catalog-search'],
    agent: ['agent'],
  };
  // Check both the deployed bundle and its exact cascade order. A missing
  // source or a duplicate unbundled stylesheet must fail independently.
  const verified = new Set();
  const measureStyles = async path => {
    const names = [...Object.keys(sheetsByPage), ...Object.values(sheetsByPage).flat()];
    const actual = await page.evaluate(names => {
      return [...document.querySelectorAll('link[rel="stylesheet"]')].flatMap(link => {
        const name = new URL(link.href).pathname.split('/').pop().replace(/\.css$/, '');
        return names.includes(name) ? [[name, document.head.contains(link), !!link.sheet, link.href]] : [];
      });
    }, names);
    assert.deepEqual(actual.map(row => row.slice(0, 3)), sheetsByPage[path] ? [[path, true, true]] : [],
      path + ' loads its page styles once, in the head, before rendering the body');
    if (!actual.length || verified.has(path)) return;
    const response = await page.request.get(actual[0][3]);
    assert(response.ok(), path + ' stylesheet served');
    const files = await Promise.all(sheetsByPage[path].map(name =>
      fs.readFile(new URL('../../styles/' + name + '.css', import.meta.url), 'utf8')));
    assert((await response.text()) === files.join('\n'), path + ' page styles retain exact source and cascade order');
    verified.add(path);
  };
  // Observe the actual response while the parser is still inside the mobile
  // toolbar. Its last DOM child is the first visual row. Rendering the earlier
  // children mid-parse can move a visible button out from under a pointer.
  const interrupted = await ctx.newPage();
  await interrupted.setViewportSize({width:390, height:844});
  let unblock;
  const gate = new Promise(resolve => { unblock = resolve; });
  try {
    interrupted.on('pageerror', e => errors.push(e.name));
    await interrupted.route('**/subscriptions.php', async route => {
      const response = await route.fetch();
      const html = await response.text();
      const marker = '<div class="top-actions">';
      const probe = 'window.__partialToolbar = getComputedStyle(document.querySelector("#main-actions > .inline-row")).visibility;';
      await route.fulfill({response, body:html.replace(marker, '<script>' + probe + '</script>' + marker)});
    });
    await interrupted.route(/\/(?:webfonts\/|scripts\/ledger\.js)/, async route => {
      await gate;
      await route.continue();
    });
    await interrupted.goto(base + '/subscriptions.php', {waitUntil:'commit'});
    await interrupted.locator('#subscriptions .subscription-container').first().waitFor({state:'visible'});
    const paint = await interrupted.evaluate(() => {
      const visible = q => {
        const node = document.querySelector(q);
        return node.getBoundingClientRect().height > 0 && getComputedStyle(node).visibility === 'visible';
      };
      return {
        partial:window.__partialToolbar,
        controls:visible('#main-actions > .inline-row') && visible('#search'),
        ready:!!window.WallosSubscriptionsReady,
        preloads:[...document.querySelectorAll('link[rel="preload"][as="font"]')].map(e => e.parentNode.nodeName),
        style:!!document.head.querySelector('link[href*="styles/subscriptions.css?"]')?.sheet,
        strings:!!window.subscriptionBulkStrings?.title,
      };
    });
    assert.deepEqual(paint, {
      partial:'hidden',controls:true,ready:false,preloads:['BODY','BODY'],style:true,strings:true,
    }, 'the complete toolbar and styled cards render before deferred code and fonts');
    unblock();
    await interrupted.waitForFunction(() => window.WallosSubscriptionsReady);
    await interrupted.evaluate(() => document.fonts.ready);
    await interrupted.locator('#subscription-bulk-toolbar summary').click();
    await interrupted.locator('#subscription-bulk-panel').waitFor({state:'visible'});
  } finally {
    unblock();
    await interrupted.close();
  }
  let checks = 0;
  for (const language of ['zh_cn','en']) {
    await page.setViewportSize({width:1366, height:768});
    await page.goto(base + '/subscriptions.php?set_language=' + language);
    await page.waitForFunction(() => window.WallosSubscriptionsReady);
    await measureStyles('subscriptions');
    await page.locator('[data-subscription-columns="3"]').click();
    await settle();
    // Load the HTML before the layout script. This exercises the fallback grid
    // used on slow networks as well as native layouts with scripting disabled.
    const slow = await browser.newPage({javaScriptEnabled: false, viewport:{width:1366,height:768}});
    await slow.context().addCookies([{name:'PHPSESSID',value:fixture.sessions['1'].id,url:base}]);
    await slow.goto(base + '/subscriptions.php');
    const before = await slow.locator('#subscriptions .subscription-container').first().boundingBox();
    const below = await slow.locator('#subscriptions .subscription-container').nth(3).boundingBox();
    assert(below.y >= before.y + before.height - 1, 'pre-script content must not stack in an 8px track');
    await slow.close();
    for (const width of [320,390,768,930,1024,1280,1366,1440,1920]) {
      await page.setViewportSize({width,height:900});
      await settle();
      await measureCards(language + '/' + width);
      checks++;
    }
    await page.locator('#subscriptions > .subscription-container').first().evaluate(e => {
      const block = document.createElement('div');
      block.style.height = '360px';
      e.append(block);
    });
    await settle();
    await measureCards(language + '/late resize');
    for (const path of ['admin','settings','profile','calendar','stats','agent','logos']) {
      await page.setViewportSize({width:320,height:844});
      await page.goto(base + '/' + path + '.php?set_language=' + language);
      await measureStyles(path);
      await settle();
      const overflow = await page.evaluate(() => {
        if (document.documentElement.scrollWidth <= innerWidth + 1) return null;
        const elements = [...document.querySelectorAll('.page-content *, .page-content')].filter(e => e.getBoundingClientRect().right > innerWidth + 1);
        return elements.slice(0, 10).map(e => [e.tagName, e.id, e.classList[0], e.parentElement.classList[0], Math.ceil(e.getBoundingClientRect().right)]);
      });
      assert(!overflow, language + '/' + path + ' fits at 320px ' + JSON.stringify(overflow));
      checks++;
    }
  }
  assert.deepEqual(errors, []);
  console.log('PASS:', checks, 'responsive layout checks plus partial toolbar, delayed fonts, slow load and late card resizing.');
} finally {
  await browser.close();
}
