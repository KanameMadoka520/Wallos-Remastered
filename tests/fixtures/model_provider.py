"""Loopback-only fake providers. No network calls, real credentials or user data."""
import json
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlsplit


class Provider(BaseHTTPRequestHandler):
    def log_message(self, fmt, *args):
        return

    def send(self, value, code=200, location=None):
        data = (value if isinstance(value, str) else json.dumps(value, ensure_ascii=False)).encode()
        self.send_response(code)
        if location:
            self.send_header('Location', location)
        self.send_header('Content-Type', 'application/json')
        self.send_header('Content-Length', str(len(data)))
        self.end_headers()
        try:
            self.wfile.write(data)
        except (BrokenPipeError, ConnectionResetError):
            pass

    def do_GET(self):
        rows = [{'id': 'fixture-ai', 'name': 'Fixture AI'}]
        if '/badmodels/' in self.path:
            rows.extend([{'id': ['nested']}, {'id': 'bad-name', 'name': ['nested']},
                         {'id': 'bad\nmodel'}, {'id': 'bad-control-name', 'name': 'Bad\nname'}])
        self.send({'data': rows, 'models': [{'name': 'fixture-ai'}]})

    def do_POST(self):
        path = urlsplit(self.path).path
        if path.startswith('/ntfy-'):
            if path == '/ntfy-slow':
                time.sleep(17)
            if path == '/ntfy-error':
                return self.send('Untrusted upstream body ' + self.headers.get('Authorization', ''), 503)
            if path == '/ntfy-redirect':
                return self.send('', 302, f'http://127.0.0.1:{self.server.server_port}/ntfy-success')
            return self.send('', 204)
        data = json.loads(self.rfile.read(int(self.headers['content-length'])))
        model = data['model']
        prompt = data.get('prompt') or data['messages'][0]['content']
        if model == 'http-error':
            return self.send({'error': 'Reflected ' + self.headers.get('Authorization', '')}, 401)
        if model == 'large':
            return self.send('x' * 2097153)
        if model == 'redirect':
            return self.send('', 302, f'http://127.0.0.1:{self.server.server_port}/redirect-target')
        if model == 'slow':
            time.sleep(3)
        if 'Category data:' in prompt:
            items = json.loads(prompt.split('Category data:', 1)[1])
            rows = [{'id': r['id'], 'name': '译名 ' + r['name']} for r in items]
            if model == 'literal':
                for r in rows:
                    r['name'] = '<img src=x onerror="window.aiCategoryInjected=1"> & \\cloud ' + str(r['id'])
            elif model == 'missing':
                rows.pop()
            elif model == 'duplicate':
                rows[1]['id'] = rows[0]['id']
            elif model == 'foreign':
                rows[0]['id'] = 200
            elif model == 'extra':
                rows[0]['action'] = 'delete'
            elif model == 'long':
                rows[0]['name'] = '字' * 101
            elif model == 'control':
                rows[0]['name'] = 'injected\ncontrol'
            content = json.dumps(rows)
        else:
            content = json.dumps([{'title': 'Fixture recommendation',
                                   'description': 'Review overlapping subscriptions before renewing.',
                                   'savings': '1 USD/month'}])
            if model == 'extra':
                content = 'Preface: ' + content + ' done.'
        if model == 'invalid':
            content = '{"title":"Not a list"}'
        if model == 'empty':
            content = '[]'
        if model == 'sse':
            chunks = [{'choices': [{'delta': {'content': content[i:i+17]}}]} for i in range(0, len(content), 17)]
            return self.send(''.join('data: ' + json.dumps(chunk) + '\n\n' for chunk in chunks) + 'data: [DONE]')
        if path.endswith('/api/generate'):
            return self.send({'response': content, 'done': True})
        body = {'choices': [{'message': {'content': [{'text': content[:10]}, {'text': content[10:]}]}}]}
        self.send({'summary': body} if model == 'summary' else body)


if __name__ == '__main__':
    with ThreadingHTTPServer(('127.0.0.1', 18191), Provider) as first, \
            ThreadingHTTPServer(('127.0.0.1', 18192), Provider) as second:
        threading.Thread(target=first.serve_forever, daemon=True).start()
        second.serve_forever()
