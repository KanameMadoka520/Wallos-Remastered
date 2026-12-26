#!/usr/bin/env python3
"""Real HTTP and CLI mail flows, with only private local mock transports."""
from email import policy
from email.parser import BytesParser
import hashlib
import http.client
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import queue
import secrets
import socketserver
import sqlite3
import subprocess
import threading
from urllib.parse import parse_qs, urlencode, urlsplit

base = urlsplit(os.environ['WALLOS_UPSTREAM_TEST_URL'])
assert base.hostname == '127.0.0.1'
fixture = json.loads(Path(os.environ['WALLOS_UPSTREAM_FIXTURE_FILE']).read_text())
path = Path(os.environ['WALLOS_FEATURE_TEST_DB'])
db = sqlite3.connect(path)
assert db.execute('SELECT username FROM user WHERE id=1').fetchone() == ('agent-ui-test',)
messages = queue.Queue()
hooks = queue.Queue()


class SMTP(socketserver.StreamRequestHandler):
    def handle(self):
        self.connection.settimeout(8)
        self.wfile.write(b'220 localhost fixture\r\n')
        while line := self.rfile.readline():
            verb = line.split()[0].upper()
            if verb == b'QUIT':
                self.wfile.write(b'221 Goodbye\r\n')
                break
            if verb == b'DATA':
                self.wfile.write(b'354 Continue\r\n')
                body = bytearray()
                while msg := self.rfile.readline():
                    if msg == b'.\r\n':
                        break
                    body.extend(msg)
                messages.put(BytesParser(policy=policy.default).parsebytes(bytes(body)))
            self.wfile.write(b'250 OK\r\n')


