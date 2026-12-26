#!/usr/bin/env python3
"""Exercise Wallos client routes against a disposable loopback HTTP server."""
import base64
import hashlib
import hmac
import http.client
from http.cookies import SimpleCookie
import io
import json
import os
from pathlib import Path
import re
import secrets
import sqlite3
import time
from urllib.parse import parse_qs, urlencode, urlsplit
import zipfile

base = urlsplit(os.environ['WALLOS_UPSTREAM_TEST_URL'])
assert base.hostname == '127.0.0.1'
fixture = json.loads(Path(os.environ['WALLOS_UPSTREAM_FIXTURE_FILE']).read_text())
agent = json.loads(Path(os.environ['WALLOS_AGENT_TEST_KEY_FILE']).read_text())
path = Path(os.environ['WALLOS_FEATURE_TEST_DB'])
db = sqlite3.connect(path)
assert db.execute('SELECT username FROM user WHERE id=1').fetchone() == ('agent-ui-test',)
password = fixture['password']
key = None
requests = 0


def send_request(method, uri, data=None, headers=None):
    global requests
    client = http.client.HTTPConnection(base.hostname, base.port, timeout=20)
    try:
        client.request(method, uri, data, headers or {})
        response = client.getresponse()
        raw = response.read()
        requests += 1
        return response.status, response.headers, raw
    finally:
        client.close()


def api(route, args=None, *, credential=None, status=200):
    auth = key if credential is None else credential
    headers = {'Content-Type': 'application/json'}
    if auth:
        headers['Authorization'] = 'Bearer ' + auth
    code, meta, body = send_request('GET' if args is None else 'POST', '/api/' + route + '.php',
                            None if args is None else json.dumps(args).encode(), headers)
    assert 'Set-Cookie' not in meta, route
    result = json.loads(body)
    assert code == status and bool(result.get('success')) == (code == 200), (
        route, code, status, result.get('code'), result.get('message'))
    return result


def login(username=fixture['username']):
    return api('users/login', {'username': username, 'password': password}, credential='')['api_key']


def consent():
    session = fixture['sessions']['1']
    for valid in (False, True):
        verifier = secrets.token_urlsafe(32)
        challenge = base64.urlsafe_b64encode(hashlib.sha256(verifier.encode()).digest()).decode().rstrip('=')
        cookie = 'PHPSESSID=' + session['id']
        status, headers, raw = send_request('GET', '/app_login.php?challenge=' + challenge + '&state=state123',
                                    headers={'Cookie': cookie})
        assert status == 200
        flow = re.search(rb'name="flow" value="(\w+)"', raw).group(1).decode()
        jar = SimpleCookie()
        for header in headers.get_all('Set-Cookie'):
            jar.load(header)
        cookie += '; wallos_app=' + jar['wallos_app'].value
        data = urlencode({'flow': flow, 'csrf_token': session['csrf'], 'allow': '1'})
        code, meta, _ = send_request('POST', '/app_login.php', data, {
            'Cookie': cookie, 'Content-Type': 'application/x-www-form-urlencoded'})
        callback = urlsplit(meta.get('Location'))
        assert code in (302, 303) and callback.scheme == 'wallos' and callback.hostname == 'auth'
        query = parse_qs(callback.query)
        assert query['state'] == ['state123']
        args = {'code': query['code'][0], 'verifier': verifier}
        if valid:
            api('users/app_token', args, credential='')
        else:
            api('users/app_token', dict(args, verifier=secrets.token_urlsafe(32)), credential='', status=401)
        api('users/app_token', args, credential='', status=401)


