import assert from 'node:assert/strict';
import { test } from 'node:test';
import http from 'node:http';
import https from 'node:https';
import net from 'node:net';
import { createHash } from 'node:crypto';
import { execFile, execFileSync } from 'node:child_process';
import { promisify } from 'node:util';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const execute = promisify(execFile);
const proxyModule = new URL('../pi-durable/proxy.mjs', import.meta.url).href;
const oauthModule = new URL('../pi-durable/node_modules/@earendil-works/pi-ai/dist/auth/oauth/openai-codex.js', import.meta.url).href;

async function listen(server) {
  for (let port = 55000; port < 56000; port++) {
    try {
      await new Promise((resolve, reject) => {
        const fail = error => { server.off('listening', ready); reject(error); };
        const ready = () => { server.off('error', fail); resolve(); };
        server.once('error', fail).once('listening', ready).listen(port, '127.0.0.1');
      });
      return port;
    } catch (error) {
      if (error.code !== 'EADDRINUSE') throw error;
    }
  }
  throw new Error('No owned high port available');
}

// Separate process: provider imports, native globals and inherited tool env must
// observe the same policy, without contaminating this test's loopback servers.
const child = String.raw`
  import assert from 'node:assert/strict';
  import http from 'node:http';
  import https from 'node:https';
  import net from 'node:net';
  import dns from 'node:dns';
  const [moduleUrl, oauthUrl, proxy, mode] = process.argv.slice(1);
  let directAttempts = 0;
  // Fail closed if a regression tries to use DNS/direct network rather than the
  // owned numeric loopback proxy. No real provider or credential is contacted.
  const lookup = dns.lookup;
  dns.lookup = function(host, ...args) {
    if (!['127.0.0.1', '::1', 'localhost'].includes(host)) {
      directAttempts++;
      throw new Error('External DNS forbidden in proxy test');
    }
    return lookup.call(this, host, ...args);
  };
  const { hostname: proxyHost, port: proxyPort } = new URL(proxy);
  const connect = net.Socket.prototype.connect;
  net.Socket.prototype.connect = function(...raw) {
    const args = Array.isArray(raw[0]) ? raw[0] : raw;
    const options = typeof args[0] === 'object' ? args[0] : { port: args[0], host: args[1] };
    const reject = () => {
      directAttempts++;
      throw new Error('External connection forbidden in proxy test');
    };
    if (String(options.port) !== proxyPort) reject();
    if (options.host !== proxyHost) {
      // Undici can keep the origin hostname and supply a lookup pinned to the proxy IP.
      const resolve = options.lookup;
      if (net.isIP(options.host) || typeof resolve !== 'function') reject();
      options.lookup = (host, opts, done) => resolve(host, opts, (err, address, family) => {
        if (err || (Array.isArray(address) ? address.some(a => a.address !== proxyHost) : address !== proxyHost)) reject();
        done(null, address, family);
      });
    }
    return connect.apply(this, raw);
  };
  const { configureProxy } = await import(moduleUrl);
  configureProxy(proxy);
  const { openaiCodexOAuth } = await import(oauthUrl);
  const request = (client, url) => new Promise((resolve, reject) => {
    const req = client.get(url, { signal: AbortSignal.timeout(3000) }, response => {
      let text = '';
      response.setEncoding('utf8').on('data', chunk => text += chunk).on('end', () => {
        if (response.statusCode !== 200) reject(new Error('Proxy refused request'));
        else resolve(text);
      });
    });
    req.on('error', reject);
  });
  const websocket = url => new Promise((resolve, reject) => {
    const ws = new WebSocket(url);
    const timer = setTimeout(() => { ws.close(); reject(new Error('WebSocket timeout')); }, 3000);
    ws.addEventListener('message', event => { clearTimeout(timer); ws.close(); resolve(event.data); }, { once: true });
    ws.addEventListener('error', () => { clearTimeout(timer); reject(new Error('WebSocket failed')); }, { once: true });
  });
  const refresh = () => openaiCodexOAuth.refresh({ refresh: 'owned-refresh-only' }, AbortSignal.timeout(3000));
  if (mode === 'success') {
    for (const scheme of ['http', 'https']) {
      const response = await fetch(scheme + '://owned-model.invalid/fetch', { signal: AbortSignal.timeout(3000) });
      assert.equal(await response.text(), 'proxied');
    }
    assert.equal(await request(http, 'http://owned-model.invalid/request'), 'proxied');
    assert.equal(await request(https, 'https://owned-model.invalid/request'), 'proxied');
    assert.equal(await websocket('ws://owned-model.invalid/socket'), 'proxied');
    assert.equal(await websocket('wss://owned-model.invalid/socket'), 'proxied');
    const credential = await refresh();
    assert.equal(credential.refresh, 'owned-rotated-refresh');
    assert.equal(credential.accountId, 'owned-account');
  } else {
    for (const scheme of ['http', 'https']) {
      // A forward proxy returns its 502 to fetch; a refused CONNECT fails before a response.
      await fetch(scheme + '://owned-model.invalid/blocked', { signal: AbortSignal.timeout(3000) }).then(
        response => {
          assert.equal(scheme, 'http');
          assert.equal(response.status, 502);
        },
        error => assert.ok(error instanceof TypeError, error),
      );
    }
    await assert.rejects(request(http, 'http://owned-model.invalid/blocked'));
    await assert.rejects(request(https, 'https://owned-model.invalid/blocked'));
    await assert.rejects(websocket('ws://owned-model.invalid/blocked'));
    await assert.rejects(websocket('wss://owned-model.invalid/blocked'));
    await assert.rejects(refresh());
  }
  assert.equal(directAttempts, 0, 'must never attempt direct DNS/network, even on proxy failure');
  console.log('PASS ' + mode);
`;

