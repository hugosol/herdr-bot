import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { once } from 'node:events';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { delimiter, join } from 'node:path';
import test from 'node:test';
import tui from './herdr-tui/index.mts';

// S5: run real SDK commands against a private CLI. Its log shows where the
// external effects happened and whether binding had finished before start.
const config = { executable: process.execPath, workspace_name: 'default' };
const request = {
    harness: 'pi', cwd: 'C:\\work\\项目 one\\', title: 'Agent 01',
    env: { LAUNCH: 'with spaces & = 中文' }, args: ['-e', 'a "quote"', '-e', '二'],
};
const location = { workspace_id: 'w2', tab_id: 'w2:t2', pane_id: 'w2:p2', terminal_id: 'term_2233' };
const workspaces = [
    { workspace_id: 'w1', label: 'default', tab_count: 1 },
    { workspace_id: 'w2', label: '项目 one', tab_count: 2 },
];
test('P5: configuration requires an explicit local CLI and nonempty default', () => {
    assert.equal(tui.validateConfig(config), true);
    for (const invalid of [{ executable: '' }, { workspace_name: ' ' }, { machine: 'remote' }, { session: '--remote' }]) {
        assert.equal(tui.validateConfig({ ...config, ...invalid }), false);
    }
});

function cli(t, state = {}) {
    const previous = process.cwd();
    const dir = mkdtempSync(join(tmpdir(), 'tui-'));
    process.chdir(dir);
    t.after(() => { process.chdir(previous); rmSync(dir, { recursive: true }); });
    writeFileSync('state', JSON.stringify({ workspaces, location, cwd: request.cwd, ...state }));
    for (const command of ['api', 'tab', 'agent', 'pane']) writeFileSync(command, `
        const fs = require('node:fs');
        const args = [${JSON.stringify(command)}, ...process.argv.slice(2)];
        fs.appendFileSync('log', JSON.stringify(args) + '\\n');
        const { workspaces, location, cwd, protocol = 22, failQuery, agent, pid, shellName, session,
            startError, created, observed, paneChange, focusWorks, shell = 123, split } = JSON.parse(fs.readFileSync('state'));
        if (args[0] === 'api' && failQuery) process.exit(1);
        if (args[1] === 'process-info' && shellName === null) process.exit(1);
        if (args[1] === 'start') fs.writeFileSync('attempted', args[2]);
        const currentPid = fs.existsSync('attempted') ? pid ?? shell : shell;
        if (args[1] === 'close') fs.writeFileSync('closed', args[2]);
        if (args[1] === 'focus') fs.writeFileSync('focused', args[2]);
        const focused = focusWorks && fs.existsSync('focused') &&
            [location.tab_id, location.pane_id].includes(fs.readFileSync('focused','utf8'));
        const tab = { ...location, pane_count:1 };
        const snapshot = { ...session, protocol, workspaces,
            tabs:[tab], panes:[{ ...location, cwd, agent, ...paneChange }],
            focused_workspace_id:focused && location.workspace_id, focused_tab_id:focused && location.tab_id,
            focused_pane_id:focused && location.pane_id };
        if (split) snapshot.panes.push({ ...location, pane_id:'w2:p3', terminal_id:'neighbor' });
        if (fs.existsSync('closed')) { snapshot.tabs = []; snapshot.panes = []; }
        if (args[1] === 'start' && agent && fs.existsSync('wait-for-proof')) {
            // A native launch can wait for admission before its CLI returns.
            const timer = setTimeout(() => process.exit(1), 3000);
            const watcher = fs.watch('.', () => {
                if (fs.existsSync('admitted')) { clearTimeout(timer); watcher.close(); }
            });
            fs.writeFileSync('waiting', args[2]);
        }
        if (args[1] === 'start' && startError) {
            console.error(JSON.stringify({id:'cli:agent:start', ...startError}));
            process.exit(1);
        }
        const owner = { ...location, agent, name:args[2], interactive_ready:true };
        const result = {
            'api snapshot': { type:'session_snapshot', snapshot },
            'tab create': { type:'tab_created', tab, root_pane:{ ...location, cwd, ...created } },
            'tab focus': { type:'ok' },
            'tab close': { type:'ok' },
            'pane process-info': { type:'pane_process_info', process_info:{ pane_id:location.pane_id, shell_pid:shell,
                foreground_processes:[{pid:currentPid, cwd, name:shellName ?? 'pwsh.exe'}] } },
            'agent start': agent && { type:'agent_started', agent:owner },
            'agent get': agent && { type:'agent_info', agent:{ ...owner, ...observed } },
        }[args.slice(0,2).join(' ')];
        if (result) console.log(JSON.stringify({result}));
        else if (args[0]==='agent' && args[1]==='start') {
            console.error(JSON.stringify({id:'cli:agent:start',error:{code:'agent_pane_busy',message:'busy'}}));
            process.exitCode = 1;
        } else process.exitCode = 2;
    `);
    return () => existsSync('log') ? readFileSync('log','utf8').trim().split('\n').map(JSON.parse) : [];
}

