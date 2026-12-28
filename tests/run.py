#!/usr/bin/env python3
"""Exercise the actual Rust executable on new, private, loopback-only databases.

Run all local suites with python3 tests/run.py. Use --group http for the API
tests or pass individual basenames without extensions. --group logos also
exercises the external icon catalogs. No deployment credentials are used.
"""
import argparse
import contextlib
import datetime
import json
import os
from pathlib import Path
import shutil
import socket
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time
import urllib.request

from tool_catalog import check_catalog

ROOT = Path(__file__).resolve().parents[1]
TESTS = ROOT / 'tests'
CORE = ROOT / 'core'
GROUPS = {
    'http': [p.stem for p in sorted(TESTS.glob('*_http_test.py'))],
    'browser': [p.stem for p in sorted((TESTS / 'e2e').glob('*.mjs'))
                if p.stem not in {'navigation_performance', 'logo_catalog_smoke'}],
    'logos': ['logo_catalog_smoke'],
    'performance': ['navigation_performance'],
}
SAMPLE_DATA = {
    'client_cache_smoke', 'desktop_layout_smoke', 'navigation_performance',
    'navigation_resilience_smoke', 'settings_components_desktop_smoke',
    'subscriptions_smoke', 'subscription_images_smoke', 'screenshot_privacy_smoke',
    'responsive_layout_smoke', 'card_pages_smoke', 'account_transfer_smoke',
    'i18n_interactions_smoke',
}
MANAGED = dict(
    WALLOS_SERVER_URL='https://wallos.example.invalid', WALLOS_SMTP_HOST='smtp.gmail.com',
    WALLOS_SMTP_PORT='587', WALLOS_SMTP_ENCRYPTION='tls', WALLOS_SMTP_USERNAME='test',
    WALLOS_SMTP_PASSWORD='fixture-managed-secret-not-production',
    WALLOS_SMTP_FROM='test@example.invalid', OIDC_ENABLED='true',
    OIDC_DISABLE_PASSWORD_LOGIN='true', OIDC_AUTH_URL='https://id.example.invalid/authorize',
    OIDC_TOKEN_URL='https://id.example.invalid/token',
    OIDC_USERINFO_URL='https://id.example.invalid/account',
    OIDC_CLIENT_ID='test', OIDC_CLIENT_SECRET='fixture-oidc-secret',
    OIDC_PROVIDER_NAME='Fixture', OIDC_REDIRECT_URL='https://wallos.example.invalid/index.php',
)


def seed(db, large=False):
    today = datetime.date.today()
    names = ('Digital Ocean', 'Mailbox &amp; Work', '测试云存储计划', 'VPN',
             'Domain name', 'Phone subscription', 'Home network', 'Newspaper', '通勤车票')
    with contextlib.closing(sqlite3.connect(db)) as conn, conn:
        if conn.execute("SELECT username FROM user WHERE id=1").fetchone() != ('agent-ui-test',):
            raise RuntimeError('Expected a new disposable fixture')
        if large:
            names = tuple(f'Account {i:03d} &amp; Tools' for i in range(1, 120))
        for index, name in enumerate(names, 1):
            conn.execute("""INSERT INTO subscriptions
                (name,price,currency_id,payer_user_id,category_id,payment_method_id,user_id,
                 cycle,frequency,start_date,next_payment,auto_renew,inactive,lifecycle_status,notes)
                VALUES(?,?,100,100,100,100,1,3,1,?,?,?,0,'active',?)""",
                         (name, 20 * index, (today - datetime.timedelta(days=17)).isoformat(),
                          (today + datetime.timedelta(days=index)).isoformat(), index % 2,
                          'Sample\n\n* Welcome!' if index % 2 else ''))


@contextlib.contextmanager
def provider():
    from fixtures.model_provider import Provider, ThreadingHTTPServer
    # Keep the listening socket for the entire run. Concurrent worktrees or
    # test processes must never share a mock provider.
    with ThreadingHTTPServer(('127.0.0.1', 0), Provider) as server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield str(server.server_port)
        finally:
            server.shutdown()
            thread.join()


