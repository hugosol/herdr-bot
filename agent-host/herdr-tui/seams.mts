import { randomBytes } from 'node:crypto';
import { statSync } from 'node:fs';
import { delimiter, dirname, join, win32 } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { runJson, type WorkspaceFailure } from '../sdk.mjs';
import type { AgentHostSeams } from '../seams.mjs';

export interface Config { executable: string; workspace_name: string; session?: string }
export interface Prepared { target: Target; args: readonly string[] }
export interface Checked { pid: number; snapshot: Snapshot }

export const seams = {
    validateConfig(config) {
        return text(config.executable) && text(config.workspace_name) &&
            (config.session === undefined || (text(config.session) && !config.session.startsWith('-'))) &&
            Object.keys(config).every(key => ['workspace_name', 'executable', 'session'].includes(key));
    },

    launch: {
        async prepare({ harness, config, cwd, title, env, bind, harnessPath, bunPath, nodePath }) {
            // Herdr starts an agent by kind inside the new Tab, not by executable.
            const entries = [harnessPath, harness.kind === 'omp' ? bunPath : nodePath].filter((path): path is string => !!path);
            if (entries.some(path => path.includes(delimiter) || !statSync(path, { throwIfNoEntry: false })?.isFile())) {
                return { effect: 'not_started', reason: 'unavailable' };
            }
            const directories = [...new Set(entries.map(dirname))];
            if (directories.length === 2) {
                const hasCommand = (dir: string, name: string) => ['', '.exe', '.com', '.cmd', '.bat', '.ps1']
                    .some(ext => statSync(join(dir, name + ext), { throwIfNoEntry: false })?.isFile());
                if (hasCommand(directories[0], harness.kind === 'omp' ? 'bun' : 'node')) {
                    if (hasCommand(directories[1], harness.kind)) return { effect: 'not_started', reason: 'unavailable' };
                    directories.reverse();
                }
            }
            const workspace = await placement(config, cwd);
            if ('issue' in workspace) return { effect: 'not_started', reason: workspace };
            const create = ['tab', 'create', '--workspace', workspace.workspace_id, '--cwd', cwd, '--label', title, '--no-focus'];
            for (const [key, value] of Object.entries(env)) create.push('--env', key + '=' + value);
            if (directories.length) {
                const search = [...directories, process.env.PATH].filter(Boolean);
                create.push('--env', 'PATH=' + search.join(delimiter));
            }
            const created = await command(config, create, 20_000).catch(() => undefined);
            if (!created) return { effect: 'not_started', reason: 'unavailable' };
            const { tab, root_pane: pane } = created;
            if (created.type !== 'tab_created' || !tab || !pane || tab.pane_count !== 1 ||
                pane.workspace_id !== workspace.workspace_id || tab.workspace_id !== workspace.workspace_id ||
                !text(tab.tab_id) || pane.tab_id !== tab.tab_id || !text(pane.pane_id) || !text(pane.terminal_id) ||
                !sameDirectory(pane.cwd, cwd)) return { effect: 'not_started', reason: 'placement' };
            const name = `bot_${randomBytes(12).toString('hex')}`;
            const target = { name, agent: harness.kind, cwd, workspace_id: workspace.workspace_id, tab_id: tab.tab_id,
                pane_id: pane.pane_id, terminal_id: pane.terminal_id };
            bind?.({ target });
            let nativeArgs = harness.args;
            if (harness.args.some(needsQuoting)) {
                const shell = await shellName(config, target).catch(() => undefined);
                if (!shell) return { effect: 'not_started', reason: 'unavailable', target };
                if (shell === 'powershell.exe' || shell === 'cmd.exe') nativeArgs = harness.args.map(legacyArg);
            }
            return { prepared: { target, args: nativeArgs } };
        },

        async observe({ receipt, config, bind, prepared: { target } }) {
            const outcome = receipt.then(reply => reply.effect ?? 'unknown', startFailure);
            // The native agent may need admission before Herdr considers it ready.
            // Observe until the bounded start command settles: even a slow start
            // can wait for admission. Never repeat start or authorize the shell PID.
            let pid;
            if (bind) {
                for (let wait = 200; ; wait = Math.min(wait * 2, 1_000)) {
                    if (await Promise.race([outcome, delay(wait, undefined, { ref: false })])) break;
                    pid = await foreground(config, target).catch(() => undefined);
                    if (pid) {
                        bind({ pid, allowDescendants: true });
                        break;
                    }
                }
            }
            const effect = await outcome;
            if (effect === 'not_started') return { effect, target };
            pid ??= await foreground(config, target).catch(() => undefined);
            return pid ? { effect, target, pid, allowDescendants: true } : { effect, target };
        },
    },

    focus: {
        async verify({ config, target, evidence }) {
            return await controlOwner(config, target, evidence?.pid).catch(() => undefined) ?? false;
        },
        async confirm({ config, target }) {
            const after = await layout(config).catch(() => undefined);
            return !!after && !!solePane(after, target) && after.focused_workspace_id === target.workspace_id &&
                after.focused_tab_id === target.tab_id && after.focused_pane_id === target.pane_id;
        },
    },

    close: {
        async verify({ config, target, evidence }) {
            const owner = await controlOwner(config, target, evidence?.pid).catch(() => undefined);
            return owner && safeClose(owner.snapshot, target) ? owner : false;
        },
        async confirm({ config, target, checked: owner }) {
            const after = await layout(config).catch(() => undefined);
            if (!after || after.tabs.some(tab => tab.tab_id === target.tab_id) ||
                after.panes.some(pane => pane.terminal_id === target.terminal_id || pane.pane_id === target.pane_id)) return false;
            const end = performance.now() + 2_000;
            while (alive(owner.pid) && performance.now() < end) await delay(50);
            return alive(owner.pid) === false;
        },
    },
} satisfies AgentHostSeams<Config, Target, Prepared, Checked>;

