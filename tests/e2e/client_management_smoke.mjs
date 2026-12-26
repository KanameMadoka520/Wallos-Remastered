// Requires the two-account disposable fixture from TestCreateFixture.
// Provider secrets are synthetic. This test never requests external delivery.
import {chromium} from 'playwright';
import fs from 'node:fs/promises';
import assert from 'node:assert/strict';
import {randomUUID} from 'node:crypto';

const base = new URL(process.env.WALLOS_UPSTREAM_TEST_URL);
const fixture = JSON.parse(await fs.readFile(process.env.WALLOS_UPSTREAM_FIXTURE_FILE, 'utf8'));
assert.equal(fixture.username, 'agent-ui-test');
assert.ok(['localhost','127.0.0.1'].includes(base.hostname));
const endpoint = p => new URL(p, base).href;
const browser = await chromium.launch({ headless:true });
try {
  const page = await browser.newPage({serviceWorkers:'block', viewport:{width:1440,height:940}});
  page.setDefaultTimeout(7500);
  const errors = [];
  page.on('pageerror', e => errors.push(e.message));
  const owner = fixture.sessions['1'];
  await page.context().addCookies([{url:base.href,name:'PHPSESSID',value:owner.id}]);
  const login = await page.request.post(endpoint('api/users/login.php'),{
    data:{username:fixture.username,password:fixture.password}, headers:{'User-Agent':'Fixture Wallos Client'}
  });
  assert.equal(login.status(), 200);
  const key = (await login.json()).api_key;
  const headers = {Authorization:'Bearer '+key};
  const get = method => page.request.get(endpoint('api/'+method+'.php'), {headers});
  const read = async method => {
    const response = await get(method);
    assert.equal(response.status(),200,method);
    return response.json();
  };
  assert.equal((await read('users/get_user')).user.username, fixture.username);
  const token=(await read('users/get_calendar_token')).token;
  const validFeed = () => page.request.get(endpoint('api/subscriptions/get_ical_feed.php?token='+encodeURIComponent(token)));
  assert.equal((await validFeed()).status(),200);
  const submit = async (control, suffix) => {
    const [response] = await Promise.all([
      page.waitForResponse(r => r.url().endsWith(suffix) && r.request().method()==='POST'),
      control.click()
    ]);
    assert.equal(response.status(),200,suffix);
  };
  const secret=randomUUID().replaceAll('-','');
  await page.goto(endpoint('settings.php'));
  const search=page.locator('#settings-logos');
  await search.locator('#image-provider-key').fill(secret);
  await submit(search.locator('[type="submit"]'),'settings/google_search.php');
  await search.locator('#image-provider-remove').waitFor();
  assert.equal((await read('logos/get_search_settings')).google_configured,true);
  await page.reload();
  assert.equal((await page.content()).includes(secret),false);
  assert.equal(await page.locator('[data-logo-catalog-source="payment"] option[value="google"]').count(),1);
  await submit(search.locator('#image-provider-remove'),'settings/google_search.php');
  assert.equal((await read('logos/get_search_settings')).google_configured,false);
  await page.goto(endpoint('admin.php'));
  const field=page.locator('#instance-telegram_bot_token');
  await field.fill('12:'+secret);
  const save=page.locator('#admin-providers [type="submit"]').first();
  await submit(save,'admin/savenotificationproviders.php');
  const readSettings = async () => (await read('admin/get_admin_settings')).admin_settings;
  assert.equal((await readSettings()).telegram_bot_token,'********');
  await page.reload();
  assert.equal((await page.content()).includes(secret),false);
  assert.equal(await field.inputValue(),'');
  await page.locator('label[for="clear-telegram_bot_token"]').click();
  assert.ok(await page.locator('#clear-telegram_bot_token').isChecked());
  await submit(save,'admin/savenotificationproviders.php');
  assert.equal((await readSettings()).telegram_bot_token,'');
  const job=page.locator('[onclick*="updatenextpayment"]');
  await submit(job,'cronjobs/updatenextpayment.php');
  await page.waitForFunction(()=>document.querySelector('#cronjobResult').value.trim().length>0);
  await page.goto(endpoint('calendar.php'));
  assert.equal(await page.locator('[data-action="revoke"]:not([hidden])').count(),1);
  await page.goto(endpoint('profile.php'));
  assert.equal((await page.content()).includes(key),false);
  assert.match(await page.locator('#profile-devices').textContent(),/Fixture Wallos Client/);
  const button=page.locator('[data-revoke-device]').first();
  const id=await button.getAttribute('data-revoke-device');
  const foreign=fixture.sessions['2'];
  const anon=await browser.newContext();
  await anon.addCookies([{url:base.href,name:'PHPSESSID',value:foreign.id}]);
  const denied=await anon.request.post(endpoint('endpoints/user/revoke_device.php'),{headers:{'X-CSRF-Token':foreign.csrf},data:{id:Number(id)}});
  assert.equal(denied.status(),404);
  await anon.close();
  assert.equal((await get('users/get_user')).status(),200);
  await submit(button,'user/revoke_device.php');
  await page.locator('[data-empty-devices]').waitFor();
  assert.equal((await get('users/get_user')).status(),401);
  assert.equal((await validFeed()).status(),401);
  assert.deepEqual(errors,[]);
  console.log('PASS: app login, ownership, revocation, calendar isolation, provider UI and admin maintenance.');
} finally {
  await browser.close();
}