def subscriptions():
    for method in ('status/version', 'users/get_user', 'settings/get_settings', 'users/get_avatars',
                   'categories/get_categories', 'payment_methods/get_payment_methods', 'folders/get_folders',
                   'currencies/get_currencies', 'household/get_household'):
        api(method)
    assert api('users/get_calendar_token')['token'] == api('users/get_calendar_token')['token']
    api('users/set_budget', dict(monthly_budget=300, yearly_budget=3600, use_custom_period=1,
                                budget_period_type='semimonthly', budget_period_anchor_date='2024-01-01',
                                budget_period_second_day=16, period_budget=80))
    api('settings/set_settings', dict(mobile_nav=1, dark_theme=1))
    cat = api('categories/set_categories', dict(action='add', name='Travel'))['categoryId']
    folder = api('folders/set_folders', dict(action='add', name='Work', color='#657799'))['folderId']
    member = api('household/set_household', dict(action='add', name='Family'))['memberId']
    name = 'Café 云 & <test>'
    create = dict(action='add', name=name, price=25, currency_id=100, next_payment='2024-01-31',
                  start_date='2024-01-31', cycle=3, frequency=1, payer_user_ids=[100, member],
                  category_id=[100, cat], payment_method_id=100, folder_id=folder,
                  auto_renew=False, cancellation_date='2024-02-01')
    edit = 'subscriptions/set_subscriptions'
    sid = api(edit, create)['subscriptionId']

    def get():
        return api('subscriptions/get_subscription', {'id': sid})['subscription']

    before = get()
    assert before['name'] == name and before['folder_id'] == folder and before['category_ids'] == [100, cat]
    assert before['payer_ids'] == [100, member]
    change = dict(action='edit', id=sid, price='42', expected_version=before['version'])
    api(edit, change)
    assert float(get()['price']) == 42 and get()['category_ids'] == [100, cat]
    api(edit, dict(change, price='43'), status=409)
    assert len(api('subscriptions/get_subscriptions', {'category': str(cat)})['subscriptions']) == 1
    assert float(api('subscriptions/get_monthly_cost', {'month': 2, 'year': 2024})['monthly_cost']) == 42
    assert float(api('subscriptions/get_period_budget', {'reference_date': '2024-02-16'})['amount_needed_this_period']) == 42
    replacement = api('categories/set_categories', dict(action='add', name='Other'))['categoryId']
    api(edit, dict(action='edit', id=sid, category_id=replacement))
    assert get()['category_ids'] == [replacement, cat] and get()['payer_ids'] == [100, member]
    other = login('upstream-test-2')
    api('subscriptions/get_subscription', {'id': sid}, credential=other, status=404)
    api(edit, {'action': 'delete', 'id': sid}, credential=other, status=404)
    api('subscriptions/mark_paid', {'id': sid})
    api('subscriptions/mark_paid', {'id': sid})
    assert get()['paid_at'] and get()['next_payment'] == '2024-01-31'
    api('subscriptions/unmark_paid', {'id': sid})
    assert not get()['paid_at']
    api('subscriptions/renew', {'id': sid})
    api('subscriptions/bulk_edit', {'ids': [sid], 'action': 'set_notify_days', 'value': 5})
    clone = api('subscriptions/clone', {'id': sid})['subscriptionId']
    assert clone != sid
    api('subscriptions/bulk_edit', {'ids': [sid, clone], 'action': 'delete'})
    assert not api('subscriptions/get_subscriptions')['subscriptions']
    api(edit, {'action': 'restore', 'id': sid})
    api('folders/set_folders', dict(action='delete', id=folder))
    assert get()['folder_id'] is None
    return sid


def references_and_files(sid):
    method = api('payment_methods/set_payment_methods', dict(action='add', name='Credit'))['paymentId']
    money = api('currencies/set_currencies', dict(action='add', name='Test', symbol='T', code='ABC', rate=5))['currencyId']
    api('payment_methods/sort_payment_methods', {'paymentMethodIds': [method, 100]})
    assert api('payment_methods/get_payment_methods')['payment_methods'][0]['name'] == 'Credit'
    api('household/set_household', dict(action='edit', memberId=200, name='Other'), status=404)
    api('currencies/set_currencies', dict(action='delete', currencyId=100), status=409)
    api('currencies/update_rates', {'force': True}, status=400)
    with db:
        db.execute('INSERT INTO exchange_usage VALUES(1,40,120)')
    assert api('fixer/get_usage')['used'] == 40
    api('subscriptions/set_subscriptions', dict(action='edit', id=sid, payment_method_id=method, currency_id=money))
    doc = api('data/export_data')['data']
    assert doc['format'] == 'wallos-user-data' and len(doc['subscriptions']) == 2
    api('data/import_data', {'data': dict(doc, version=-1)}, status=400)
    assert len(api('subscriptions/get_subscriptions')['subscriptions']) == 1
    doc['subscriptions'][0]['name'] = 'Portable'
    api('data/import_data', {'data': doc})
    sub = api('subscriptions/get_subscriptions')['subscriptions'][0]
    assert sub['name'] == 'Portable' and sub['payment_method_name'] == 'Credit'
    assert len(sub['payer_user_names']) == len(sub['category_names']) == 2