class Hook(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        raw = self.rfile.read(int(self.headers['content-length']))
        if self.path == '/redirect':
            self.send_response(307)
            self.send_header('Location', '/unexpected')
        else:
            hooks.put((self.path, self.headers, raw))
            self.send_response(202)
        self.end_headers()


def request(url, data, headers=None):
    client = http.client.HTTPConnection(base.hostname, base.port, timeout=15)
    try:
        client.request('GET' if data is None else 'POST', url, data, headers or {})
        response = client.getresponse()
        return response.status, response.headers, response.read()
    finally:
        client.close()


def api(url, data=None, key='', status=200):
    headers = {'Content-Type': 'application/json'}
    if key:
        headers['Authorization'] = 'Bearer ' + key
    code, _, raw = request('/api/' + url + '.php', json.dumps(data) if data is not None else None, headers)
    doc = json.loads(raw)
    assert code == status, (url, doc.get('code'), code)
    return doc


def job(name):
    subprocess.run([os.environ['WALLOS_TEST_BINARY'], '-root', str(path.parent.parent),
                    'job', name], check=True, timeout=30,
                   env=dict(os.environ, WALLOS_BASE_URL='https://wallos.test'))


def submit(data, redirect):
    code, meta, _ = request('/passwordreset.php', urlencode(data), {
        'Origin': base.geturl(), 'Content-Type': 'application/x-www-form-urlencoded'})
    assert code == (303 if redirect else 200) and meta.get('Location') == redirect


def reset():
    creds = {k: fixture[k] for k in ('username', 'password')}
    device = api('users/login', creds)['api_key']
    email = 'fixture@example.invalid'
    for recipient in ('unknown@example.invalid', email, email):
        submit({'email': recipient}, '/passwordreset.php?sent=true')
    job('account-mail')
    message = messages.get(timeout=3)
    assert message['To'].addresses[0].addr_spec == email and message['Bcc'] is None
    link = urlsplit(message.get_content().strip().splitlines()[-1])
    params = parse_qs(link.query)
    assert link.hostname == 'wallos.test' and link.path == '/passwordreset.php' and params['email'] == [email]
    token = params['token'][0]
    stored = 'sha256:' + hashlib.sha256(token.encode()).hexdigest()
    assert db.execute('SELECT token FROM password_resets WHERE email_sent=1').fetchall() == [(stored,)]
    job('account-mail')
    assert messages.empty()
    password = 'New.9' + secrets.token_hex(12)
    for value, redirect in ((stored, None), (token, '/login.php?reset=true'), (token, None)):
        submit(dict(email=email, token=value, password=password, confirm_password=password), redirect)
    for table in ('web_sessions', 'app_access', 'password_resets'):
        assert db.execute('SELECT count(*) FROM ' + table + ' WHERE user_id=1').fetchone() == (0,)
    api('users/get_user', key=device, status=401)
    return api('users/login', dict(creds, password=password))['api_key']


def sign_up():
    password = 'Example+9' + secrets.token_hex(12)
    email = 'third@example.invalid'
    data = dict(username='third', email=email, password=password, confirm_password=password,
                language='zh_cn', main_currency='CNY')
    api('users/register', data, status=403)
    with db:
        db.execute("""UPDATE admin SET registrations_open=1,invite_only_registration=1,
                   require_email_verification=1,max_users=3""")
        db.execute("INSERT INTO invite_codes(code,max_uses) VALUES('private-fixture',1)")
    assert api('users/login_options')['invite_required']
    api('users/register', data, status=400)
    result = api('users/register', dict(data, invite_code='private-fixture'))
    assert result['require_validation'] and not api('users/login_options')['registration']
    login = dict(username='third', password=password)
    api('users/login', login, status=403)
    job('account-mail')
    message = messages.get(timeout=3)
    link = urlsplit(message.get_content().strip().splitlines()[-1])
    assert message['To'].addresses[0].addr_spec == email
    assert link.hostname == 'wallos.test' and link.path == '/verifyemail.php'
    for expected in ('true', 'false'):
        status, meta, _ = request(link.path + '?' + link.query, None)
        assert status == 303 and meta.get('Location') == '/login.php?validated=' + expected
    assert api('users/login', login)['api_key']
    assert db.execute("""SELECT c.code FROM user u JOIN currencies c ON c.user_id=u.id AND
                        c.id=u.main_currency WHERE u.username='third'""").fetchone() == ('CNY',)


def delivery(server, key):
    endpoint = 'http://127.0.0.1:' + str(server.server_address[1])
    def test(kind, result=True, **args):
        doc = api('notifications/test_notification', dict(args, channel=kind), key)
        assert doc['success'] is result, kind
    test('webhook', False, url=endpoint + '/redirect')
    assert hooks.empty()
    test('webhook', url=endpoint, payload='{"name":"{{subscription_name}}"}')
    assert json.loads(hooks.get(timeout=2)[2])['name'] == 'Test Subscription'
    test('ntfy', host=endpoint, topic='updates', headers='X-Other: example')
    route, headers, raw = hooks.get(timeout=2)
    assert route == '/updates' and headers['X-Other'] == 'example' and raw
    test('gotify', url=endpoint, token='sample')
    route, headers, raw = hooks.get(timeout=2)
    assert route == '/message' and headers['X-Gotify-Key'] == 'sample' and json.loads(raw)['title']
    test('discord', webhook_url=endpoint)
    assert json.loads(hooks.get(timeout=2)[2])['allowed_mentions'] == {'parse': []}
    test('mattermost', webhook_url=endpoint)
    assert json.loads(hooks.get(timeout=2)[2])['text']
    test('webhook', False, url=endpoint, headers='Host: example.invalid')
    assert hooks.empty()


with socketserver.TCPServer(('127.0.0.1', 0), SMTP) as smtp, ThreadingHTTPServer(('127.0.0.1', 0), Hook) as webhook:
    for server in (smtp, webhook):
        threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        allow = ','.join('127.0.0.1:' + str(s.server_address[1]) for s in (smtp, webhook))
        with db:
            db.execute("""UPDATE admin SET server_url='https://wallos.test',smtp_address='127.0.0.1',
                smtp_port=?,smtp_username='',smtp_password='',encryption='none',from_email='wallos@example.invalid',
                registrations_open=0,local_webhook_notifications_allowlist=?""", (smtp.server_address[1], allow))
        admin = reset()
        sign_up()
        delivery(webhook, admin)
    finally:
        smtp.shutdown()
        webhook.shutdown()
        db.close()
print('PASS: password reset, revocation, registration, invitation, SMTP and isolated HTTP notification delivery.')
