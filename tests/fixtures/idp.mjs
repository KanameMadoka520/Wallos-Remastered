// Local OpenID provider for the integration test. Everything, including the
// signing key, is created afresh for one test process. No external traffic.
import { createServer } from 'node:http';
import { createHash, generateKeyPairSync, sign } from 'node:crypto';

const { privateKey, publicKey } = generateKeyPairSync('rsa', { modulusLength: 2048 });
const jwk = { ...publicKey.export({ format: 'jwk' }), kid: 'fixture', alg: 'RS256', use: 'sig' };
const pending = new Map();
const encode = value => Buffer.from(JSON.stringify(value)).toString('base64url');
const hash = text => createHash('sha256').update(text).digest();
const basic = 'Basic ' + Buffer.from('wallos:' + process.env.TEST_SECRET).toString('base64');
let issuer;
const server = createServer(async (req, res) => {
  const url = new URL(req.url, issuer);
  const send = (payload, status = 200) => {
    res.writeHead(status, { 'content-type': 'application/json' });
    res.end(JSON.stringify(payload));
  };
  switch (url.pathname) {
    case '/.well-known/openid-configuration':
      return send({
        issuer, authorization_endpoint: issuer + '/authorize', token_endpoint: issuer + '/token',
        userinfo_endpoint: issuer + '/userinfo', jwks_uri: issuer + '/keys',
        id_token_signing_alg_values_supported: ['RS256'],
      });
    case '/keys':
      return send({keys: [jwk]});
    case '/authorize': {
      const flow = url.searchParams;
      if (flow.get('code_challenge_method') !== 'S256' || flow.get('client_id') !== 'wallos'
          || !flow.get('code_challenge') || !flow.get('nonce')) return send({}, 400);
      pending.set(flow.get('case'), flow);
      return send({ok: true});
    }
    case '/token': {
      let body = '';
      for await (const chunk of req) body += chunk;
      const params = new URLSearchParams(body);
      const code = params.get('code');
      const flow = pending.get(code);
      pending.delete(code);
      if (!flow || req.headers.authorization !== basic ||
          params.get('grant_type') !== 'authorization_code' ||
          params.get('redirect_uri') !== flow.get('redirect_uri') ||
          hash(params.get('code_verifier') || '').toString('base64url') !== flow.get('code_challenge')) {
        return send({}, 401);
      }
      const now = Math.floor(Date.now() / 1000);
      const payload = {
        iss: issuer, sub: 'alice', aud: 'wallos', iat: now, exp: now + 120,
        nonce: flow.get('nonce'), at_hash: hash(code).subarray(0, 16).toString('base64url'),
      };
      const cases = {
        nonce: { nonce: 'different' }, audience: { aud: 'other' },
        expired: { exp: now - 120 }, issuer: { iss: issuer + '/other' },
        multiple: { aud: ['wallos', 'calendar'] },
        authorized: { aud: ['wallos', 'calendar'], azp: 'wallos' },
        hash: { at_hash: 'unrelated' },
      };
      const data = encode({alg: 'RS256', kid: 'fixture'}) + '.' + encode({...payload, ...cases[code]});
      const signature = sign('RSA-SHA256', Buffer.from(data), privateKey).toString('base64url');
      return send({id_token: data + '.' + signature, access_token: code, token_type: 'Bearer', expires_in: 120});
    }
    case '/userinfo': {
      const access = req.headers.authorization;
      return send({
        sub: access === 'Bearer other' ? 'someone-else' : 'alice',
        email: 'other@example.invalid', email_verified: access !== 'Bearer unverified',
      });
    }
    default:
      send({}, 404);
  }
});
server.listen(0, '127.0.0.1', () => {
  issuer = 'http://127.0.0.1:' + server.address().port;
  console.log(issuer);
});
