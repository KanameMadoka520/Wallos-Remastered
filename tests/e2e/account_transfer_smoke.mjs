// An isolated fixture only. Profile import replaces an account's data.
import {chromium} from 'playwright';
import fs from 'node:fs/promises';
import assert from 'node:assert/strict';

const base = new URL(process.env.WALLOS_UPSTREAM_TEST_URL);
const fixture = JSON.parse(await fs.readFile(process.env.WALLOS_UPSTREAM_FIXTURE_FILE, 'utf8'));
assert.equal(fixture.username, 'agent-ui-test');
assert.ok(['localhost','127.0.0.1'].includes(base.hostname));
const endpoint = p => new URL(p, base).href;
const browser = await chromium.launch({headless:true});
try {
  const page = await browser.newPage({serviceWorkers:'block', viewport:{width:1440,height:940}});
  page.setDefaultTimeout(7500);
  const errors = [];
  page.on('pageerror', e => errors.push(e.message));
  const owner = fixture.sessions['1'];
  await page.context().addCookies([{url:base.href,name:'PHPSESSID',value:owner.id}]);
  await page.goto(endpoint('profile.php'));
  const manifest = await page.request.get(endpoint('manifest.php'));
  assert.equal((await manifest.json()).display, 'standalone');
  async function download() {
    const [file] = await Promise.all([
      page.waitForEvent('download'), page.locator('#export-data').click()
    ]);
    const doc = JSON.parse(await fs.readFile(await file.path(), 'utf8'));
    assert.equal(doc.format, 'wallos-user-data');
    assert.equal(doc.version, 1);
    assert.ok(!JSON.stringify(doc).includes(fixture.password));
    assert.ok(!JSON.stringify(doc).includes('api_key'));
    return doc;
  }
  async function replace(doc, pass, status) {
    const confirming = page.waitForEvent('dialog').then(async dialog => {
      assert.equal(dialog.type(), 'confirm');
      assert.ok(dialog.message().length > 20);
      await dialog.accept();
    });
    const [chooser] = await Promise.all([page.waitForEvent('filechooser'), page.locator('#import-data').click()]);
    await chooser.setFiles({name:'wallos.json',mimeType:'application/json',buffer:Buffer.from(JSON.stringify(doc))});
    await confirming;
    await page.locator('#confirm-credential').fill(pass);
    const [reply] = await Promise.all([
      page.waitForResponse(r => r.url().endsWith('user/import_data.php') && r.request().method()==='POST'),
      page.locator('#account-confirm [type="submit"]').click()
    ]);
    assert.equal(reply.status(),status);
    if(status===200) assert.equal((await reply.json()).success,true);
    else await page.reload();
  }
  const doc = await download();
  assert.equal(doc.subscriptions.length,9);
  const original = doc.subscriptions[0].name;
  doc.subscriptions[0].name='Portable <test> & 试用';
  await replace(doc, 'wrong-password', 403);
  assert.equal((await download()).subscriptions[0].name,original);
  const broken=structuredClone(doc);
  broken.subscriptions.at(-1).next_payment='not-a-date';
  await replace(broken, fixture.password, 400);
  assert.equal((await download()).subscriptions[0].name,original);
  await Promise.all([page.waitForEvent('load'),replace(doc, fixture.password, 200)]);
  const saved = await download();
  assert.equal(saved.subscriptions.length,9);
  assert.ok(saved.subscriptions.some(s=>s.name===doc.subscriptions[0].name));
  const post = async (action, account='1') => {
    const {id,csrf}=fixture.sessions[account];
    return page.request.post(endpoint('endpoints/admin/systemmaintenance.php'),{
      headers:{'X-CSRF-Token':csrf,Origin:base.origin,Cookie:'PHPSESSID='+id},data:{action}
    });
  };
  assert.equal((await post('run_sqlite_maintenance','2')).status(),403);
  for(const action of ['check_sqlite_indexes','scan_subscription_images','run_sqlite_maintenance','check_sqlite_indexes']) {
    const response=await post(action);
    assert.equal(response.status(),200,action);
    const data=await response.json();
    assert.equal(data.success,true,action);
    if (action==='check_sqlite_indexes') assert.equal(data.index_health.success,true);
    if (action==='scan_subscription_images') assert.equal(data.audit.orphan_files,0);
    if (action==='run_sqlite_maintenance') assert.equal(data.result.success,true);
  }
  assert.equal((await download()).subscriptions.length,9);
  assert.deepEqual(errors,[]);
  console.log('PASS: account file download, identity, atomic replacement, manifest, maintenance isolation, indexes and compaction.');
} finally {
  await browser.close();
}
