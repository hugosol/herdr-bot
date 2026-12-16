import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { join } from 'node:path';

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
                export { agentCommand } from './agent-command.mts';
                if (import.meta.main) await import('./app-launch.mjs');
            `,
        },
        outfile: join(lib, 'agent-host-sdk.mjs'),
        bundle: true,
        platform: 'node',
        target: 'node22.19',
        format: 'esm',
    });
    const types = await readFile(new URL('./sdk.d.mts', import.meta.url), 'utf8');
    await writeFile(join(lib, 'agent-host-sdk.d.mts'), `${types}
export function agentCommand(agent: LaunchRequest['agent']): { executable: string; prefixArgs: string[] } | undefined;
`);

    // Keep the TypeScript editable. The App PTY executes the SDK itself, not the Worker.
    await mkdir(hosts, { recursive: true });
    const sdk = "'../lib/agent-host-sdk.mjs'";
    for (const file of ['app.mts', 'tui.mts', 'direct.mts']) {
        const source = await readFile(new URL(file, import.meta.url), 'utf8');
        await writeFile(join(hosts, file), source
            .replace("'./sdk.mjs'", sdk)
            .replace("'./agent-command.mts'", sdk)
            .replace("'app-launch.mjs'", sdk));
    }
}
