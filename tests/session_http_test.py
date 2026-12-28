"""Live HTTP compatibility of session lifetime, CSRF, recall and private paths."""
import hashlib
import http.client
from http.cookies import SimpleCookie
import json
import os
from pathlib import Path
import sqlite3
from urllib.parse import urlencode, urlsplit

origin = os.environ['WALLOS_UPSTREAM_TEST_URL']
base = urlsplit(origin)
assert base.hostname == '127.0.0.1'
fixture = json.loads(Path(os.environ['WALLOS_UPSTREAM_FIXTURE_FILE']).read_text())
db = sqlite3.connect(os.environ['WALLOS_FEATURE_TEST_DB'])
assert db.execute('SELECT username FROM user WHERE id=1').fetchone() == ('agent-ui-test',)


def request(path, status, data=None, cookie='', csrf='', source=origin):
    headers = {'Cookie': cookie}
    if csrf:
        headers['X-CSRF-Token'] = csrf
    if data is not None:
        headers.update({'Origin': source, 'Content-Type': 'application/x-www-form-urlencoded'})
    conn = http.client.HTTPConnection(base.hostname, base.port, timeout=8)
    try:
        conn.request('GET' if data is None else 'POST', path,
                     body=None if data is None else urlencode(data), headers=headers)
        response = conn.getresponse()
        body = response.read()
        assert response.status == status, (path, response.status, status)
        cookies = SimpleCookie()
        for value in response.headers.get_all('Set-Cookie', []):
            cookies.load(value)
        return cookies, response.headers, body
    finally:
        conn.close()


def value(sql, *args):
    return db.execute(sql, args).fetchone()[0]


def digest(token):
    return hashlib.sha256(token.encode()).hexdigest()


count = value('SELECT count(*) FROM request_logs')
for target in ('/db/wallos.db', '/backups/archive.zip', '/scripts/missing.js',
               '/images/missing.png', '/core/schema/baseline.sql', '/core/Cargo.toml',
               '/core/src/main.rs', '/.env', '/endpoints/unknown', '/favicon.ico',
               '/images/uploads/logos/subscription-media/example.jpg'):
    cookies, headers, _ = request(target, 404)
    assert 'Location' not in headers and 'Set-Cookie' not in headers, target
assert value('SELECT count(*) FROM request_logs') == count
for target in ('/subscriptions', '/subscriptions.php', '/agent.php', '/'):
    assert request(target, 303)[1]['Location'] == '/login.php'

# A blocked login has no displayable timestamp. Do not send a raw %s to the form.
with db:
    db.execute("INSERT INTO login_attempts(username,blocked_until) VALUES(?,datetime('now','+1 hour'))",
               ('i18n-test',))
for lang in ('en', 'zh_cn', 'zh_tw'):
    strings = json.loads((Path(__file__).resolve().parents[1] / 'core/i18n' / (lang + '.json')).read_text())
    _, _, body = request('/login.php?set_language=' + lang, 200,
                         {'username': 'i18n-test', 'password': 'test'})
    assert strings['too_many_login_attempts'].encode() in body and b'%s' not in body

for remember in (False, True):
    form = {k: fixture[k] for k in ('username', 'password')}
    if remember:
        form['remember'] = 'on'
    cookies, _, _ = request('/login.php', 303, form)
    sid = cookies['PHPSESSID']
    assert sid['httponly'] and sid['samesite'].lower() == 'lax'
    assert (int(sid['max-age'] or 0) > 0) == remember
    keep = cookies.get('wallos_login')
    assert bool(keep and keep.value and keep['httponly'] and int(keep['max-age']) > 0) == remember
    cookie = 'PHPSESSID=' + sid.value
    key = digest(sid.value)
    # Backdate only this fixture. A tab that has been open for hours remains usable.
    with db:
        db.execute('UPDATE web_sessions SET created_at=unixepoch()-7200 WHERE digest=?', (key,))
    csrf = value('SELECT csrf FROM web_sessions WHERE digest=?', key)
    endpoint = '/endpoints/user/calendar_token.php'
    for status, token, site in ((200, csrf, origin), (400, 'stale', origin),
                                (403, csrf, 'https://other.invalid'), (200, csrf, origin)):
        request(endpoint, status, {'action': 'revoke'}, cookie, token, site)
    assert value('SELECT csrf FROM web_sessions WHERE digest=?', key) == csrf

    if remember:
        # A remembered login issues a new session but cannot extend the original
        # 30-day deadline. Losing only the session cookie must not reset that clock.
        with db:
            db.execute("UPDATE login_tokens SET timestamp=datetime('now','-29 days') WHERE user_id=1")
        restored, _, _ = request('/subscriptions.php', 200, cookie='wallos_login=' + keep.value)
        second = restored['PHPSESSID']
        assert second.value and second.value != sid.value
        assert 0 < int(second['max-age']) <= 86400
        assert 0 < value('SELECT expires_at-unixepoch() FROM web_sessions WHERE digest=?',
                         digest(second.value)) <= 86400
        with db:
            db.execute("UPDATE login_tokens SET timestamp=datetime('now','-31 days') WHERE user_id=1")
        request('/subscriptions.php', 303, cookie='wallos_login=' + keep.value)
        with db:
            db.execute('UPDATE web_sessions SET expires_at=unixepoch()-1 WHERE digest=?', (key,))
    else:
        with db:
            db.execute('UPDATE user SET session_version=lower(hex(randomblob(16))) WHERE id=1')
    request(endpoint, 401, {'action': 'revoke'}, cookie, csrf)
    request('/endpoints/subscriptions/get.php', 401, cookie=cookie)

db.close()
print('PASS: long-lived tabs, source checks, session revocation, remembered login and private paths')
