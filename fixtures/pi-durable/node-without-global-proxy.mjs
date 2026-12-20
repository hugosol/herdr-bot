import http from 'node:http';
import { syncBuiltinESMExports } from 'node:module';

Object.defineProperty(process.versions, 'node', { value: '22.19.0' });
http.setGlobalProxyFromEnv = undefined;
syncBuiltinESMExports();
await import('./bundle.mjs');