def services():
    token = secrets.token_hex(24)
    save = dict(ai_enabled=True, active_provider=1, ai_run_schedule='weekly', providers=[
        dict(ai_type='chatgpt', api_key=token, model='sample'),
        dict(ai_type='ollama', ollama_host='https://example.test', model='sample-b')])
    ids = api('ai/set_ai_settings', save)['provider_ids']
    profiles = api('ai/get_ai')['providers']
    assert len(ids) == len(profiles) == 2 and token not in json.dumps(profiles)
    assert profiles[1]['is_active'] and profiles[0]['api_key'] == '********'
    save.update(providers=profiles, active_provider=0)
    api('ai/set_ai_settings', save)
    assert api('ai/get_ai')['providers'][0]['is_active']
    api('ai/set_ai_settings', save, credential=login('upstream-test-2'), status=404)
    profiles[1]['id'] = ids[0]
    api('ai/set_ai_settings', save, status=400)
    assert len(api('ai/get_ai')['providers']) == 2
    api('ai/get_models', {'api_key': key}, credential='', status=401)
    api('ai/get_models', {'api_key': key, 'type': 'chatgpt'}, status=400)
    api('ai/set_ai_settings', {'providers': []})
    assert not api('ai/get_ai')['providers']
    with db:
        db.execute("""INSERT INTO ai_recommendations(id,user_id,type,title,description)
                      VALUES(1,1,'test','test','test'),(2,2,'other','other','other')""")
    api('ai/delete_recommendation', {'id': 2}, status=404)
    api('ai/delete_recommendation', {'id': 1})
    api('logos/get_search_usage', status=400)
    api('payment_methods/search_icons', status=400)
    for preference in (dict(channel='general', days=3), dict(channel='push', enabled=True),
                       dict(channel='telegram', bot_token='123:' + token, chat_id='999', enabled=True),
                       dict(channel='telegram', enabled=False)):
        api('notifications/set_notification_settings', preference)
    prefs = api('notifications/get_notification_settings')['notification_settings']
    assert prefs['days'] == 3 and not prefs['telegram_notifications']['enabled']
    assert prefs['push_notifications']['enabled'] and token not in json.dumps(prefs)
    api('fixer/set_fixer', {'provider': 2})
    assert api('fixer/get_fixer')['fixer']['provider'] == 2
    api('logos/set_google_search_key', {'api_key': key}, credential='', status=401)
    api('logos/set_google_search_key', {'api_key': token})
    result = api('logos/get_search_settings')
    assert result['google_configured'] and token not in json.dumps(result)
    api('logos/set_google_search_key', {'api_key': ''})
    for source in ('google', 'unknown'):
        api('logos/search_logos', dict(source=source, search='example'), status=400)


