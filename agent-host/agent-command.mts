import { readFileSync, statSync } from 'node:fs';
import { randomUUID } from 'node:crypto';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { delimiter, dirname, isAbsolute, join, win32 } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import type { LaunchRequest } from './sdk.mjs';

if (import.meta.main) await import('./app-launch.mjs');

// Invoke the runtime directly. A .cmd shim both reinterprets arguments and
// gives the host a shell PID instead of the process reporting its identity.
const packages = { pi: '@earendil-works/pi-coding-agent', omp: '@oh-my-pi/pi-coding-agent' };

function file(path: string) {
    return statSync(path, { throwIfNoEntry: false })?.isFile();
}

function bunExecutable(directories: Set<string>) {
    const bin = process.platform === 'win32' ? 'bun.exe' : 'bun';
    for (const dir of directories) {
        const bun = join(dir, bin);
        if (file(bun)) return bun;
        const installed = join(dir, 'node_modules/bun/bin', bin);
        if (file(installed)) return installed;
    }
}

export function agentCommand(agent: 'pi' | 'omp'): { executable: string; prefixArgs: string[] } | undefined {
    const directories = new Set((process.env.PATH ?? '').split(delimiter).filter(isAbsolute));
    directories.add(dirname(process.execPath));
    const executable = agent === 'pi' ? process.execPath : bunExecutable(directories);
    if (!executable) return;
    for (const dir of directories) {
        const root = join(dir, 'node_modules', packages[agent]);
        const manifest = join(root, 'package.json');
        if (!file(manifest)) continue;
        const bin = JSON.parse(readFileSync(manifest, 'utf8')).bin?.[agent];
        if (typeof bin !== 'string' || !bin) return;
        const entry = join(root, bin);
        if (file(entry)) return { executable, prefixArgs: [entry] };
        return;
    }
}

export interface ProcessBinding {
    nonce: string;
    bootstrap: number;
    parent: number;
    pid: number;
    cwd: string;
    terminal?: string;
    socket?: string;
}

function pid(value: unknown): value is number {
    return typeof value === 'number' && Number.isInteger(value) && value > 0 && value <= 0xffffffff;
}

async function binding(dir: string, nonce: string, cwd: string): Promise<ProcessBinding | undefined> {
    const deadline = performance.now() + 5000;
    do {
        try {
            const value = JSON.parse(await readFile(join(dir, 'binding'), 'utf8'));
            if (value.nonce === nonce && pid(value.bootstrap) && pid(value.parent) && pid(value.pid) && value.pid !== value.bootstrap
                && value.pid !== value.parent && typeof value.cwd === 'string' &&
                win32.isAbsolute(value.cwd) && win32.relative(value.cwd, cwd) === '') return value;
            return;
        } catch (error) {
            if ((error as NodeJS.ErrnoException).code !== 'ENOENT') return;
        }
        await delay(25);
    } while (performance.now() < deadline);
}

export async function withLaunchPlan<T>(
    request: LaunchRequest,
    program: { executable: string; prefixArgs: string[] },
    host: 'app' | 'terminal',
    run: (command: string[], binding: () => Promise<ProcessBinding | undefined>) => Promise<T>,
): Promise<T> {
    const dir = await mkdtemp(join(tmpdir(), 'herdr-' + host + '-'));
    try {
        const nonce = randomUUID();
        await writeFile(join(dir, 'request'), JSON.stringify({
            host, nonce, executable: program.executable, args: [...program.prefixArgs, ...request.args], env: request.env,
        }), { flag: 'wx', mode: 0o600 });
        return await run([process.execPath, import.meta.filename, dir, nonce], () => binding(dir, nonce, request.cwd));
    } finally {
        await rm(dir, { recursive: true, force: true });
    }
}

