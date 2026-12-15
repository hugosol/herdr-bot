import { readFileSync, statSync } from 'node:fs';
import { delimiter, dirname, isAbsolute, join } from 'node:path';

// Never resolve from the zone or run an npm shell shim: the process created
// by the host must be the one that reports its native session to the panel.
const directories = new Set([...(process.env.PATH ?? '').split(delimiter).filter(isAbsolute), dirname(process.execPath)]);
const packages = { pi: '@earendil-works/pi-coding-agent', omp: '@oh-my-pi/pi-coding-agent' };

function file(path: string) {
    return statSync(path, { throwIfNoEntry: false })?.isFile();
}

function bunExecutable() {
    for (const dir of directories) {
        const bun = join(dir, 'bun.exe');
        if (file(bun)) return bun;
        const installed = join(dir, 'node_modules/bun/bin/bun.exe');
        if (file(installed)) return installed;
    }
}

export function agentCommand(agent: 'pi' | 'omp'): { executable: string, prefixArgs: string[] } | undefined {
    const executable = agent === 'pi' ? process.execPath : bunExecutable();
    if (!executable) return;
    for (const dir of directories) {
        const root = join(dir, 'node_modules', packages[agent]);
        const manifest = join(root, 'package.json');
        if (!file(manifest)) continue;
        const bin = JSON.parse(readFileSync(manifest, 'utf8')).bin?.[agent];
        if (typeof bin !== 'string') return;
        const entry = join(root, bin);
        if (file(entry)) return { executable, prefixArgs: [entry] };
        return;
    }
}
