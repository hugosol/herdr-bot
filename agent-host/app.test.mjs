import assert from 'node:assert/strict';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { watch } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { pathToFileURL } from 'node:url';
import host from './herdr-app/index.mts';
import buildAgentHost from './build.mjs';

// S5: use the public adapter with external App/core commands. Node resolves
// the CLIs' first argument (ls, do, get, ...) in this test's private cwd.
const config = { workspace_name: 'Default', app_executable: process.execPath, core_executable: process.execPath };
const local = { id: 'preferred', name: 'work', machine: null, tabs: [] };
const fallback = { ...local, id: 'default', name: 'Default' };
function fixture(t) {
    const old = process.cwd();
    const dir = mkdtempSync(join(tmpdir(), 'app-host-'));
    process.chdir(dir);
    t.after(() => {
        process.chdir(old);
        rmSync(dir, { recursive: true });
    });
    writeFileSync('ls', `console.log(require('node:fs').readFileSync('layout', 'utf8'))`);
    writeFileSync('do', `require('node:fs').appendFileSync('actions', process.argv[2] + '\\n')`);
    return { harness: 'pi', cwd: join(dir, 'work'), args: [], env: {}, title: 'Test' };
}

function installAgent(t) {
    const path = process.env.PATH;
    process.env.PATH = `${process.cwd()}${process.platform === 'win32' ? ';' : ':'}${path}`;
    t.after(() => { process.env.PATH = path; });
    const pkg = 'node_modules/@earendil-works/pi-coding-agent';
    mkdirSync(pkg, { recursive: true });
    writeFileSync(`${pkg}/package.json`, JSON.stringify({ bin: { pi: 'cli.mjs' } }));
    writeFileSync(`${pkg}/cli.mjs`, `
        import { writeFileSync, existsSync } from 'node:fs';
        writeFileSync('observed', JSON.stringify({ pid: process.pid, cwd: process.cwd(), args: process.argv.slice(2), env: process.env.MARK }));
        const watch = setInterval(() => { if (existsSync('exit')) clearInterval(watch) }, 20);
        setTimeout(() => process.exit(1), 12000).unref();
    `);
}

// The external App sends the requested argv to a real child. Only the
// terminal service and its CLI responses are simulated, not process proof.
async function withTerminal(t, mode, check, adapter = host) {
    const request = fixture(t);
    installAgent(t);
    mkdirSync(request.cwd);
    const socket = process.platform === 'win32' ? String.raw`\\.\pipe\app-host-test` : '/tmp/app-host-test';
    request.args = ['--session', '目录 "resume"', '--extension', 'a b', '--extension', 'other'];
    request.env.MARK = 'original value';
    writeFileSync('layout', JSON.stringify({ spaces: [fallback] }));
    writeFileSync('server', `
        if (process.env.HC_SOCKET !== ${JSON.stringify(socket)}) process.exit(1);
        console.log(JSON.stringify({core:{id:'primary'}, pid: ${process.pid}}));
    `);
    writeFileSync('get', `
        if (process.env.HC_SOCKET !== ${JSON.stringify(socket)} || process.argv[2] !== 't1') process.exit(1);
        console.log(require('node:fs').readFileSync('core', 'utf8'));
    `);
    writeFileSync('do', `
        const fs = require('node:fs');
        fs.appendFileSync('actions', process.argv[2] + '\\n');
        fs.writeFileSync('pending', process.argv[3]);
        fs.renameSync('pending', 'start');
        if ('${mode}' === 'lost') process.exit(1);
        console.log('${mode}' === 'invalid' ? '{broken' : JSON.stringify({space:'default',tab:'new',terminal:'t1'}));
    `);
    let child;
    const watcher = watch('.', (_, name) => {
        if (name !== 'start' || child) return;
        const { argv, folder, space } = JSON.parse(readFileSync('start'));
        const [exe, ...args] = argv;
        child = spawn(exe, args, { cwd: folder, env: { ...process.env, HC_TERMINAL_SOCKET: socket, HC_TERMINAL_ID: 't1' } });
        const tab = { id: 'new', terminals: [{ pane: 'p1', terminal: 't1' }] };
        writeFileSync('layout', JSON.stringify({ spaces: [{ ...fallback, tabs: [tab] }] }));
        writeFileSync('core', JSON.stringify({ address: 't1', state: 'live', pid: child.pid,
            cwd: mode === 'wrong-cwd' ? process.cwd() : folder, argv }));
        assert.equal(space, 'default');
    });
    try {
        const result = await adapter.launch(request, config);
        await check(result, request, child);
    } finally {
        watcher.close();
        writeFileSync(join(request.cwd, 'exit'), '');
        if (child && child.exitCode === null) await once(child, 'exit');
    }
}