interface Workspace {
    workspace_id: string;
    label: string;
    tab_count: number;
    worktree?: { is_linked_worktree: boolean; repo_key: string };
}
interface Location { workspace_id: string; tab_id: string; pane_id: string; terminal_id: string }
export interface Target extends Location { name: string; agent: string; cwd: string }
interface Agent extends Location { name: string; agent: string; interactive_ready?: boolean; foreground_cwd?: string }
interface PaneProcesses {
    pane_id: string;
    shell_pid: number;
    foreground_processes?: { pid: number; cwd?: string; name?: string }[];
}
interface Tab { workspace_id: string; tab_id: string; pane_count: number }
interface Snapshot {
    protocol: number;
    workspaces: Workspace[];
    tabs: Tab[];
    panes: (Location & { agent?: string })[];
    focused_workspace_id?: string;
    focused_tab_id?: string;
    focused_pane_id?: string;
}
interface Receipt {
    type: string;
    agent?: Agent;
    process_info?: PaneProcesses;
    snapshot?: Snapshot;
    tab?: Tab;
    root_pane?: Location & { cwd: string };
}

export function sessionArgs(config: Config) {
    return config.session ? ['--session', config.session] : [];
}

export function result(json: unknown): Receipt {
    const response = json as { result?: Receipt; error?: unknown };
    if (response.error != null || !response.result) throw new Error('Invalid TUI response');
    return response.result;
}

async function command(config: Config, args: string[], timeout?: number) {
    return result(await runJson(config.executable, [...sessionArgs(config), ...args], { timeout }));
}

// Protocol 22 exposes one server's own workspaces. SSH requires an explicit
// --machine selector, never passed here. Don't apply this locality guarantee
// to other protocols or unfamiliar workspace records.
const snapshotFields = new Set(['version', 'protocol', 'workspaces', 'tabs', 'panes', 'layouts', 'agents',
    'focused_workspace_id', 'focused_tab_id', 'focused_pane_id']);
const workspaceFields = new Set(['workspace_id', 'label', 'active_tab_id', 'agent_status', 'focused',
    'number', 'pane_count', 'tab_count', 'tokens', 'worktree']);
const text = (value: unknown): value is string => typeof value === 'string' && !!value.trim();

