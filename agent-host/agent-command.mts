import { existsSync, readFileSync } from 'node:fs';
import { delimiter, dirname, isAbsolute, join } from 'node:path';

// Invoke the runtime directly. A .cmd shim both reinterprets arguments and
// gives the host a shell PID instead of the process reporting its identity.
export function agentCommand(agent: 'pi' | 'omp'): { executable: string; prefixArgs: string[] } | undefined {
    const roots = (process.env.PATH ?? '').split(delimiter).filter(isAbsolute);
    roots.push(dirname(process.execPath));
    const pkg = agent === 'pi' ? '@earendil-works/pi-coding-agent' : '@oh-my-pi/pi-coding-agent';
    const bin = process.platform === 'win32' ? 'bun.exe' : 'bun';
    const executable = agent === 'pi' ? process.execPath : roots.flatMap(root =>
        [join(root, bin), join(root, 'node_modules/bun/bin', bin)]).find(existsSync);
    if (!executable) return;
    for (const root of roots) {
        const dir = join(root, 'node_modules', pkg);
        const manifest = join(dir, 'package.json');
        if (!existsSync(manifest)) continue;
        const entry = JSON.parse(readFileSync(manifest, 'utf8')).bin?.[agent];
        if (typeof entry === 'string' && entry && existsSync(join(dir, entry))) {
            return { executable, prefixArgs: [join(dir, entry)] };
        }
        return;
    }
}
