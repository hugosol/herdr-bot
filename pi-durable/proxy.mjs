import * as http from 'node:http';

// Call before loading providers or credential adapters. This process belongs to
// one durable Agent; never change the backend's global networking policy.
export function configureProxy(proxy) {
  if (proxy == null) return;
  const url = new URL(proxy);
  if (url.protocol !== 'http:') throw new Error('Unsupported durable proxy protocol');
  if (typeof http.setGlobalProxyFromEnv !== 'function') throw new Error('Node lacks HTTP proxy support');

  // Explicit configuration wins over inherited proxies and bypass lists. Also
  // pass it to tools, though external programs may ignore these variables.
  for (const key of ['HTTP_PROXY', 'HTTPS_PROXY', 'ALL_PROXY']) {
    process.env[key] = proxy;
    process.env[key.toLowerCase()] = proxy;
  }
  process.env.NO_PROXY = '';
  process.env.no_proxy = '';
  process.env.NODE_USE_ENV_PROXY = '1';
  // Never fall back to a direct connection if proxy setup fails.
  http.setGlobalProxyFromEnv({ http_proxy: proxy, https_proxy: proxy, no_proxy: '' });
}
