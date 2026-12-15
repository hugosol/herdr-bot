import { readFileSync, statSync } from 'node:fs';
import { delimiter, dirname, isAbsolute, join } from 'node:path';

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