test('unified proxy covers HTTP(S), WS(S), real Codex OAuth refresh and no direct fallback', { timeout: 20000 }, async t => {
  const root = mkdtempSync(join(tmpdir(), 'durable-proxy-'));
  const cert = join(root, 'cert.pem');
  const key = join(root, 'key.pem');
  const sockets = new Set();
  const servers = [];
  const track = socket => { sockets.add(socket); socket.on('error', () => {}); socket.on('close', () => sockets.delete(socket)); };
  let rejectProxy = false;
  const visits = [];
  const tunnels = [];
  try {
    execFileSync('openssl', ['req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-keyout', key, '-out', cert,
      '-days', '1', '-subj', '/CN=owned-model.invalid', '-addext', 'subjectAltName=DNS:owned-model.invalid,DNS:auth.openai.com'],
    { stdio: 'pipe', timeout: 5000 });
    const reply = async (req, res) => {
      let body = '';
      for await (const chunk of req) body += chunk;
      visits.push({ path: req.url, body });
      if (req.url === '/oauth/token') {
        const payload = Buffer.from(JSON.stringify({ 'https://api.openai.com/auth': { chatgpt_account_id: 'owned-account' } })).toString('base64url');
        res.setHeader('content-type', 'application/json');
        res.end(JSON.stringify({ access_token: 'owned.' + payload + '.owned', refresh_token: 'owned-rotated-refresh', expires_in: 3600 }));
      } else res.end('proxied');
    };
    const plain = http.createServer(reply);
    const secure = https.createServer({ cert: readFileSync(cert), key: readFileSync(key) }, reply);
    for (const server of [plain, secure]) {
      servers.push(server);
      server.on('connection', track);
      server.on('upgrade', (req, socket) => {
        visits.push({ path: req.url, websocket: true });
        const accept = createHash('sha1').update(req.headers['sec-websocket-key'] + '258EAFA5-E914-47DA-95CA-C5AB0DC85B11').digest('base64');
        socket.write('HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ' + accept + '\r\n\r\n');
        socket.end(Buffer.concat([Buffer.from([0x81, 7]), Buffer.from('proxied'), Buffer.from([0x88, 0])]));
      });
    }
    const plainPort = await listen(plain);
    const securePort = await listen(secure);
    const proxy = http.createServer((req, res) => {
      if (rejectProxy) { res.writeHead(502).end(); return; }
      const url = new URL(req.url);
      assert.equal(url.hostname, 'owned-model.invalid');
      const upstream = http.request({ host: '127.0.0.1', port: plainPort, path: url.pathname, method: req.method, headers: req.headers, agent: false }, response => {
        res.writeHead(response.statusCode, response.headers);
        response.pipe(res);
      });
      upstream.on('error', () => res.destroy());
      req.pipe(upstream);
    });
    servers.push(proxy);
    proxy.on('connection', track);
    function relay(socket, head, port, upgrade) {
      if (rejectProxy) { socket.end('HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n'); return; }
      const upstream = net.connect({ host: '127.0.0.1', port }, () => {
        if (upgrade) upstream.write(upgrade);
        else socket.write('HTTP/1.1 200 Connection Established\r\n\r\n');
        if (head.length) upstream.write(head);
        socket.pipe(upstream).pipe(socket);
      });
      track(upstream);
      socket.on('close', () => upstream.destroy());
      upstream.on('error', () => socket.destroy());
    }
    proxy.on('connect', (req, socket, head) => {
      tunnels.push(req.url);
      assert.ok(['owned-model.invalid:80', 'owned-model.invalid:443', 'auth.openai.com:443'].includes(req.url));
      relay(socket, head, req.url.endsWith(':443') ? securePort : plainPort);
    });
    proxy.on('upgrade', (req, socket, head) => {
      const url = new URL(req.url);
      assert.equal(url.origin, 'http://owned-model.invalid');
      const headers = Object.entries(req.headers).map(([key, value]) => key + ': ' + value);
      relay(socket, head, plainPort, ['GET ' + url.pathname + ' HTTP/1.1', ...headers, '', ''].join('\r\n'));
    });
    const proxyUrl = 'http://127.0.0.1:' + await listen(proxy);
    const env = { ...process.env, NODE_EXTRA_CA_CERTS: cert, NO_PROXY: '*', no_proxy: '*', HTTPS_PROXY: 'http://127.0.0.1:1', https_proxy: 'http://127.0.0.1:1' };
    for (const mode of ['success', 'failure']) {
      await t.test(mode, async () => {
        rejectProxy = mode === 'failure';
        const before = visits.length;
        const result = await execute(process.execPath, ['--input-type=module', '-e', child, proxyModule, oauthModule, proxyUrl, mode], { env, timeout: 8000 });
        assert.match(result.stdout, new RegExp('PASS ' + mode));
        if (rejectProxy) assert.equal(visits.length, before, 'failed proxy must not reach any destination');
        else {
          assert.equal(visits.filter(v => v.path === '/fetch').length, 2);
          assert.equal(visits.filter(v => v.path === '/request').length, 2);
          assert.equal(visits.filter(v => v.websocket).length, 2);
          const refresh = visits.find(v => v.path === '/oauth/token');
          assert.equal(new URLSearchParams(refresh.body).get('refresh_token'), 'owned-refresh-only');
          assert.ok(tunnels.includes('auth.openai.com:443'));
        }
      });
    }
  } finally {
    for (const socket of sockets) socket.destroy();
    await Promise.all(servers.map(server => new Promise(resolve => server.close(resolve))));
    rmSync(root, { recursive: true, force: true });
  }
});
