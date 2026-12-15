import { randomUUID } from 'node:crypto';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { setTimeout as delay } from 'node:timers/promises';
import { tmpdir } from 'node:os';
import { join, win32 } from 'node:path';
import { agentCommand } from './agent-command.mts';
import { defineAgentHost, runJson } from './sdk.mjs';

interface Config {
    workspace_name: string;
    app_executable?: string;
    core_executable?: string;
}

type Row = Record<string, unknown>;
function row(value: unknown): value is Row {
    return typeof value === 'object' && value !== null && !Array.isArray(value);
}
function text(value: unknown): value is string {
    return typeof value === 'string' && value.trim().length > 0;
}

async function layout(config: Config) {
    const result = await runJson(config.app_executable ?? 'herdr-app', ['ls']);
    if (!row(result) || !Array.isArray(result.spaces) || !result.spaces.every(row)) throw new Error('Invalid App layout');
    return result.spaces;
}

function select(spaces: Row[], cwd: string, fallback: string) {
    if (spaces.some(s => !text(s.name) || !text(s.id))) return { reason: 'unavailable' } as const;
    const name = win32.parse(cwd).base;
    const preferred = name && spaces.some(s => s.name === name) ? name : fallback;
    const matches = spaces.filter(s => s.name === preferred);
    const space = matches[0];
    if (matches.length > 1 || space && spaces.filter(s => s.id === space.id).length !== 1) {
        return { reason: 'ambiguous' } as const;
    }
    if (!space || space.machine !== null || !Array.isArray(space.tabs) || !text(space.id)) {
        return { reason: 'placement' } as const;
    }
    return { space: space.id };
}

interface Location { space: string; tab: string; terminal: string }
interface Spawn {
    nonce: string;
    terminal: string;
    socket: string;
    bootstrap: number;
    parent: number;
    pid: number;
    cwd: string;
}
interface Owner extends Spawn {
    pane: string;
    core: string;
    corePid: number;
    root: number;
}
type Target = Location & { owner?: Owner };

function pid(value: unknown): value is number {
    return typeof value === 'number' && Number.isInteger(value) && value > 0 && value <= 0xffffffff;
}
function address(value: unknown): value is string {
    return text(value) && /^t[1-9a-z][0-9a-z]*$/.test(value);
}
function sameDirectory(actual: unknown, expected: string) {
    return text(actual) && win32.isAbsolute(actual) && win32.relative(actual, expected) === '';
}

// Only the launch-specific bootstrap can publish this receipt. Its parent
// is the PowerShell root on Windows; the shell itself is never the agent.
async function binding(dir: string, nonce: string, cwd: string): Promise<Spawn | undefined> {
    const deadline = performance.now() + 5000;
    do {
        try {
            const value = JSON.parse(await readFile(join(dir, 'binding'), 'utf8'));
            if (value.nonce === nonce && address(value.terminal) && text(value.socket)
                && (process.platform === 'win32' ? /^\\\\\.\\pipe\\[^\\/:\p{Cc}]+$/iu.test(value.socket) : value.socket.startsWith('/'))
                && pid(value.bootstrap) && pid(value.parent) && pid(value.pid) && value.pid !== value.bootstrap
                && value.pid !== value.parent && sameDirectory(value.cwd, cwd)) return value;
            return;
        } catch (error) {
            if ((error as NodeJS.ErrnoException).code !== 'ENOENT') return;
        }
        await delay(25);
    } while (performance.now() < deadline);
}

function members(list: unknown): Row[] {
    if (!Array.isArray(list) || !list.every(row)) throw new Error('Invalid App layout');
    return list;
}

// The CLI addresses panes and tabs globally. Do not accept a duplicate ID
// just because the first match happens to belong to the selected Space.
function locate(spaces: Row[], space: string, terminal: string) {
    let found;
    const ids = new Set<string>();
    for (const s of spaces) {
        if (!text(s.id) || ids.has(s.id)) return;
        ids.add(s.id);
        for (const tab of members(s.tabs)) {
            if (!text(tab.id) || ids.has(tab.id)) return;
            ids.add(tab.id);
            const entries = members(tab.terminals);
            for (const entry of entries) {
                if (!text(entry.pane) || ids.has(entry.pane)) return;
                ids.add(entry.pane);
                if (entry.terminal !== terminal || s.machine !== null) continue;
                if (found || s.id !== space) return;
                found = { tab: tab.id, pane: entry.pane, count: entries.length };
            }
        }
    }
    return found;
}