@contextlib.contextmanager
def serve(binary, root, env, *, fresh=False):
    with socket.socket() as sock:
        sock.bind(('127.0.0.1', 0))
        port = sock.getsockname()[1]
    addr = f'127.0.0.1:{port}'
    url = 'http://' + addr
    args = [binary, '-root', root, '-existing=' + str(not fresh).lower(), '-cron=false', '-listen', addr]
    with subprocess.Popen(args, env=env) as process:
        try:
            for _ in range(150):
                if process.poll() is not None:
                    raise RuntimeError('Server exited during startup')
                try:
                    with urllib.request.urlopen(url + '/health', timeout=1) as response:
                        if json.load(response).get('ok') is True:
                            break
                except OSError:
                    time.sleep(.04)
            else:
                raise TimeoutError('No healthy server on loopback')
            yield url
        finally:
            process.terminate()
            try:
                process.wait(timeout=35)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()


def run_suite(suite, build, env, performance_output=None):
    browser = suite not in GROUPS['http']
    target = TESTS / 'e2e' / (suite + '.mjs') if browser else TESTS / (suite + '.py')
    cmd = ['node' if browser else sys.executable, target]
    if suite in ('screenshot_privacy_dom', 'page_transition_geometry', 'i18n_catalog'):
        return subprocess.run(cmd, check=True, env=env, timeout=180)
    with tempfile.TemporaryDirectory(dir=build, prefix='fixture-') as name:
        root = Path(name) / 'app'
        binary = build / 'wallos'
        fresh = suite == 'first_run_smoke'
        db = root / 'db'
        credentials = db / 'upstream-fixture.json'
        if fresh:
            root.mkdir()
        else:
            subprocess.run([build / 'fixture.test', '--exact', 'fixture::create_fixture'],
                           check=True, env=dict(env, WALLOS_TEST_NEW_DIR=str(root)), cwd=CORE)
        for path in ('styles', 'scripts', 'webfonts', 'images'):
            shutil.copytree(ROOT / path, root / path, dirs_exist_ok=True,
                            ignore=shutil.ignore_patterns('*.php', 'logos', 'subscriptions') if path == 'images' else None)
        for path in ('service-worker.js', 'robots.txt', 'manifest.json'):
            if (ROOT / path).is_file():
                shutil.copyfile(ROOT / path, root / path)
        if suite in SAMPLE_DATA:
            seed(db / 'wallos.db', large=suite == 'card_pages_smoke')
        service = dict(env)
        if suite == 'oidc_http_test':
            # The issuer has to be listening before Wallos discovers it at startup.
            return subprocess.run(cmd, check=True, timeout=90,
                                  env=dict(env, WALLOS_TEST_NEW_DIR=str(root), WALLOS_TEST_BINARY=str(binary)))
        if suite == 'upstream_managed_http_test':
            service.update(MANAGED)
        with serve(binary, root, service, fresh=fresh) as url:
            if fresh:
                return subprocess.run(cmd, env=dict(env, WALLOS_NEW_TEST_URL=url), check=True, timeout=180)
            fixture = json.loads(credentials.read_text())
            client = dict(env, WALLOS_TEST_BINARY=str(binary), WALLOS_BASE_URL=url,
                          WALLOS_AGENT_UI_TEST_URL=url, WALLOS_UPSTREAM_TEST_URL=url,
                          WALLOS_MANAGED_TEST_URL=url, WALLOS_AGENT_TEST_URL=url,
                          WALLOS_AGENT_TEST_KEY_FILE=str(db / 'test-key.json'),
                          WALLOS_BULK_OTHER_KEY_FILE=str(db / 'test-other-key.json'),
                          WALLOS_UPSTREAM_FIXTURE_FILE=str(credentials),
                          WALLOS_MANAGED_FIXTURE_FILE=str(credentials),
                          WALLOS_FEATURE_TEST_DB=str(db / 'wallos.db'),
                          WALLOS_TEST_USERNAME=fixture['username'], WALLOS_TEST_PASSWORD=fixture['password'],
                          WALLOS_SECOND_USERNAME='upstream-test-2', WALLOS_SECOND_PASSWORD=fixture['password'],
                          WALLOS_ADMIN_USERNAME=fixture['username'], WALLOS_ADMIN_PASSWORD=fixture['password'],
                          WALLOS_ADMIN_AUTH_EXPIRES_AT=str(int(time.time() + 600)),
                          WALLOS_E2E_ARTIFACT_DIR=str(root / 'browser-artifacts'))
            if suite == 'navigation_performance' and performance_output:
                client['WALLOS_PERF_OUTPUT'] = str(performance_output)
            subprocess.run(cmd, env=client, check=True, timeout=900)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--coverage-dir', type=Path, help='Instrument the Rust server and save raw coverage profiles here')
    parser.add_argument('--release', action='store_true', help='Use optimized binaries for performance comparisons')
    parser.add_argument('--performance-output', type=Path, help='Run navigation measurements and write the JSON report here')
    parser.add_argument('--group', choices=list(GROUPS), action='append')
    parser.add_argument('suites', nargs='*', help='Individual test basenames, without extension')
    args = parser.parse_args()
    check_catalog()
    if args.performance_output:
        args.performance_output = args.performance_output.resolve()
        args.suites.append('navigation_performance')
    choice = args.group or ([] if args.suites else ['http', 'browser'])
    selected = list(dict.fromkeys([s for g in choice for s in GROUPS[g]] + args.suites))
    missing = set(selected) - set(sum(GROUPS.values(), []))
    if missing:
        parser.error('Unknown suites ' + ', '.join(sorted(missing)))
    os.chdir(ROOT)
    os.umask(0o077)
    # Isolate tests from local deployment configuration, database paths,
    # credentials and outbound proxies inherited from the shell.
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith(
        ('WALLOS_', 'SMTP_', 'OIDC_', 'GOOGLE_', 'DEMO_MODE', 'HTTP_PROXY', 'HTTPS_PROXY', 'ALL_PROXY'))}
    env.update(NO_PROXY='localhost,127.0.0.1', PYTHONDONTWRITEBYTECODE='1')
    sys.dont_write_bytecode = True
    extra = ['--release'] if args.release or 'navigation_performance' in selected else []
    if args.coverage_dir:
        args.coverage_dir.mkdir(mode=0o700, parents=True, exist_ok=True)
        env['LLVM_PROFILE_FILE'] = str(args.coverage_dir.resolve() / 'wallos-%p-%m.profraw')
        env['RUSTFLAGS'] = env.get('RUSTFLAGS', '') + ' -C instrument-coverage'
    failed = []
    with tempfile.TemporaryDirectory(prefix='wallos-test-') as folder, contextlib.ExitStack() as stack:
        build = Path(folder)
        for name, command in [('wallos', ['build']), ('fixture.test', ['test', '--no-run'])]:
            # Use Cargo's paths so custom target dirs and cross-version layout
            # changes do not accidentally select a stale server/test harness.
            result = subprocess.run(
                ['cargo', *command, '--locked', '--message-format=json-render-diagnostics',
                 '--bin', 'wallos', *extra], cwd=CORE, check=True, env=env,
                stdout=subprocess.PIPE, text=True)
            paths = [entry['executable'] for entry in map(json.loads, result.stdout.splitlines())
                     if entry.get('reason') == 'compiler-artifact' and entry.get('executable')
                     and entry['target']['name'] == 'wallos'
                     and entry['profile']['test'] == (name == 'fixture.test')]
            if len(paths) != 1:
                sys.exit('Expected one executable from Cargo for ' + name)
            shutil.copy2(paths[0], build / name)
        if any(s.startswith('ai_') for s in selected):
            env['WALLOS_TEST_PROVIDER_PORT'] = stack.enter_context(provider())
        for suite in selected:
            print('RUN', suite, flush=True)
            try:
                run_suite(suite, build, env, args.performance_output)
            except (subprocess.SubprocessError, RuntimeError, TimeoutError) as err:
                failed.append(suite)
                print('FAIL', suite, err, flush=True)
    if failed:
        sys.exit('Failed suites: ' + ', '.join(failed))
    print('PASS', len(selected), 'isolated suites')


if __name__ == '__main__':
    main()
