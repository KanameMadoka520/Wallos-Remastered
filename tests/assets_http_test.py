#!/usr/bin/env python3
"""Verify ordered browser bundles, encoding negotiation, revalidation and ranges."""
import gzip
import http.client
import json
import os
from pathlib import Path
import subprocess
from urllib.parse import urlsplit

root = Path(__file__).resolve().parents[1]
url = urlsplit(os.environ['WALLOS_UPSTREAM_TEST_URL'])
assert url.hostname == '127.0.0.1'
fixture = json.loads(Path(os.environ['WALLOS_UPSTREAM_FIXTURE_FILE']).read_text())
assert fixture['username'] == 'agent-ui-test'
httpc = http.client.HTTPConnection(url.hostname, url.port, timeout=10)


def get(target, expected=200, method='GET', **headers):
    httpc.request(method, target, headers=headers)
    r = httpc.getresponse()
    content = r.read()
    assert r.status == expected, (method, target, expected, r.status)
    assert r.headers.get('X-Content-Type-Options') == 'nosniff'
    if method == 'HEAD' or expected == 304:
        assert not content
    return r.headers, content


def brotli_decode(blob):
    # Use the same Node installation as the browser tests. No Python extension needed.
    program = 'process.stdout.write(require("node:zlib").brotliDecompressSync(require("node:fs").readFileSync(0)))'
    return subprocess.check_output(['node', '-e', program], input=blob, timeout=10)


groups = json.loads((root / 'core/assets.json').read_text())
for name, sources in groups.items():
    path = '/' + name + '?v=fixture'
    ext = Path(name).suffix
    separator = b'\n;\n' if ext == '.js' else b'\n'
    expected = separator.join((root / Path(name).parent / (part + ext)).read_bytes() for part in sources)
    h, original = get(path)
    assert expected == original, name
    assert h.get_content_type() == ('text/javascript' if ext == '.js' else 'text/css')
    assert h['Vary'] == 'Accept-Encoding' and 'immutable' in h['Cache-Control']
    assert 'Set-Cookie' not in h
    tag = h['ETag']
    for accept, coding in [('gzip, br', 'br'), ('br;q=0.1, gzip', 'gzip'),
                           ('*;q=1, br;q=0', 'gzip'), ('br;q=0, gzip;q=0', None)]:
        meta, data = get(path, **{'Accept-Encoding': accept})
        assert meta.get('Content-Encoding') == coding
        assert int(meta['Content-Length']) == len(data)
        assert meta['ETag'] == tag and 'immutable' in meta['Cache-Control']
        if coding == 'br':
            assert len(data) < len(original) and brotli_decode(data) == original
        elif coding:
            assert len(data) < len(original) and gzip.decompress(data) == original
        else:
            assert data == original
    head, _ = get(path, method='HEAD')
    assert int(head['Content-Length']) == len(original)
    cached, _ = get(path, 304, **{'If-None-Match': '"unrelated", ' + tag})
    assert cached['ETag'] == tag and cached['Vary'] == 'Accept-Encoding'
    get(path, 304, **{'If-Modified-Since': h['Last-Modified']})
    get(path, 200, **{'If-None-Match': '"new"', 'If-Modified-Since': h['Last-Modified']})
    partial, data = get(path, 206, Range='bytes=8-47', **{'Accept-Encoding': 'br, gzip'})
    assert 'Content-Encoding' not in partial and data == original[8:48]
    assert partial['Content-Range'] == f'bytes 8-47/{len(original)}'
    assert get(path, 206, Range='bytes=-9')[1] == original[-9:]
    ranged, _ = get(path, 416, Range=f'bytes={len(original)}-')
    assert ranged['Content-Range'] == f'bytes */{len(original)}'

assert 'immutable' not in get('/scripts/ledger.js')[0]['Cache-Control']
assert 'must-revalidate' in get('/service-worker.js?v=fixture')[0]['Cache-Control']
assert get('/scripts/shell.js', 405, 'POST')[0]['Allow'] == 'GET, HEAD'
for path in ('/subscriptions.php', '/custom.css', '/agent.php', '/api/agent/mcp.php'):
    headers = {'Cookie': 'PHPSESSID=' + fixture['sessions']['1']['id'], 'Accept-Encoding': 'gzip'}
    status = 401 if path.startswith('/api/') else 200
    meta, data = get(path, status, **headers)
    assert 'no-store' in meta['Cache-Control'] and 'immutable' not in meta['Cache-Control']
    if path == '/subscriptions.php':
        assert meta['Content-Encoding'] == 'gzip' and b'scripts/ledger.js?v=' in gzip.decompress(data)
httpc.close()
print(f'PASS: {len(groups)} ordered bundles, Brotli, gzip, cache validators, HEAD, ranges and private routes.')
