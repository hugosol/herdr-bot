import { setTimeout as delay } from 'node:timers/promises';
import { win32 } from 'node:path';
import { runJson, type WorkspaceFailure } from '../sdk.mjs';
import type { AgentHostSeams } from '../seams.mjs';

export interface Config {
    workspace_name: string;
    app_executable?: string;
    core_executable?: string;
}
export interface Prepared { space: string }

export const seams = {
    validateConfig(config) {
        return row(config) && text(config.workspace_name)
            && Object.entries(config).every(([key, value]) =>
                ['workspace_name', 'app_executable', 'core_executable'].includes(key) && text(value) && !value.includes('\0'));
    },

    launch: {
        captureEnv: ['HC_TERMINAL_ID', 'HC_TERMINAL_SOCKET'],
        async prepare({ cwd, config }) {
            const spaces = await layout(config).catch(() => undefined);
            const space = select(spaces, cwd, config.workspace_name);
            if (typeof space !== 'string') return { effect: 'not_started', reason: space };
            return { prepared: { space } };
        },

        async observe({ receipt, binding, prepared: { space }, config, harness }) {
            const target = await receipt.then(result => result.target, () => undefined);
            const proof = await binding?.();
            const terminal = proof?.origin.HC_TERMINAL_ID;
            const socket = proof?.origin.HC_TERMINAL_SOCKET;
            if (!proof || !address(terminal) || !text(socket) || !(process.platform === 'win32' ? /^\\\\\.\\pipe\\[^\\/:\p{Cc}]+$/iu.test(socket) : socket.startsWith('/'))) {
                return { effect: 'unknown', target };
            }
            const spawn = { ...proof, terminal, socket };
            const current = await observe(config, space, spawn).catch(() => undefined);
            // A witnessed spawn survives a failed observation, but a PID is
            // admission evidence only after the layout and core agree.
            if (!current || target && (current.tab !== target.tab || spawn.terminal !== target.terminal)) {
                return { effect: 'started', target };
            }
            // In a Windows PTY OMP runs its session in a supervised Bun child.
            return { effect: 'started', pid: spawn.pid, allowDescendants: harness.kind === 'omp',
                target: { space, tab: current.tab, terminal: spawn.terminal, owner: current.owner } };
        },
    },

    focus: {
        verify: ({ target, config }) => owns(target, config, 'focus'),
        async confirm({ target, config }) {
            const status = await runJson(config.app_executable ?? 'herdr-app', ['status']).catch(() => undefined);
            return row(status) && status.space === target.space && status.tab === target.tab && status.focused_pane === target.owner!.pane;
        },
    },

    close: {
        verify: ({ target, config }) => owns(target, config, 'close'),
        async confirm({ target, config }) {
            // App queues the terminal shutdown. A command receipt is not an exit.
            const deadline = performance.now() + 2000;
            do {
                try {
                    process.kill(target.owner!.pid, 0);
                } catch (error) {
                    if ((error as NodeJS.ErrnoException).code !== 'ESRCH') return false;
                    const spaces = await layout(config).catch(() => undefined);
                    return !!spaces && spaces.every(s => Array.isArray(s.tabs) && s.tabs.every(t => row(t) && t.id !== target.tab));
                }
                await delay(25);
            } while (performance.now() < deadline);
            return false;
        },
    },
} satisfies AgentHostSeams<Config, Target, Prepared>;

type Row = Record<string, unknown>;
export function row(value: unknown): value is Row {
    return typeof value === 'object' && value !== null && !Array.isArray(value);
}
export function text(value: unknown): value is string {
    return typeof value === 'string' && value.trim().length > 0;
}

async function layout(config: Config) {
    const result = await runJson(config.app_executable ?? 'herdr-app', ['ls']);
    if (!row(result) || !Array.isArray(result.spaces) || !result.spaces.every(row)) throw new Error('Invalid App layout');
    return result.spaces;
}

function select(spaces: Row[] | undefined, cwd: string, fallback: string): string | WorkspaceFailure {
    const leaf = win32.parse(cwd).base;
    if (!spaces || spaces.some(s => !text(s.name) || !text(s.id))) {
        return { container: 'Space', name: leaf || fallback, issue: 'query-failed' };
    }
    const name = leaf && spaces.some(s => s.name === leaf) ? leaf : fallback;
    const space = spaces.find(s => s.name === name);
    if (!space) return { container: 'Space', name, issue: 'not-found' };
    if (spaces.some(s => s !== space && s.name === name)) return { container: 'Space', name, issue: 'ambiguous' };
    if (spaces.some(s => s !== space && s.id === space.id)) return { container: 'Space', name, issue: 'duplicate-id' };
    if (text(space.machine)) return { container: 'Space', name, issue: 'not-local' };
    if (space.machine !== null || !Array.isArray(space.tabs) || !text(space.id)) {
        return { container: 'Space', name, issue: 'unavailable' };
    }
    return space.id;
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
export type Target = Location & { owner?: Owner };

function pid(value: unknown): value is number {
    return typeof value === 'number' && Number.isInteger(value) && value > 0 && value <= 0xffffffff;
}
export function address(value: unknown): value is string {
    return text(value) && /^t[1-9a-z][0-9a-z]*$/.test(value);
}
function sameDirectory(actual: unknown, expected: string) {
    return text(actual) && win32.isAbsolute(actual) && win32.relative(actual, expected) === '';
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

async function owns(target: Target, config: Config, operation: 'focus' | 'close') {
    const { owner } = target;
    if (!owner || owner.terminal !== target.terminal) return false;
    const current = await observe(config, target.space, owner).catch(() => undefined);
    return !!current && current.tab === target.tab && current.owner.pane === owner.pane
        && current.owner.core === owner.core && current.owner.corePid === owner.corePid
        && current.owner.root === owner.root && (operation !== 'close' || current.count === 1);
}
