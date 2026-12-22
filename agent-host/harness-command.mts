import { readFileSync, statSync } from 'node:fs';
import { randomUUID } from 'node:crypto';
import { mkdir, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { delimiter, dirname, isAbsolute, join, win32 } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import type { LaunchRequest, ProcessBinding } from './sdk.mjs';

if (import.meta.main) await import('./bootstrap.mjs');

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

export function harnessCommand(harness: LaunchRequest['harness'], { harnessPath, bunPath }: Pick<LaunchRequest, 'harnessPath' | 'bunPath'> = {}):
    { executable: string; prefixArgs: string[] } | undefined {
    if (harnessPath) {
        if (!file(harnessPath)) return;
        if (!/\.(cmd|bat)$/i.test(harnessPath)) return { executable: harnessPath, prefixArgs: [] };
    }
    const directories = new Set<string>();
    if (!harnessPath || (harness === 'omp' && !bunPath)) {
        for (const dir of (process.env.PATH ?? '').split(delimiter)) if (isAbsolute(dir)) directories.add(dir);
        directories.add(dirname(process.execPath));
    }
    const executable = harness === 'pi' ? process.execPath : bunPath ?? bunExecutable(directories);
    if (!executable || (harness === 'omp' && bunPath && !file(bunPath))) return;
    // An explicit npm shim selects only its own installation, never another on PATH.
    for (const dir of harnessPath ? [dirname(harnessPath)] : directories) {
        const root = join(dir, 'node_modules', packages[harness]);
        const manifest = join(root, 'package.json');
        if (!file(manifest)) continue;
        const bin = JSON.parse(readFileSync(manifest, 'utf8')).bin?.[harness];
        if (typeof bin !== 'string' || !bin) return;
        const entry = join(root, bin);
        if (file(entry)) return { executable, prefixArgs: [entry] };
        return;
    }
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

// The template may put argv inside JSON. Allocate a name lazily, but do not
// write a plan until the command is ready to send to an external terminal.
export function terminalPlan() {
    const dir = join(tmpdir(), 'herdr-' + randomUUID());
    const nonce = randomUUID();
    return {
        command: [process.execPath, import.meta.filename, dir, nonce],
        async run<T>(request: LaunchRequest, program: { executable: string; prefixArgs: string[] },
            captureEnv: readonly string[], dispatch: (read: () => Promise<ProcessBinding | undefined>) => Promise<T>) {
            await mkdir(dir, { mode: 0o700 });
            try {
                await writeFile(join(dir, 'request'), JSON.stringify({
                    nonce, executable: program.executable, args: [...program.prefixArgs, ...request.args],
                    env: request.env, captureEnv,
                }), { flag: 'wx', mode: 0o600 });
                return await dispatch(() => binding(dir, nonce, request.cwd));
            } finally {
                await rm(dir, { recursive: true, force: true });
            }
        },
    };
}
