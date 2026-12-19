import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, relative, resolve, sep } from 'node:path';
import test from 'node:test';
import { pathToFileURL } from 'node:url';

const root = resolve(import.meta.dirname, '..');
const tar = join(process.env.SystemRoot, 'System32', 'tar.exe');
const metadata = execFileSync('cargo', ['metadata', '--locked', '--no-deps', '--format-version=1'], { cwd: join(root, 'backend') });
const { version } = JSON.parse(metadata).packages.find(pkg => pkg.name === 'herdr-bot');
const archive = suffix => join(root, `dist/herdr-bot-${version}-windows-x64${suffix}.zip`);

function entries(suffix) {
    return execFileSync(tar, ['-tf', archive(suffix)], { encoding: 'utf8' }).trim().split(/\r?\n/).sort();
}

function files(dir) {
    return readdirSync(dir, { recursive: true, withFileTypes: true }).filter(file => file.isFile())
        .map(file => relative(dir, join(file.parentPath, file.name))).sort();
}

// Extract outside the checkout so host imports cannot use the developer's node_modules.
test('standalone Windows install and in-place upgrade', async t => {
    const temp = mkdtempSync(join(tmpdir(), 'herdr release '));
    t.after(() => rmSync(temp, { recursive: true, force: true }));
    const dir = join(temp, 'install');
    const expected = join(temp, 'defaults');
    mkdirSync(dir);
    mkdirSync(expected);
    const read = name => readFileSync(join(dir, name), 'utf8');
    const installation = entries('');
    assert.deepEqual(entries('-update'), installation.filter(name => !name.startsWith('meta-data/')));
    execFileSync(tar, ['-xf', archive('')], { cwd: dir });
    assert.deepEqual(readdirSync(dir).sort(), [
        'GETTING-STARTED.md', 'agent-host', 'herdr-bot.exe', 'herdr-bot.toml', 'import-chat-history.exe', 'lib',
        'meta-data', 'migrate-distributed-configuration.exe', 'setup.md', 'setup.toml', 'static',
    ]);
    const system = read('herdr-bot.toml');
    assert.match(system, /^local_file = "config\.toml"$/m);
    assert.match(system, /^static_directory = "\$\{core\.roots\.project\}\/static"/m);
    assert.match(system, /^active = 'direct'/m);
    assert.match(system, /^listen_addr = '127\.0\.0\.1:18787'/m);
    assert.deepEqual(readdirSync(join(dir, 'lib')).sort(), ['agent-host-sdk.d.mts', 'agent-host-sdk.mjs', 'pi-durable.mjs']);

    const defaults = join(temp, 'defaults.tar');
    execFileSync('git', ['archive', '--format=tar', '-o', defaults, 'HEAD', '--', 'setup.toml', 'setup.md',
        'meta-data/tasks.json', 'meta-data/task-options.toml', 'meta-data/triggers.json', 'meta-data/bots',
        'meta-data/workflow-maps', 'meta-data/suites', 'meta-data/scripts', 'meta-data/docs'], { cwd: root });
    execFileSync(tar, ['-xf', defaults], { cwd: expected });
    assert.deepEqual(files(join(dir, 'meta-data')), files(join(expected, 'meta-data')));
    for (const file of files(expected)) {
        assert.ok(readFileSync(join(dir, file)).equals(readFileSync(join(expected, file))), file);
    }
    const hosts = { direct: 'direct', app: 'herdr-app', tui: 'herdr-tui' };
    for (const [name, folder] of Object.entries(hosts)) {
        const entry = 'agent-host/' + folder + '/index.mts';
        assert.ok(system.includes("implementations." + name + ".entry = '${core.roots.project}/" + entry + "'"));
        const host = await import(pathToFileURL(join(dir, entry)));
        assert.equal(typeof host.default.launch, 'function');
    }
    const durable = spawnSync(process.execPath, ['lib/pi-durable.mjs'], {
        cwd: dir, input: JSON.stringify({ model: 'local/test', authFile: join(dir, 'absent.json') }) + '\n',
        encoding: 'utf8', timeout: 10000,
    });
    assert.equal(durable.status, 1, durable.stderr);
    assert.equal(JSON.parse(durable.stdout).code, 'auth-file');

    const product = files(dir).filter(file => !file.startsWith('meta-data' + sep));
    const upgrade = join(temp, 'upgrade');
    for (const folder of ['.data', 'meta-data', 'agent-host']) mkdirSync(join(upgrade, folder), { recursive: true });
    const user = ['config.toml', 'meta-data/tasks.json', 'meta-data/task-options.toml', 'agent-host/custom.mts', '.data/zones.json'];
    for (const file of user) writeFileSync(join(upgrade, file), 'user edit');
    writeFileSync(join(upgrade, 'herdr-bot.toml'), 'old product');
    execFileSync(tar, ['-xf', archive('-update')], { cwd: upgrade });
    for (const file of user) assert.equal(readFileSync(join(upgrade, file), 'utf8'), 'user edit', file);
    for (const file of product) assert.ok(readFileSync(join(dir, file)).equals(readFileSync(join(upgrade, file))), file);

    writeFileSync(join(dir, 'config.toml'), "core.roots.myhub = 'owned'\n");
    const migrate = (...args) => execFileSync(join(dir, 'migrate-distributed-configuration.exe'), [
        '--root', dir, '--backup-directory', join(temp, 'originals'), ...args,
    ], { cwd: temp, encoding: 'utf8' });
    const revision = migrate().match(/revision: ([a-f0-9]{64})/)[1];
    migrate('--apply', revision, '--confirm-stopped');
    assert.match(read('config.toml'), /features\.roots\.myhub = 'owned'/);
    migrate('--restore', revision, '--confirm-stopped');
    assert.equal(read('config.toml'), "core.roots.myhub = 'owned'\n");
});
