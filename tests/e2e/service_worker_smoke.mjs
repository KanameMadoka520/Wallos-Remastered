#!/usr/bin/env node
// Exercise a real controlling worker, including a second load with the network offline.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { chromium } from "playwright";

const base = new URL(process.env.WALLOS_UPSTREAM_TEST_URL);
const fixture = JSON.parse(await readFile(process.env.WALLOS_UPSTREAM_FIXTURE_FILE, "utf8"));
assert.equal(base.hostname, "127.0.0.1");
assert.equal(fixture.username, "agent-ui-test");
const browser = await chromium.launch({ headless: true });
try {
  const context = await browser.newContext({ baseURL: base.href, serviceWorkers: "allow" });
  const page = await context.newPage();
  const errors = [];
  page.on("pageerror", e => errors.push(e.message));
  // Activation can finish cache cleanup slightly after the controller changes.
  await page.goto("/login.php");
  await page.evaluate(async () => {
    await caches.open("pages-cache-obsolete");
    await caches.open("static-cache-v23");
    await caches.open("logos-cache-v23");
    await caches.open("unrelated");
  });
  const login = await context.request.post("/login.php", {
    form: { username: fixture.username, password: fixture.password }
  });
  assert(login.ok());
  await page.goto("/subscriptions.php");
  await page.waitForFunction(() => !!navigator.serviceWorker.controller, null, { timeout: 10000 });
  const retired = ["pages-cache-obsolete", "static-cache-v23", "logos-cache-v23"];
  await page.evaluate(async retired => {
    const deadline = performance.now() + 10000;
    while ((await caches.keys()).some(name => retired.includes(name))) {
      if (performance.now() >= deadline) throw new Error("Old Wallos caches survived activation");
      await new Promise(resolve => setTimeout(resolve, 50));
    }
  }, retired);
  const status = await page.evaluate(async () => window.WallosClientCache.status());
  assert(status.serviceWorkerResponse?.success);
  assert(status.cacheNames.includes("unrelated"));
  assert(status.cacheNames.every(name => !retired.includes(name)));
  const store = status.serviceWorkerResponse.currentCaches.static;
  const path = await page.evaluate(() => document.querySelector('script[src*="ledger.js?v="]').src);
  const check = await page.evaluate(async path => {
    const reply = await fetch(path);
    const bytes = await reply.arrayBuffer();
    return { status: reply.status, size: bytes.byteLength, policy: reply.headers.get("cache-control") };
  }, path);
  assert.equal(check.status, 200);
  assert(check.size > 10000);
  assert.match(check.policy, /immutable/);
  const size = await page.evaluate(async ([store, path]) => {
    const cache = await caches.open(store);
    for (let i = 0; i < 50; i++) {
      const match = await cache.match(path);
      if (match) return (await match.arrayBuffer()).byteLength;
      await new Promise(resolve => setTimeout(resolve, 50));
    }
    return 0;
  }, [store, path]);
  assert.equal(size, check.size, "worker did not retain the complete asset");
  const range = await page.evaluate(async path => {
    const result = await fetch(path, { headers: { Range: "bytes=0-31" }, cache: "reload" });
    return [result.status, (await result.arrayBuffer()).byteLength];
  }, path);
  assert.deepEqual(range, [206, 32]);

  const other = path + "-future";
  const privatePaths = [
    "/subscriptions.php", "/login.php", "/api/agent/v1/index.php",
    "/endpoints/media/subscriptionimage.php?id=1",
    "/images/uploads/logos/subscription-media/example.png", "/custom.css"
  ];
  const inventory = await page.evaluate(async paths => {
    for (const address of paths) await (await fetch(address)).arrayBuffer();
    const keys = await caches.keys();
    const all = await Promise.all(keys.map(async key => (await caches.open(key)).keys()));
    return all.flat().map(request => new URL(request.url).pathname);
  }, privatePaths);
  for (const address of privatePaths) {
    assert(!inventory.includes(address.split("?")[0]), "private response entered CacheStorage");
  }
  // A normal HTTP cache hit can conceal a failed CacheStorage write.
  const cd = await context.newCDPSession(page);
  await cd.send("Network.enable");
  await cd.send("Network.clearBrowserCache");
  await context.setOffline(true);
  const offline = await page.evaluate(async paths => {
    return Promise.all(paths.map(async path => {
      try {
        const response = await fetch(path);
        return response.ok ? (await response.arrayBuffer()).byteLength : 0;
      } catch {
        return 0;
      }
    }));
  }, [path, other, ...privatePaths]);
  assert.equal(offline[0], check.size, "offline cached script is incomplete");
  assert(offline.slice(1).every(size => size === 0), "worker reused another version or private response");
  await context.setOffline(false);
  await page.evaluate(() => window.WallosClientCache.clear());
  const remaining = await page.evaluate(() => caches.keys());
  assert.deepEqual(remaining, ["unrelated"]);
  assert.deepEqual(errors, []);
  console.log("PASS: active service worker cache, upgrade, version isolation, offline and privacy checks");
} finally {
  await browser.close();
}
