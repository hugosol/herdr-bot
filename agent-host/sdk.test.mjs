import assert from 'node:assert/strict';
import test from 'node:test';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { delimiter, join } from 'node:path';
import { pathToFileURL } from 'node:url';
import buildAgentHost from './build.mjs';
import { defineAgentHost, runCommand, runJson } from './sdk.mjs';

const args = ['--extension', '目录 with "quotes" & %PATH%', '', 'a b\\'];

test('native templates preserve argument boundaries and map the private target to controls', async () => {
    const echo = 'console.log(JSON.stringify([process.env.TEST_OVERLAY,...process.argv.slice(1)]))';
    const host = defineAgentHost({
        launch: {
            command: ({ harness, title }) => [process.execPath, '-e', echo, '--', title, harness.kind, '--', harness.args],
            map: ({ stdout }) => ({ target: JSON.parse(stdout) }),
        },
        focus: {
            command: ({ target }) => [process.execPath, '-e', 'console.log(process.argv[1])', target[1]],
            map: ({ stdout }) => stdout.trim() === '选中',
        },
        close: { command: () => [process.execPath, '-e', 'process.exit(3)'] },
    });
    for (const harness of ['pi', 'omp']) {
        const launch = await host.launch({ harness, title: '选中', args, cwd: process.cwd(), env: { TEST_OVERLAY: 'value' } });
        assert.equal(launch.effect, 'unknown');
        assert.deepEqual(launch.target, ['value', '选中', harness, '--', ...args]);
        assert.equal(await host.focus(launch.target), true);
        assert.equal(await host.focus(['value', '其他']), false);
        await assert.rejects(host.close(launch.target), { code: 3 });
    }
});

test('Direct hands the original request and native runtime to the system terminal', async t => {
    const root = mkdtempSync(join(tmpdir(), 'direct host #'));
    t.after(() => rmSync(root, { recursive: true, force: true }));
    await buildAgentHost(root);
    const { default: direct } = await import(pathToFileURL(join(root, 'agent-host/direct/index.mts')));
    const path = process.env.PATH;
    process.env.PATH = root;
    t.after(() => { process.env.PATH = path; });
    const bun = join(root, process.platform === 'win32' ? 'bun.exe' : 'bun');
    const selected = join(root, 'custom installation');
    mkdirSync(selected);
    writeFileSync(bun, '');
    for (const [harness, scope, executable] of [['pi', '@earendil-works', process.execPath], ['omp', '@oh-my-pi', bun]]) {
        const pkg = join(root, 'node_modules', scope, 'pi-coding-agent');
        mkdirSync(pkg, { recursive: true });
        writeFileSync(join(pkg, 'package.json'), JSON.stringify({ bin: { [harness]: 'cli.js' } }));
        const entry = join(pkg, 'cli.js');
        writeFileSync(entry, '');
        const request = { harness, title: 'direct', cwd: root, args, env: { TEST_OVERLAY: 'value' } };
        const result = await direct.launch(request, {});
        assert.equal(result.request, request);
        assert.deepEqual(result.terminal, { executable, prefixArgs: [entry] });

        const harnessPath = join(selected, `${harness}.cmd`);
        const bunPath = join(selected, 'bun.exe');
        const custom = { ...request, harnessPath, ...(harness === 'omp' && { bunPath }) };
        writeFileSync(harnessPath, '');
        const unavailable = { effect: 'not_started', reason: 'unavailable' };
        assert.deepEqual(await direct.launch(custom, {}), unavailable);
        const customPackage = join(selected, 'node_modules', scope, 'pi-coding-agent');
        mkdirSync(customPackage, { recursive: true });
        writeFileSync(join(customPackage, 'package.json'), JSON.stringify({ bin: { [harness]: 'selected.js' } }));
        const cli = join(customPackage, 'selected.js');
        writeFileSync(cli, '');
        if (harness === 'omp') {
            assert.deepEqual(await direct.launch(custom, {}), unavailable);
            writeFileSync(bunPath, '');
        }
        assert.deepEqual((await direct.launch(custom, {})).terminal, {
            executable: harness === 'pi' ? process.execPath : bunPath, prefixArgs: [cli],
        });
        rmSync(harnessPath);
        assert.deepEqual(await direct.launch(custom, {}), unavailable);
        const native = join(selected, `${harness}.exe`);
        writeFileSync(native, '');
        assert.deepEqual((await direct.launch({ ...request, harnessPath: native }, {})).terminal, {
            executable: native, prefixArgs: [],
        });
    }
});

