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
                export { agentCommand, withLaunchPlan } from './agent-command.mts';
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
export interface ProcessBinding {
    nonce: string;
    bootstrap: number;
    parent: number;
    pid: number;
    cwd: string;
    terminal?: string;
    socket?: string;
}
export function withLaunchPlan<T>(
    request: LaunchRequest,
    program: { executable: string; prefixArgs: string[] },
    host: 'app' | 'terminal',
    run: (command: string[], binding: () => Promise<ProcessBinding | undefined>) => Promise<T>,
): Promise<T>;
`);

    // Keep the TypeScript editable. The App PTY executes the SDK itself, not the Worker.
    await mkdir(hosts, { recursive: true });
    for (const file of ['app.mts', 'tui.mts', 'direct.mts']) {
        const source = await readFile(new URL(file, import.meta.url), 'utf8');
        await writeFile(join(hosts, file), source.replace("'./sdk.mjs'", "'../lib/agent-host-sdk.mjs'")
            .replace("'./lib/", "'../lib/"));
    }
    for (const file of ['herdr-app.mts', 'herdr-tui.mts']) {
        const source = await readFile(new URL('lib/' + file, import.meta.url), 'utf8');
        await writeFile(join(lib, file), source.replace("'../sdk.mjs'", "'./agent-host-sdk.mjs'")
            .replace("'../agent-command.mts'", "'./agent-host-sdk.mjs'"));
    }
}