async function observe(config: Config, space: string, spawn: Spawn) {
    const core = config.core_executable ?? 'hc';
    // Pin the bootstrap's endpoint, never the Worker's HC_SESSION. As in
    // the Rust host, deny hc an auto-start state directory on disconnect.
    const options = { env: { HC_SOCKET: spawn.socket, XDG_STATE_HOME: process.execPath } };
    const [status, record, spaces] = await Promise.all([
        runJson(core, ['server', 'status', '--json'], options),
        runJson(core, ['get', spawn.terminal, '--json'], options),
        layout(config),
    ]);
    const location = locate(spaces, space, spawn.terminal);
    if (!location || !row(status) || !row(status.core) || !text(status.core.id) || !pid(status.pid)
        || !row(record) || record.address !== spawn.terminal || record.state !== 'live'
        || (record.pid !== spawn.bootstrap && record.pid !== spawn.parent)
        || !sameDirectory(record.cwd, spawn.cwd) || !Array.isArray(record.argv)
        || !record.argv.some(arg => arg === spawn.nonce || text(arg) && arg.split(/\s+/).includes(`'${spawn.nonce}'`))) return;
    process.kill(spawn.bootstrap, 0);
    process.kill(spawn.pid, 0);
    const owner: Owner = { ...spawn, pane: location.pane, core: status.core.id, corePid: status.pid, root: record.pid };
    return { owner, tab: location.tab, count: location.count };
}

async function owns(target: Target, config: Config, close: boolean) {
    const { owner } = target;
    if (!owner || owner.terminal !== target.terminal) return false;
    const current = await observe(config, target.space, owner).catch(() => undefined);
    return !!current && current.tab === target.tab && current.owner.pane === owner.pane
        && current.owner.core === owner.core && current.owner.corePid === owner.corePid
        && current.owner.root === owner.root && (!close || current.count === 1);
}

export default defineAgentHost<Config, Target>({
    validateConfig(config) {
        return row(config) && text(config.workspace_name)
            && Object.entries(config).every(([key, value]) =>
                ['workspace_name', 'app_executable', 'core_executable'].includes(key) && text(value) && !value.includes('\0'));
    },
    async focus(target, config) {
        if (!target.owner || !await owns(target, config, false)) return false;
        const cli = config.app_executable ?? 'herdr-app';
        const pane = target.owner.pane;
        const reply = await runJson(cli, ['do', 'pane.focus', JSON.stringify({ pane })]).catch(() => undefined);
        if (!row(reply) || reply.ok !== true) return false;
        const status = await runJson(cli, ['status']).catch(() => undefined);
        return row(status) && status.space === target.space && status.tab === target.tab && status.focused_pane === pane;
    },
    async close(target, config) {
        if (!target.owner || !await owns(target, config, true)) return false;
        // Do not grant confirmation to close a Space if this is now its last Tab.
        const reply = await runJson(config.app_executable ?? 'herdr-app', ['do', 'tab.close', JSON.stringify({ id: target.tab })])
            .catch(() => undefined);
        if (!row(reply) || reply.ok !== true) return false;
        // App queues the terminal shutdown. A command receipt is not an exit.
        const deadline = performance.now() + 2000;
        do {
            try {
                process.kill(target.owner.pid, 0);
            } catch (error) {
                if ((error as NodeJS.ErrnoException).code !== 'ESRCH') return false;
                const spaces = await layout(config).catch(() => undefined);
                return !!spaces && spaces.every(s => Array.isArray(s.tabs) && s.tabs.every(t => row(t) && t.id !== target.tab));
            }
            await delay(25);
        } while (performance.now() < deadline);
        return false;
    },
    async launch(request, config) {
        const spaces = await layout(config).catch(() => undefined);
        if (!spaces) return { effect: 'not_started', reason: 'unavailable' };
        const choice = select(spaces, request.cwd, config.workspace_name);
        if (choice.reason) return { effect: 'not_started', reason: choice.reason };
        const command = agentCommand(request.agent);
        if (!command) return { effect: 'not_started', reason: 'unavailable' };
        const dir = await mkdtemp(join(tmpdir(), 'herdr-app-'));
        try {
            const nonce = randomUUID();
            await writeFile(join(dir, 'request'), JSON.stringify({
                nonce, executable: command.executable, args: [...command.prefixArgs, ...request.args], env: request.env,
            }), { flag: 'wx', mode: 0o600 });
            const params = {
                space: choice.space, name: request.title, folder: request.cwd, focus: false,
                argv: [process.execPath, join(import.meta.dirname, 'app-launch.mjs'), dir, nonce],
            };
            const created = await runJson(config.app_executable ?? 'herdr-app', ['do', 'tab.new', JSON.stringify(params)])
                .catch(() => undefined);
            const space = choice.space;
            const target: Target | undefined = row(created) && created.space === space && text(created.tab) && address(created.terminal)
                ? { space, tab: created.tab, terminal: created.terminal } : undefined;
            const spawn = await binding(dir, nonce, request.cwd);
            if (!spawn) return { effect: 'unknown', target };
            const current = await observe(config, space, spawn).catch(() => undefined);
            // A witnessed spawn survives a failed observation, but a PID is
            // admission evidence only after the layout and core agree.
            if (!current || target && (current.tab !== target.tab || spawn.terminal !== target.terminal)) {
                return { effect: 'started', target };
            }
            // In a Windows PTY OMP runs its session in a supervised Bun child.
            return { effect: 'started', pid: spawn.pid, allowDescendants: request.agent === 'omp',
                target: { space, tab: current.tab, terminal: spawn.terminal, owner: current.owner } };
        } finally {
            await rm(dir, { recursive: true, force: true });
        }
    },
});
