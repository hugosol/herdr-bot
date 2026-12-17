import { execFileSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { basename, join, resolve } from 'node:path';
import durable from '../pi-durable/package.json' with { type: 'json' };
import buildAgentHost from '../agent-host/build.mjs';

if (process.platform !== 'win32' || process.arch !== 'x64') throw new Error('需要 Windows x64 构建环境');
if (process.versions.node !== durable.engines.node) throw new Error(`构建需要 Node.js ${durable.engines.node}`);

const root = resolve(import.meta.dirname, '..');
const dist = join(root, 'dist');
const output = join(dist, 'herdr-bot');
if (existsSync(join(output, '.data'))) throw new Error('dist/herdr-bot 含运行数据，请先将部署目录移出 dist');

function run(command, args, cwd = root) {
    execFileSync(command, args, { cwd, stdio: 'inherit' });
}

function replace(text, pattern, value) {
    if (!text.match(pattern)) throw new Error(`发布配置缺少 ${pattern}`);
    return text.replace(pattern, () => value);
}

function writeConfigs(dir) {
    const read = name => readFileSync(join(root, name), 'utf8');
    let system = replace(read('herdr-bot.toml'), /^local_file = .*$/m, 'local_file = "config.toml"');
    system = replace(system, /^static_directory = .*$/m, 'static_directory = "${core.roots.project}/static"');
    writeFileSync(join(dir, 'herdr-bot.toml'), system);

    let user = replace(read('config.example.toml'), /^# .*config\.local\.toml.*$/m, '# 按本机安装位置修改此文件，详见 GETTING-STARTED.md。');
    user = replace(user, /^listen_addr = .*$/m, "listen_addr = '127.0.0.1:18787'");
    user = replace(user, /^active = .*$/m, "active = 'direct' # direct、app 或 tui");
    user = replace(user, /^# .*pi-durable\/dist\/cli\.mjs[^]*?(?=^# \[core\.chat\.pi-durable\])/m, '# 已附带 lib/pi-durable.mjs，无需另行安装。\n');
    writeFileSync(join(dir, 'config.toml'), user);
}

const manifest = ['--locked', '--manifest-path', 'backend/Cargo.toml'];
const metadata = JSON.parse(execFileSync('cargo', ['metadata', '--format-version=1', '--no-deps', ...manifest], { cwd: root, encoding: 'utf8' }));
const { version } = metadata.packages.find(pkg => pkg.name === 'herdr-bot');
const stem = `herdr-bot-${version}-windows-x64`;
const common = ['herdr-bot.exe', 'import-chat-history.exe', 'herdr-bot.toml', 'GETTING-STARTED.md', 'static', 'lib', 'agent-host'];
const archives = new Map([
    [`${stem}.zip`, [...common, 'config.toml', 'meta-data']],
    [`${stem}-update.zip`, common],
]);

const target = 'x86_64-pc-windows-msvc';
run('cargo', ['build', '--release', '--target', target, ...manifest, '--bin', 'herdr-bot', '--bin', 'import-chat-history']);
run(process.execPath, ['build.mjs'], join(root, 'pi-durable'));

mkdirSync(dist, { recursive: true });
const stage = mkdtempSync(join(dist, '.release-'));
try {
    const dir = join(stage, 'herdr-bot');
    mkdirSync(dir);
    await buildAgentHost(dir);
    for (const name of ['herdr-bot.exe', 'import-chat-history.exe']) {
        copyFileSync(join(metadata.target_directory, target, 'release', name), join(dir, name));
    }
    copyFileSync(join(root, 'pi-durable/dist/cli.mjs'), join(dir, 'lib/pi-durable.mjs'));
    copyFileSync(join(root, 'docs/GETTING-STARTED.md'), join(dir, 'GETTING-STARTED.md'));
    run('cmd.exe', ['/d', '/c', `npm --prefix frontend run build -- --outDir ../dist/${basename(stage)}/herdr-bot/static`]);
    writeConfigs(dir);

    // The running service edits these definitions in place. Ship only the committed defaults.
    const defaults = join(stage, 'defaults.tar');
    run('git', ['archive', '--format=tar', '-o', defaults, 'HEAD', '--',
        'meta-data/tasks.json', 'meta-data/task-options.toml', 'meta-data/triggers.json',
        'meta-data/bots', 'meta-data/workflow-maps', 'meta-data/suites', 'meta-data/scripts', 'meta-data/docs']);
    run(join(process.env.SystemRoot, 'System32', 'tar.exe'), ['-xf', defaults], dir);
    for (const file of ['static/index.html', 'lib/agent-host-sdk.mjs', 'lib/agent-host-sdk.d.mts',
        'agent-host/seams.d.mts', 'meta-data/docs/workflow-runtime.md']) {
        if (!existsSync(join(dir, file))) throw new Error(`发布包缺少 ${file}`);
    }
    for (const [name, files] of archives) run(join(process.env.SystemRoot, 'System32', 'tar.exe'), ['-acf', join(stage, name), ...files], dir);
    rmSync(output, { recursive: true, force: true });
    renameSync(dir, output);
    for (const name of archives.keys()) {
        renameSync(join(stage, name), join(dist, name));
        console.log(join(dist, name));
    }
} finally {
    rmSync(stage, { recursive: true, force: true });
}