test('portable App proves the harness PID separately from the PTY bootstrap', async t => {
    const root = mkdtempSync(join(tmpdir(), 'portable host #'));
    t.after(() => rmSync(root, { recursive: true }));
    await buildAgentHost(root);
    const { default: app } = await import(pathToFileURL(join(root, 'agent-host', 'herdr-app', 'index.mts')));
    await withTerminal(t, 'valid', (result, request, bootstrap) => {
        assert.equal(result.effect, 'started');
        assert.equal(result.target.owner.bootstrap, bootstrap.pid);
        assert.notEqual(result.pid, bootstrap.pid);
        const observed = JSON.parse(readFileSync(join(request.cwd, 'observed')));
        assert.deepEqual(observed, { pid: result.pid, args: request.args, env: 'original value', cwd: request.cwd });
    }, app);
});

// P4/P53: lost or non-JSON tab.new is not a launch rejection. A new live
// terminal on the actual core can prove the launch independently of that CLI.
for (const mode of ['lost', 'invalid']) {
    test(`App recovers a Resume on the default Space after a ${mode} tab.new reply`, t =>
        withTerminal(t, mode, async (result, request) => {
            assert.equal(readFileSync('actions', 'utf8'), 'tab.new\n');
            assert.equal(result.effect, 'started');
            assert.ok(result.target);
            const observed = JSON.parse(readFileSync(join(request.cwd, 'observed')));
            assert.deepEqual(observed, { pid: result.pid, args: request.args, env: 'original value', cwd: request.cwd });
        }));
}

test('App retains the witnessed spawn but withholds PID proof when core reports a different cwd', t =>
    withTerminal(t, 'wrong-cwd', async result => {
        assert.equal(result.effect, 'started');
        assert.equal(result.pid, undefined);
        assert.ok(result.target);
        assert.equal(await host.focus(result.target, config), false);
        assert.equal(await host.close(result.target, config), false);
        assert.equal(readFileSync('actions', 'utf8'), 'tab.new\n');
    }));

// S5: controls after serialization must use the original core even though a
// second one can answer for t1. A split makes Tab-wide close unsafe.
test('App refuses foreign or changed ownership and widened close before dispatch', t =>
    withTerminal(t, 'valid', async result => {
        const target = structuredClone(result.target);
        assert.ok(result.pid);
        const core = readFileSync('core');
        const server = readFileSync('server', 'utf8');
        writeFileSync('server', server.replace('primary', 'foreign'));
        assert.equal(await host.focus(target, config), false);
        assert.equal(await host.close(target, config), false);
        writeFileSync('server', server);
        for (const change of [{ pid: process.pid + 10 }, { cwd: process.cwd() }, { argv: ['another launch'] }]) {
            writeFileSync('core', JSON.stringify({ ...JSON.parse(core), ...change }));
            assert.equal(await host.focus(target, config), false);
            assert.equal(await host.close(target, config), false);
        }
        writeFileSync('core', core);
        const layout = JSON.parse(readFileSync('layout'));
        layout.spaces[0].tabs[0].terminals.push({ pane: 'other', terminal: 't2' });
        writeFileSync('layout', JSON.stringify(layout));
        assert.equal(await host.close(target, config), false);
        assert.equal(readFileSync('actions', 'utf8'), 'tab.new\n');
        writeFileSync('do', `
            const fs = require('node:fs');
            fs.appendFileSync('actions', process.argv[2] + ':' + JSON.parse(process.argv[3]).pane + '\\n');
            console.log('{"ok":true}');
        `);
        writeFileSync('status', `console.log(JSON.stringify({space:'default',tab:'new',focused_pane:'other'}))`);
        assert.equal(await host.focus(target, config), false);
        writeFileSync('status', `console.log(JSON.stringify({space:'default',tab:'new',focused_pane:'p1'}))`);
        assert.equal(await host.focus(target, config), true);
        assert.equal(readFileSync('actions', 'utf8'), 'tab.new\npane.focus:p1\npane.focus:p1\n');
    }));

// S5: tab.close can acknowledge a queued request without terminating the
// process. Its receipt alone must not turn into a confirmed close.
test('App does not report close success while the original process remains live', t =>
    withTerminal(t, 'valid', async result => {
        const layout = JSON.parse(readFileSync('layout'));
        layout.spaces[0].tabs.push({ id: 'other', terminals: [{ pane: 'p2', terminal: 't2' }] });
        writeFileSync('layout', JSON.stringify(layout));
        writeFileSync('do', `
            require('node:fs').appendFileSync('actions', process.argv[2] + ':' + JSON.parse(process.argv[3]).id + '\\n');
            console.log('{"ok":true}');
        `);
        assert.equal(await host.close(result.target, config), false);
        assert.equal(readFileSync('actions', 'utf8'), 'tab.new\ntab.close:new\n');
    }));

