#!/usr/bin/env python3
"""Verify discovery, browser binding, signed identity and account linkage."""
import http.client
from http.cookies import SimpleCookie
import os
from pathlib import Path
import secrets
import sqlite3
import subprocess
from urllib.parse import parse_qs, urlencode, urlsplit

from run import serve

root = Path(os.environ['WALLOS_TEST_NEW_DIR'])
db = sqlite3.connect(root / 'db/wallos.db')
assert db.execute('SELECT username FROM user WHERE id=1').fetchone() == ('agent-ui-test',)
secret = secrets.token_hex(24)
secret_file = root / 'oidc-secret'
secret_file.write_text(secret + '\n')


def get(url, path, cookie=''):
    assert url.hostname == '127.0.0.1'
    client = http.client.HTTPConnection(url.hostname, url.port, timeout=10)
    try:
        client.request('GET', path, headers={'Cookie': cookie} if cookie else {})
        resp = client.getresponse()
        resp.read()
        return resp
    finally:
        client.close()


def login(code):
    start = get(base, '/includes/oidc/oidc_login.php')
    auth = urlsplit(start.getheader('Location'))
    assert start.status == 303 and auth.netloc == urlsplit(issuer).netloc and auth.path == '/authorize'
    query = parse_qs(auth.query)
    cookie = SimpleCookie()
    for name, value in start.getheaders():
        if name.lower() == 'set-cookie':
            cookie.load(value)
    assert cookie['wallos_oidc']['httponly']
    binding = 'wallos_oidc=' + cookie['wallos_oidc'].value
    assert get(auth, auth.path + '?' + auth.query + '&case=' + code).status == 200
    callback = '/index.php?' + urlencode(dict(code=code, state=query['state'][0]))
    assert get(base, callback).getheader('Location', '').startswith('/login.php')
    result = get(base, callback, binding)
    assert result.getheader('Referrer-Policy') == 'no-referrer'
    success = code in ('good', 'authorized')
    assert result.status == 303 and (result.getheader('Location') == '/index.php') == success, code
    assert get(base, callback, binding).getheader('Location', '').startswith('/login.php')
    if not success:
        assert not db.execute("SELECT id FROM user WHERE oidc_sub='alice'").fetchall()
    print('[OK] OIDC', code)


env = dict(os.environ, TEST_SECRET=secret)
with subprocess.Popen(['node', Path(__file__).parent / 'fixtures/idp.mjs'],
                      stdout=subprocess.PIPE, text=True, env=env) as provider:
    try:
        issuer = provider.stdout.readline().strip()
        assert urlsplit(issuer).hostname == '127.0.0.1'
        with db:
            db.execute('UPDATE admin SET local_webhook_notifications_allowlist=?', (urlsplit(issuer).netloc,))
            db.execute('DELETE FROM web_sessions')
        app = dict(os.environ, OIDC_ENABLED='true', OIDC_ISSUER=issuer, OIDC_CLIENT_ID='wallos',
                   OIDC_CLIENT_SECRET_FILE=str(secret_file), OIDC_CLIENT_SECRET='overridden',
                   OIDC_REDIRECT_URL='https://wallos.example.invalid/index.php',
                   OIDC_DISABLE_PASSWORD_LOGIN='true', OIDC_REQUIRE_EMAIL_VERIFIED='true')
        with serve(os.environ['WALLOS_TEST_BINARY'], root, app) as launched:
            base = urlsplit(launched)
            for case in ('nonce', 'other', 'unverified', 'expired', 'issuer', 'audience',
                         'hash', 'multiple', 'good', 'authorized'):
                login(case)
            assert db.execute("SELECT id FROM user WHERE oidc_sub='alice'").fetchall() == [(2,)]
            assert db.execute('SELECT DISTINCT user_id FROM web_sessions').fetchall() == [(2,)]
            assert not db.execute("SELECT 1 FROM request_logs WHERE instr(path,'?')>0").fetchone()
    finally:
        provider.terminate()
        db.close()

print('PASS: local discovery, PKCE, signed login, claims, browser binding, replay and log privacy')