test('P4/P53: matching cwd wins; a busy Pane remains bound before Pi start is attempted', async t => {
    const calls = cli(t);
    let bound;
    const result = await tui.launch(request, config, ({ target }) => {
        assert.ok(calls().some(([cmd, op]) => cmd === 'tab' && op === 'create'));
        assert.ok(!calls().some(([cmd]) => cmd === 'agent'));
        bound = structuredClone(target);
    });
    assert.equal(result.effect, 'not_started');
    assert.ok(bound);
    assert.deepEqual(result.target, bound);
    const create = calls().find(([cmd]) => cmd === 'tab');
    for (const [option, value] of [['--workspace','w2'], ['--cwd',request.cwd], ['--label',request.title], ['--env','LAUNCH=with spaces & = 中文']]) {
        assert.equal(create[create.indexOf(option) + 1], value);
    }
    const [start] = calls().filter(([cmd]) => cmd === 'agent');
    assert.equal(start[start.indexOf('--pane') + 1], 'w2:p2');
    assert.equal(start[start.indexOf('--kind') + 1], 'pi');
    assert.deepEqual(start.slice(start.indexOf('--') + 1), request.args);
});

test('TUI selects the configured OMP and Bun for one Tab and refuses a missing program', async t => {
    const calls = cli(t);
    const path = process.env.PATH;
    const agentDir = join(process.cwd(), 'custom OMP');
    const bunDir = join(process.cwd(), 'custom Bun');
    mkdirSync(agentDir);
    mkdirSync(bunDir);
    const harnessPath = join(agentDir, 'omp.cmd');
    const bunPath = join(bunDir, 'bun.exe');
    const launch = () => tui.launch({ ...request, harness: 'omp', args: [], harnessPath, bunPath }, config);
    writeFileSync(harnessPath, '');
    assert.deepEqual(await launch(), { effect: 'not_started', reason: 'unavailable' });
    assert.deepEqual(calls(), []);
    writeFileSync(bunPath, '');
    writeFileSync(join(agentDir, 'bun.exe'), '');
    writeFileSync(join(bunDir, 'omp.cmd'), '');
    assert.deepEqual(await launch(), { effect: 'not_started', reason: 'unavailable' });
    assert.deepEqual(calls(), []);
    rmSync(join(bunDir, 'omp.cmd'));
    await launch();
    const create = calls().find(([cmd, op]) => cmd === 'tab' && op === 'create');
    assert.ok(create.includes('PATH=' + [bunDir, agentDir, path].join(delimiter)));
    assert.equal(process.env.PATH, path);
});

// Herdr passes PowerShell strings to the npm shim. Windows PowerShell 5.1
// then flattens them into a native command line, unlike PowerShell 7.
for (const shellName of ['powershell.exe', 'cmd.exe']) test(
    `Windows PowerShell binder preserves quotes and boundaries in a ${shellName} pane`,
    { skip: process.platform !== 'win32' }, async t => {
    const calls = cli(t, { shellName });
    const args = ['-e', '目录 "a b"', '-e', 'C:\\dir with space\\', '', 'before" space', 'a\\"b'];
    await tui.launch({ ...request, args }, config);
    const start = calls().find(([, op]) => op === 'start');
    writeFileSync('args.json', JSON.stringify(start.slice(start.indexOf('--') + 1)));
    writeFileSync('observe.cjs', 'require("node:fs").writeFileSync("received", JSON.stringify(process.argv.slice(2)))');
    execFileSync('powershell.exe', ['-NoProfile', '-Command',
        '$values = Get-Content -Encoding UTF8 -Raw args.json | ConvertFrom-Json; & node.exe observe.cjs $values']);
    assert.deepEqual(JSON.parse(readFileSync('received')), args);
});