def administration():
    token = secrets.token_hex(24)
    api('admin/get_oidc_settings')
    api('admin/set_admin_settings', dict(max_users=50, telegram_bot_token='123:' + token))
    cfg = api('admin/get_admin_settings')['admin_settings']
    assert cfg['max_users'] == 50 and cfg['telegram_bot_token'] == '********' and token not in json.dumps(cfg)
    api('admin/set_admin_settings', dict(max_users=51, local_webhook_notifications_allowlist='*'), status=400)
    assert api('admin/get_admin_settings')['admin_settings']['max_users'] == 50
    api('admin/add_user', {}, status=403)
    third = api('admin/add_user', dict(current_password=password, username='third',
                                       email='third@example.test', password='Sample#' + token))['userId']
    assert third > 2 and len(api('admin/get_users')['users']) == 3
    api('admin/delete_user', dict(userId=1, current_password=password), status=403)
    api('admin/delete_user', dict(userId=third, current_password=password))
    assert len(api('admin/get_users')['users']) == 2
    assert db.execute('SELECT account_status FROM user WHERE id=?', (third,)).fetchone() == ('trashed',)
    api('admin/run_job', {'job': 'unknown'}, status=400)
    api('admin/run_job', {'job': 'updatenextpayment'})
    api('admin/delete_unused_logos', {})
    api('admin/backup', {}, status=403)
    api('admin/restore', {}, status=403)
    code, _, raw = send_request('POST', '/api/admin/backup.php', json.dumps({'current_password': password}),
                        {'X-API-Key': key, 'Content-Type': 'application/json'})
    assert code == 200 and zipfile.is_zipfile(io.BytesIO(raw))
    api('admin/set_admin_settings', {'ntfy_server': 'https://example.test', 'ntfy_headers': 'Authorization: Bearer ' + token})
    api('admin/set_admin_settings', {'ntfy_server': 'https://other.example.test'}, status=400)
    api('admin/set_admin_settings', {'ntfy_server': 'https://other.example.test', 'clear_ntfy_headers': True})


def identity():
    api('users/set_profile', {'firstname': 'June & May', 'main_currency': 102})
    user = api('users/get_user')['user']
    assert user['firstname'] == 'June & May' and user['main_currency'] == 102
    avatar = 'images/uploads/logos/avatars/sample.png'
    file = path.parent.parent / avatar
    file.parent.mkdir(parents=True, exist_ok=True)
    file.write_bytes(b'sample')
    with db:
        db.execute('INSERT INTO uploaded_avatars(user_id,path) VALUES(1,?)', (avatar,))
    api('users/set_profile', {'avatar': avatar})
    api('users/delete_avatar', {'avatar': 'sample.png'}, status=409)
    api('users/set_profile', {'avatar': 'images/avatars/0.svg'})
    api('users/delete_avatar', {'avatar': 'sample.png'})
    assert not file.exists()
    prior = login()
    secret = api('users/set_totp', {'action': 'generate'})['secret']
    raw = hmac.new(base64.b32decode(secret + '=' * (-len(secret) % 8)),
                   (int(time.time()) // 30).to_bytes(8, 'big'), 'sha1').digest()
    start = raw[-1] & 15
    value = (int.from_bytes(raw[start:start+4], 'big') & 0x7fffffff) % 1_000_000
    verify = dict(action='verify', totpSecret=secret, totpCode=f'{value:06}')
    api('users/set_totp', verify, status=403)
    codes = api('users/set_totp', dict(verify, current_password=password))['backupCodes']
    assert len(codes) == 10
    api('users/get_user', credential=prior, status=401)
    api('users/set_totp', dict(action='disable', totpCode=codes[0], current_password=password))
    api('users/delete_account', dict(userId=1, current_password=password), status=403)


def grants():
    global key
    other = login('upstream-test-2')
    api('users/get_user', credential=agent['token'], status=401)
    api('admin/get_users', credential=other, status=403)
    legacy = secrets.token_hex(24)
    with db:
        db.execute('UPDATE user SET api_key=? WHERE id=2', (legacy,))
    api('users/get_user', credential=other, status=401)
    api('users/get_user', credential=legacy)
    api('users/set_budget', {'budget': 1}, credential=legacy, status=403)
    api('users/set_budget', status=405)
    api('users/get_user', credential='', status=401)
    other = login('upstream-test-2')
    api('users/delete_account', dict(userId=2, current_password=password), credential=other)
    api('users/get_user', credential=other, status=401)
    prior = key
    key = api('users/regenerate_api_key', dict(current_password=password))['apiKey']
    api('users/get_user', credential=prior, status=401)
    api('users/set_budget', {'budget': 2})
    api('users/get_user', credential='v2:' + hashlib.sha256(key.encode()).hexdigest(), status=401)
    key = login()
    api('users/logout', {})
    api('users/get_user', status=401)


key = login()
assert key
consent()
sid = subscriptions()
administration()
identity()
# Imported currencies can receive different IDs, so perform the transfer last.
references_and_files(sid)
services()
grants()
db.close()
print(f'PASS: {requests} mobile HTTP requests including legacy API access, MFA, client consent, backups and subscription edits.')
