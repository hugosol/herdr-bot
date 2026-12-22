import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { join } from 'node:path';
import { nodeTarget } from '../scripts/check-toolchain.mjs';

export default async function buildAgentHost(outputRoot) {
    const { build } = createRequire(new URL('../pi-durable/package.json', import.meta.url))('esbuild');
    const lib = join(outputRoot, 'lib');
    const hosts = join(outputRoot, 'agent-host');
    await build({
        absWorkingDir: import.meta.dirname,
        stdin: {
            resolveDir: import.meta.dirname,
            contents: `
                export * from './sdk.mjs';
                export { harnessCommand } from './harness-command.mts';
            `,
        },
        outfile: join(lib, 'agent-host-sdk.mjs'),
        bundle: true,
        platform: 'node',
        target: nodeTarget,
        format: 'esm',
    });
    await mkdir(hosts, { recursive: true });
    const source = file => readFile(new URL(file, import.meta.url), 'utf8');
    const types = await source('sdk.d.mts');
    await writeFile(join(lib, 'agent-host-sdk.d.mts'), `${types.replace("'./seams.mjs'", "'../agent-host/seams.mjs'")}
export function harnessCommand(harness: LaunchRequest['harness'], entries?: Pick<LaunchRequest, 'harnessPath' | 'bunPath'>): { executable: string; prefixArgs: string[] } | undefined;
`);
    const seams = await source('seams.d.mts');
    await writeFile(join(hosts, 'seams.d.mts'), seams.replace("'./sdk.mjs'", "'../lib/agent-host-sdk.mjs'"));

    for (const host of ['direct', 'herdr-app', 'herdr-tui']) {
        const dir = join(hosts, host);
        await mkdir(dir, { recursive: true });
        for (const file of ['index.mts', 'seams.mts']) {
            const text = await source(host + '/' + file);
            await writeFile(join(dir, file), text.replace("'../sdk.mjs'", "'../../lib/agent-host-sdk.mjs'"));
        }
    }
}