test('P5: unknown shell cannot silently lose argument quotes or the newly bound target', async t => {
    const calls = cli(t, { shellName: null });
    const result = await tui.launch(request, config);
    assert.equal(result.effect, 'not_started');
    assert.equal(result.reason, 'unavailable');
    assert.ok(result.target);
    assert.deepEqual(calls().filter(([, op]) => op === 'start'), []);
});

// A local default must not mask a failed or ambiguous lookup, including a
// remote match. Reject before creating any Tab, not just before agent start.
for (const [name, state, issue, label = '项目 one'] of [
    ['duplicate name', { workspaces: [...workspaces, { ...workspaces[1], workspace_id: 'w3' }] }, 'ambiguous'],
    ['reused ID', { workspaces: [...workspaces, { workspace_id: 'w2', label: 'other' }] }, 'duplicate-id'],
    ['failed inventory', { failQuery: true }, 'query-failed'],
    ['unidentified workspace', { workspaces: [workspaces[0], { workspace_id: 'w2' }] }, 'query-failed'],
    ['unrecognized session protocol', { protocol: 0 }, 'query-failed'],
    ['unknown session owner', { session: { machine_id: null } }, 'query-failed'],
    ['remote session', { session: { remote: true } }, 'not-local'],
    ['unavailable matching workspace', { workspaces: [workspaces[0], { ...workspaces[1], tab_count: 0 }] }, 'unavailable'],
    ['remote match', { workspaces: [workspaces[0], { ...workspaces[1], machine_id: 'ssh' }] }, 'not-local'],
    ['remote default', { workspaces: [{ ...workspaces[0], remote: true }] }, 'not-local', 'default'],
    ['ambiguous default', { workspaces: [workspaces[0], { workspace_id: 'w3', label: 'default' }] }, 'ambiguous', 'default'],
    ['missing default', { workspaces: [] }, 'not-found', 'default'],
]) test(`P5: ${name} cannot launch into another Workspace`, async t => {
    const calls = cli(t, state);
    assert.deepEqual(await tui.launch(request, config), {
        effect: 'not_started', reason: { container: 'Workspace', name: label, issue },
    });
    assert.deepEqual(calls().filter(([cmd]) => cmd !== 'api'), []);
});

// Resume with no leaf, or no match: the display fallback must neither
// redirect cwd nor substitute the shell PID for the actual foreground owner.
for (const cwd of ['C:\\', 'C:\\work\\missing']) test(`P4: OMP Resume from ${cwd} uses the local default`, async t => {
    const calls = cli(t, { agent: 'omp', cwd, pid: 456, location: {
        workspace_id: 'w1', tab_id: 'w1:t2', pane_id: 'w1:p2', terminal_id: 'term_12',
    } });
    const args = ['--session', 'C:\\saved histories\\selected.jsonl'];
    const result = await tui.launch({ ...request, harness: 'omp', args, cwd }, config);
    const create = calls().find(([cmd]) => cmd === 'tab');
    assert.equal(create[create.indexOf('--workspace') + 1], 'w1');
    assert.equal(create[create.indexOf('--cwd') + 1], cwd);
    const start = calls().find(([, op]) => op === 'start');
    assert.deepEqual(start.slice(start.indexOf('--') + 1), args);
    assert.equal(result.effect, 'started');
    assert.equal(result.pid, 456);
    assert.deepEqual(calls().filter(([, op]) => ['run', 'prompt', 'send-text', 'send-keys', 'send-input'].includes(op)), []);
});