test('a single portable launch-only file gets the harness PID, argv and environment without CLI output', async t => {
    const root = mkdtempSync(join(tmpdir(), 'custom host #'));
    t.after(() => rmSync(root, { recursive: true, force: true }));
    await buildAgentHost(root);
    const path = process.env.PATH;
    process.env.PATH = root + delimiter + path;
    t.after(() => { process.env.PATH = path; });
    const pkg = join(root, 'node_modules/@earendil-works/pi-coding-agent');
    mkdirSync(pkg, { recursive: true });
    writeFileSync(join(pkg, 'package.json'), JSON.stringify({ bin: { pi: 'agent.mjs' } }));
    writeFileSync(join(pkg, 'agent.mjs'), `
        import { writeFileSync } from 'node:fs';
        writeFileSync('observed', JSON.stringify([process.pid, process.env.TEST_OVERLAY, ...process.argv.slice(2)]));
    `);
    const entry = join(root, 'agent-host', 'custom.mts');
    writeFileSync(entry, `
        import { defineAgentHost } from '../lib/agent-host-sdk.mjs';
        export default defineAgentHost({
            launch: { command: ({ harness }) => [process.execPath, 'terminal.cjs', harness.command] },
        });
    `);
    writeFileSync(join(root, 'terminal.cjs'), `
        const [exe, ...args] = process.argv.slice(2);
        require('node:child_process').execFileSync(exe, args);
    `);
    const { default: adapter } = await import(pathToFileURL(entry));
    const result = await adapter.launch({ harness: 'pi', title: 'test', cwd: root, args, env: { TEST_OVERLAY: 'value' } });
    const [pid, ...observed] = JSON.parse(readFileSync(join(root, 'observed'), 'utf8'));
    assert.equal(result.effect, 'started');
    assert.equal(result.pid, pid);
    assert.deepEqual(observed, ['value', ...args]);
    assert.equal(adapter.focus, undefined);
    assert.equal(adapter.close, undefined);
});

test('the same CLI runs locally or is handed off without consuming the harness arguments', async () => {
    const prefix = ['-e', 'console.log(JSON.stringify(process.argv.slice(1)))', '--', '目录 "quoted" & %PATH%'];
    const host = defineAgentHost({
        launch: {
            command: ({ config }) => ({ argv: [process.execPath, ...prefix], options: { terminal: config.terminal } }),
            map: ({ json }) => ({ target: json }),
        },
    });
    const request = { harness: 'pi', title: '新会话', args, cwd: process.cwd(), env: {} };
    const local = await host.launch(request, { terminal: false });
    assert.deepEqual(local.target, [prefix.at(-1)]);
    const separate = await host.launch(request, { terminal: true });
    assert.equal(separate.request, request);
    assert.deepEqual(separate.terminal, { executable: process.execPath, prefixArgs: prefix });
});

test('a failed CLI launch is not replayed or mapped as a successful receipt', async t => {
    const cwd = mkdtempSync(join(tmpdir(), 'launch failure '));
    t.after(() => rmSync(cwd, { recursive: true, force: true }));
    const host = defineAgentHost({
        launch: {
            command: () => [process.execPath, '-e', `require('node:fs').appendFileSync('attempts', 'x'); console.log('{}'); process.exitCode = 5`],
            map: () => assert.fail('failed CLI did not return a valid receipt'),
        },
    });
    await assert.rejects(host.launch({ harness: 'pi', title: '', args, cwd, env: {} }), { code: 5 });
    assert.equal(readFileSync(join(cwd, 'attempts'), 'utf8'), 'x');
});

test('overlapping launches keep their own prepared data and refuse an invalid target before dispatch', async () => {
    const gate = Promise.withResolvers();
    const host = defineAgentHost({
        launch: {
            prepare: ({ title }) => ({ prepared: { pane: title } }),
            async command({ prepared }) {
                if (prepared.pane === 'first') await gate.promise;
                return [process.execPath, '-e', 'console.log(JSON.stringify(process.argv[1]))', prepared.pane];
            },
            map: ({ json }, { prepared }) => ({ target: [json, prepared.pane] }),
        },
        close: {
            verify: () => false,
            command: () => assert.fail('refused control must not run'),
        },
    });
    const start = title => host.launch({ harness: 'pi', title, cwd: process.cwd(), args: [], env: {} });
    const first = start('first');
    const second = await start('second');
    gate.resolve();
    assert.deepEqual((await first).target, ['first', 'first']);
    assert.deepEqual(second.target, ['second', 'second']);
    assert.equal(await host.close(second.target), false);
});

// S5: a trusted adapter may use a CLI without interpreting shell quoting or
// mistaking parseable stdout on a failed command for a successful receipt.
test('an adapter can read verbatim command output and only successful JSON receipts', async () => {
    const value = '目录 with "quotes" & %PATH%';
    const print = ['-e', 'process.stdout.write(process.argv[1])'];
    assert.equal(await runCommand(process.execPath, [...print, value]), value);
    assert.deepEqual(await runJson(process.execPath, [...print, '{"pid":731}']), { pid: 731 });
    await assert.rejects(runJson(process.execPath, [...print, 'not json']), SyntaxError);
    await assert.rejects(runJson(process.execPath, ['-e', 'console.log("{}"); process.exitCode = 5']), { code: 5 });
});
