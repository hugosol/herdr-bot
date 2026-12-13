import { fileURLToPath } from 'node:url';
import { build } from 'esbuild';
import manifest from './package.json' with { type: 'json' };

// The public agent entry also loads the interactive CLI and doesn't export AuthStorage.
const agent = import.meta.resolve('@earendil-works/pi-coding-agent');
await build({
  entryPoints: ['cli.mjs'],
  outfile: 'dist/cli.mjs',
  bundle: true,
  platform: 'node',
  target: `node${manifest.engines.node}`,
  format: 'esm',
  alias: { '#pi-core': fileURLToPath(new URL('./core', agent)) },
  // CommonJS dependencies still use require for Node built-ins.
  banner: { js: `import { createRequire } from 'node:module'; const require = createRequire(import.meta.url);` },
  minify: true,
  keepNames: true,
  logLevel: 'info',
});