// Only pre-write busy proves refusal. Failed readiness is a started agent;
// uncertain CLI replies must not erase the target, trigger a retry or bind
// an unrelated foreground PID (even if the navigation IDs still match).
for (const [description, startError, effect, observed, expectedPid] of [
    ['timeout', { error: { code: 'timeout' } }, 'unknown', undefined, 456],
    ['blocked', { error: { code: 'agent_not_ready' } }, 'started', undefined, 456],
    ['contradictory reply', { result: {}, error: { code: 'agent_pane_busy' } }, 'unknown', undefined, 456],
    ['replaced terminal', { error: { code: 'agent_start_failed' } }, 'unknown', { terminal_id: 'new' }, undefined],
]) test(`P53: ${description} keeps the bound target and only independently verifiable evidence`, async t => {
    const calls = cli(t, { agent: 'pi', pid: 456, startError, observed });
    let bound;
    const result = await tui.launch(request, config, binding => { if (binding.target) bound = structuredClone(binding.target); });
    assert.equal(result.effect, effect);
    assert.ok(bound);
    assert.deepEqual(result.target, bound);
    assert.equal(result.pid, expectedPid);
    assert.equal(calls().filter(([, op]) => op === 'start').length, 1);
});

test('P5: a newly created terminal with a conflicting cwd never receives the launch command', async t => {
    const calls = cli(t, { created: { cwd: 'C:\\unrelated' } });
    const result = await tui.launch(request, config);
    assert.equal(result.effect, 'not_started');
    assert.equal(result.reason, 'placement');
    assert.deepEqual(calls().filter(([cmd]) => cmd === 'agent'), []);
});

// Reuse only serialized public results. A successful command with unchanged
// native focus must not be reported as success, and replacement must prevent it.
test('P53: a rejected launch can focus its surviving terminal but never a replacement', async t => {
    // Inherit the console; CREATE_NO_WINDOW gives this witness a separate
    // conhost child, unlike an idle Herdr shell.
    const shell = spawn(process.execPath, ['-e', 'process.stdin.resume()']);
    t.after(async () => {
        const closed = once(shell, 'close');
        shell.stdin.end();
        await closed;
    });
    const calls = cli(t, { shell: shell.pid });
    const { target } = JSON.parse(JSON.stringify(await tui.launch(request, config)));
    assert.equal(await tui.focus(target, config), false);
    const state = JSON.parse(readFileSync('state'));
    writeFileSync('state', JSON.stringify({ ...state, focusWorks: true }));
    assert.equal(await tui.focus(target, config), true);
    writeFileSync('state', JSON.stringify({ ...state, paneChange: { terminal_id: 'replacement' } }));
    assert.equal(await tui.focus(target, config), false);
    assert.deepEqual(calls().filter(([, op]) => op === 'focus'), [
        ['tab', 'focus', 'w2:t2'], ['tab', 'focus', 'w2:t2'],
    ]);
});

test('P53: foreground proof can admit OMP while its start command is waiting for readiness', async t => {
    cli(t, { agent: 'omp', pid: 456 });
    writeFileSync('wait-for-proof', '');
    const result = await tui.launch({ ...request, harness: 'omp', args: [] }, config, binding => {
        if (binding.pid === 456 && binding.allowDescendants && existsSync('waiting')) writeFileSync('admitted', '');
    });
    assert.equal(result.effect, 'started');
    assert.equal(result.pid, 456);
});

// Losing the start receipt does not forfeit control of the verified process.
// The CLI can remove its Tab without terminating it, so the test process is
// the long-lived foreground witness; no signal is sent to stop it.
test('P53: close refuses changed owner or scope and requires actual exit', async t => {
    const calls = cli(t, { agent: 'pi', pid: process.pid, startError: { error: { code: 'timeout' } } });
    const { target, pid } = JSON.parse(JSON.stringify(await tui.launch(request, config)));
    const state = JSON.parse(readFileSync('state'));
    for (const change of [
        { split: true }, { observed: { name: 'unrelated' } }, { pid: process.ppid },
        { workspaces: workspaces.map(row => ({ ...row, tab_count: 1,
            worktree: { repo_key: 'group', is_linked_worktree: row.workspace_id === 'w1' } })) },
    ]) {
        writeFileSync('state', JSON.stringify({ ...state, ...change }));
        assert.equal(await tui.close(target, config, { pid }), false);
        assert.deepEqual(calls().filter(([, op]) => op === 'close'), []);
    }
    writeFileSync('state', JSON.stringify(state));
    assert.equal(await tui.close(target, config, { pid }), false);
    assert.deepEqual(calls().filter(([, op]) => op === 'close'), [['tab', 'close', 'w2:t2']]);
});