async function inventory(config: Config) {
    const { type, snapshot } = await command(config, ['api', 'snapshot']);
    if (type !== 'session_snapshot' || snapshot?.protocol !== 22 || !Array.isArray(snapshot.workspaces) ||
        !Array.isArray(snapshot.tabs) || !Array.isArray(snapshot.panes) ||
        snapshot.workspaces.some(row => !text(row?.workspace_id) || !text(row.label))) throw new Error('Unknown TUI inventory');
    return snapshot;
}

function localLayout(snapshot: Snapshot) {
    return Object.keys(snapshot).every(key => snapshotFields.has(key)) &&
        snapshot.workspaces.every(row => Object.keys(row).every(key => workspaceFields.has(key)));
}

async function layout(config: Config) {
    const snapshot = await inventory(config);
    if (!localLayout(snapshot)) throw new Error('Unknown TUI inventory');
    return snapshot;
}

function remote(record: Snapshot | Workspace) {
    return ('remote' in record && record.remote === true) || ('machine_id' in record && text(record.machine_id));
}

async function placement(config: Config, cwd: string): Promise<Workspace | WorkspaceFailure> {
    const leaf = win32.parse(win32.normalize(cwd)).base;
    const snapshot = await inventory(config).catch(() => undefined);
    if (!snapshot) return { container: 'Workspace', name: leaf || config.workspace_name, issue: 'query-failed' };
    const { workspaces } = snapshot;
    const selected = (leaf && workspaces.find(row => row.label === leaf)) ||
        workspaces.find(row => row.label === config.workspace_name);
    if (!localLayout(snapshot)) {
        const nonLocal = remote(snapshot) || (selected && remote(selected));
        return { container: 'Workspace', name: selected?.label ?? (leaf || config.workspace_name),
            issue: nonLocal ? 'not-local' : 'query-failed' };
    }
    if (!selected) return { container: 'Workspace', name: config.workspace_name, issue: 'not-found' };
    const name = selected.label;
    if (workspaces.some(row => row !== selected && row.label === name)) {
        return { container: 'Workspace', name, issue: 'ambiguous' };
    }
    if (workspaces.some(row => row !== selected && row.workspace_id === selected.workspace_id)) {
        return { container: 'Workspace', name, issue: 'duplicate-id' };
    }
    if (!Number.isInteger(selected.tab_count) || selected.tab_count < 1) {
        return { container: 'Workspace', name, issue: 'unavailable' };
    }
    return selected;
}

function matches(target: Location, observed?: Location) {
    return observed?.terminal_id === target.terminal_id && observed.pane_id === target.pane_id &&
        observed.tab_id === target.tab_id && observed.workspace_id === target.workspace_id;
}

function sameDirectory(actual: unknown, expected: string) {
    return text(actual) && win32.isAbsolute(actual) && win32.relative(actual, expected) === '';
}

export function owns(target: Target, agent?: Agent): agent is Agent {
    return agent?.name === target.name && agent.agent === target.agent && matches(target, agent);
}

async function processes(config: Config, target: Location) {
    const { type, process_info: info } = await command(config, ['pane', 'process-info', '--pane', target.pane_id]);
    if (type !== 'pane_process_info' || info?.pane_id !== target.pane_id || !Number.isInteger(info.shell_pid) ||
        info.shell_pid <= 0) return;
    return info;
}