// P4/P53: a successful tab.new can leave an empty shell. It is a known
// destination, not evidence that the requested process was started.
test('App retains a created Tab without granting it process authority', async t => {
    const request = fixture(t);
    installAgent(t);
    writeFileSync('layout', JSON.stringify({ spaces: [fallback, local] }));
    writeFileSync('do', `
        const fs = require('node:fs');
        const action = JSON.parse(process.argv[3]);
        fs.appendFileSync('actions', JSON.stringify(action) + '\\n');
        const layout = JSON.parse(fs.readFileSync('layout'));
        layout.spaces[1].tabs.push({id:'new-tab', terminals:[{pane:'p1',terminal:'t1'}]});
        fs.writeFileSync('layout', JSON.stringify(layout));
        console.log(JSON.stringify({ space:action.space, tab:'new-tab', terminal:'t1' }));
    `);
    const result = await host.launch(request, config);
    const action = JSON.parse(readFileSync('actions', 'utf8'));
    assert.equal(action.space, 'preferred');
    assert.equal(action.folder, request.cwd);
    assert.equal(result.effect, 'unknown');
    assert.ok(result.target);
    assert.equal(result.pid, undefined);
});

// S5: an explicit empty default or CLI must not silently select a different
// deployment. Only omitted executable names use the PATH defaults.
test('App validates its own deployment settings before accepting launches', async () => {
    assert.notEqual(await host.validateConfig({ workspace_name: 'Default' }), false);
    for (const invalid of [{}, { workspace_name: ' ' }, { ...config, core_executable: '' },
        { ...config, app_executable: 42 }, { ...config, executable: 'herdr' }]) {
        assert.equal(await host.validateConfig(invalid), false);
    }
});

test('a drive root uses the configured default, not a Space named after the drive', async t => {
    const request = fixture(t);
    request.cwd = 'C:\\';
    writeFileSync('layout', JSON.stringify({ spaces: [{ ...local, name: 'C:' }, { ...fallback, machine: 'remote' }] }));
    const result = await host.launch(request, config);
    assert.equal(result.effect, 'not_started');
    assert.deepEqual(result.reason, { container: 'Space', name: 'Default', issue: 'not-local' });
    assert.equal(existsSync('actions'), false);
    installAgent(t);
    writeFileSync('layout', JSON.stringify({ spaces: [{ ...local, name: 'C:' }, fallback] }));
    writeFileSync('do', `require('node:fs').appendFileSync('actions', process.argv[3]); process.exit(1)`);
    const lost = await host.launch(request, config);
    assert.equal(lost.effect, 'unknown');
    assert.equal(lost.pid, undefined);
    const action = JSON.parse(readFileSync('actions', 'utf8'));
    assert.equal(action.space, 'default');
    assert.equal(action.folder, 'C:\\');
});

// P5: neither an ambiguous nor an unverifiable match means "absent", even
// with a healthy default. Check actual tab.new dispatch, not just the error.
test('App rejects unsafe Space choices before launch', async t => {
    const request = fixture(t);
    const twin = { ...local, id: 'second' };
    for (const [spaces, issue, name] of [
        [undefined, 'query-failed', 'work'],
        [[local, twin, fallback], 'ambiguous', 'work'],
        [[{ ...local, machine: 'elsewhere' }, fallback], 'not-local', 'work'],
        [[{ ...local, machine: undefined }, fallback], 'unavailable', 'work'],
        [[{ ...local, tabs: null }, fallback], 'unavailable', 'work'],
        [[{ ...local, name: null }, fallback], 'query-failed', 'work'],
        [[local, { ...fallback, id: local.id }], 'duplicate-id', 'work'],
        [[fallback, { ...fallback, id: 'second' }], 'ambiguous', 'Default'],
        [[{ ...fallback, machine: 'remote' }], 'not-local', 'Default'],
        [[], 'not-found', 'Default'],
    ]) {
        writeFileSync('layout', JSON.stringify({ spaces }));
        const result = await host.launch(request, config);
        assert.equal(result.effect, 'not_started');
        assert.deepEqual(result.reason, { container: 'Space', name, issue });
        assert.equal(existsSync('actions'), false);
    }
});
