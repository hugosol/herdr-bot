import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import test from 'node:test';
import { pathToFileURL } from 'node:url';

// Run after node scripts/release.mjs. Extract outside the checkout so imports cannot
// accidentally resolve packages from the developer's node_modules.
test('standalone Windows install and in-place upgrade', async t => {
    const root = resolve(import.meta.dirname, '..');
    const { packages } = JSON.parse(execFileSync('cargo', ['metadata', '--no-deps', '--format-version=1', '--manifest-path', 'backend/Cargo.toml'], { cwd: root }));
    const version = packages.find(pkg => pkg.name === 'herdr-bot').version;
    const dir = mkdtempSync(join(tmpdir(), 'herdr release '));
    t.after(() => rmSync(dir, { recursive: true, force: true }));
    const unpack = suffix => execFileSync(join(process.env.SystemRoot, 'System32', 'tar.exe'), ['-xf', join(root, `dist/herdr-bot-${version}-windows-x64${suffix}.zip`)], { cwd: dir });
    const read = name => readFileSync(join(dir, name), 'utf8');
    unpack('');
    assert.deepEqual(readdirSync(dir).sort(), ['GETTING-STARTED.md', 'agent-host', 'config.toml', 'herdr-bot.exe', 'herdr-bot.toml', 'import-chat-history.exe', 'lib', 'meta-data', 'static']);
    assert.match(read('herdr-bot.toml'), /^local_file = "config.toml"/m);
    assert.match(read('config.toml'), /^active = 'direct'/m);
    assert.match(read('config.toml'), /^listen_addr = '127\.0\.0\.1:18787'/m);
    assert.deepEqual(readdirSync(join(dir, 'lib')).sort(), ['agent-host-sdk.d.mts', 'agent-host-sdk.mjs', 'pi-durable.mjs']);
    const hosts = { direct: 'direct', app: 'herdr-app', tui: 'herdr-tui' };
    const files = ['agent-host/seams.d.mts'];
    for (const [name, folder] of Object.entries(hosts)) {
        const entry = 'agent-host/' + folder + '/index.mts';
        files.push(entry, 'agent-host/' + folder + '/seams.mts');
        assert.ok(read('config.toml').includes("implementations." + name + ".entry = '${core.roots.project}/" + entry + "'"));
        const host = await import(pathToFileURL(join(dir, entry)));
        assert.equal(typeof host.default.launch, 'function');
    }
    const durable = spawnSync(process.execPath, ['lib/pi-durable.mjs'], {
        cwd: dir, input: JSON.stringify({ model: 'local/test', authFile: join(dir, 'absent.json') }) + '\n',
        encoding: 'utf8', timeout: 10000,
    });
    assert.equal(durable.status, 1, durable.stderr);
    assert.equal(JSON.parse(durable.stdout).code, 'auth-file');

    mkdirSync(join(dir, '.data'));
    const user = ['config.toml', 'meta-data/tasks.json', 'meta-data/task-options.toml', 'agent-host/custom.mts', '.data/zones.json'];
    for (const file of user) writeFileSync(join(dir, file), 'user edit');
    writeFileSync(join(dir, 'static/index.html'), 'old page');
    const installed = files.map(read);
    for (const file of files) rmSync(join(dir, file));
    unpack('-update');
    assert.deepEqual(files.map(read), installed);
    for (const file of user) assert.equal(read(file), 'user edit', file);
    assert.match(read('static/index.html'), /<html/i);
});