// Windows PowerShell's legacy native binder joins the npm shim's $args
// without escaping quotes, trailing slashes or empty arguments. Herdr passes
// strings to the shim. In a cmd pane Herdr also invokes the npm shim via
// Windows PowerShell; pwsh uses its own modern argument binder.
const needsQuoting = (arg: string) => !arg || arg.includes('"') || (arg.endsWith('\\') && /\s/.test(arg));
function legacyArg(arg: string) {
    if (!needsQuoting(arg)) return arg;
    return '"' + arg.replace(/(\\*)"/g, '$1$1""').replace(/(\\+)$/, '$1$1') + '"';
}

async function shellName(config: Config, target: Target) {
    // The new Pane may precede publication of its first foreground process.
    const end = performance.now() + 3_000;
    do {
        const info = await processes(config, target);
        if (info?.foreground_processes?.length) {
            const shell = info.foreground_processes.find(proc => proc.pid === info.shell_pid);
            return shell?.name?.toLowerCase();
        }
        await delay(100);
    } while (performance.now() < end);
}

async function foreground(config: Config, target: Target) {
    const { type, agent } = await command(config, ['agent', 'get', target.name]);
    if (type !== 'agent_info' || !owns(target, agent)) return;
    const info = await processes(config, target);
    if (info?.foreground_processes?.length !== 1) return;
    const { pid, cwd } = info.foreground_processes[0];
    if (pid !== info.shell_pid && Number.isInteger(pid) && pid > 0 && pid <= 0xffffffff &&
        sameDirectory(cwd ?? agent.foreground_cwd, target.cwd)) return pid;
}

function startFailure(error: unknown): 'not_started' | 'started' | 'unknown' {
    const failure = error as { code?: number; stderr?: string; stdout?: string };
    if (failure.code === 1 && failure.stderr && !failure.stdout) {
        try {
            const response = JSON.parse(failure.stderr);
            if (response.id === 'cli:agent:start' && response.result == null && response.error?.kind == null) {
                if (response.error?.code === 'agent_pane_busy') return 'not_started';
                if (response.error?.code === 'agent_not_ready') return 'started';
            }
        } catch { /* Not a structured rejection. */ }
    }
    return 'unknown';
}

function solePane(snapshot: Snapshot, target: Target) {
    const owners = snapshot.workspaces.filter(row => row.workspace_id === target.workspace_id);
    const tabs = snapshot.tabs.filter(tab => tab.tab_id === target.tab_id);
    const panes = snapshot.panes.filter(pane => pane.tab_id === target.tab_id || pane.pane_id === target.pane_id ||
        pane.terminal_id === target.terminal_id);
    if (owners.length === 1 && tabs.length === 1 && tabs[0].workspace_id === target.workspace_id &&
        tabs[0].pane_count === 1 && panes.length === 1 && matches(target, panes[0])) return panes[0];
}

function alive(pid: number) {
    try { process.kill(pid, 0); return true; }
    catch (error) { return (error as NodeJS.ErrnoException).code === 'ESRCH' ? false : undefined; }
}

async function controlOwner(config: Config, target: Target, expectedPid?: number) {
    const snapshot = await layout(config);
    const pane = solePane(snapshot, target);
    if (!pane) return;
    let pid;
    if (pane.agent != null || expectedPid !== undefined) {
        pid = await foreground(config, target);
        if (expectedPid !== undefined && pid !== expectedPid) return;
    } else {
        // A rejected start can leave the original shell, not a named agent.
        // Never apply that authority to another foreground command.
        const info = await processes(config, target);
        if (info?.foreground_processes?.length !== 1 || info.foreground_processes[0].pid !== info.shell_pid ||
            !sameDirectory(info.foreground_processes[0].cwd, target.cwd)) return;
        pid = info.shell_pid;
        // On Windows, Herdr 0.9.5 can report the shell itself as foreground
        // even while an unrelated child is running (including pane_busy).
        if (process.platform === 'win32') {
            const powershell = win32.join(process.env.SystemRoot!, 'System32/WindowsPowerShell/v1.0/powershell.exe');
            const busy = await runJson(powershell, ['-NoProfile', '-NonInteractive', '-Command',
                `$ErrorActionPreference='Stop'; [bool](Get-CimInstance Win32_Process -Filter "ParentProcessId = ${pid}") | ConvertTo-Json`]);
            if (busy !== false) return;
        }
    }
    if (pid && alive(pid)) return { pid, snapshot };
}

function safeClose(snapshot: Snapshot, target: Target) {
    const owner = snapshot.workspaces.find(row => row.workspace_id === target.workspace_id)!;
    const tree = owner.worktree;
    if (tree == null || tree.is_linked_worktree === true) return true;
    if (tree.is_linked_worktree !== false || !text(tree.repo_key)) return false;
    // Closing the primary's last Tab can close an entire worktree group.
    if (owner.tab_count > 1 && snapshot.tabs.some(tab => tab.workspace_id === owner.workspace_id &&
        tab.tab_id !== target.tab_id)) return true;
    return !snapshot.workspaces.some(row => row !== owner && row.worktree != null &&
        (!text(row.worktree.repo_key) || row.worktree.repo_key === tree.repo_key));
}
