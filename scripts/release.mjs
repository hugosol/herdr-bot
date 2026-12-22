import { execFileSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { basename, join, resolve } from 'node:path';
import './check-toolchain.mjs';
import buildAgentHost from '../agent-host/build.mjs';

if (process.platform !== 'win32' || process.arch !== 'x64') throw new Error('需要 Windows x64 构建环境');

const root = resolve(import.meta.dirname, '..');
const dist = join(root, 'dist');
const output = join(dist, 'herdr-bot');
if (['.data', 'config.toml', 'config.local.toml'].some(file => existsSync(join(output, file)))) {
    throw new Error('dist/herdr-bot 含本机配置或运行数据，请先将该目录移出 dist');
}

function run(command, args, cwd = root) {
    execFileSync(command, args, { cwd, stdio: 'inherit' });
}

function replace(text, pattern, value) {
    if (!text.match(pattern)) throw new Error(`发布配置缺少 ${pattern}`);
    return text.replace(pattern, () => value);
}

function configurePortable(dir) {
    const path = join(dir, 'herdr-bot.toml');
    let system = replace(readFileSync(path, 'utf8'), /^static_directory = .*$/m, 'static_directory = "${core.roots.project}/static"');
    system = replace(system, /^active = .*$/m, "active = 'direct' # direct、app 或 tui");
    writeFileSync(path, system);
}

const manifest = ['--locked', '--manifest-path', 'backend/Cargo.toml'];
const metadata = JSON.parse(execFileSync('cargo', ['metadata', '--format-version=1', '--no-deps', ...manifest], { cwd: root, encoding: 'utf8' }));
const { version } = metadata.packages.find(pkg => pkg.name === 'herdr-bot');
const stem = `herdr-bot-${version}-windows-x64`;
const binaries = ['herdr-bot', 'migrate-chat-names', 'migrate-config', 'migrate-orchestrate-history'];
const common = [
    ...binaries.map(name => name + '.exe'), 'herdr-bot.toml',
    'setup.toml', 'setup.md', 'GETTING-STARTED.md', 'static', 'lib', 'agent-host', 'scripts', 'backend',
];
const archives = new Map([
    [`${stem}.zip`, [...common, 'meta-data']],
    [`${stem}-update.zip`, common],
]);

const target = 'x86_64-pc-windows-msvc';
run('cargo', ['build', '--release', '--target', target, ...manifest, ...binaries.flatMap(name => ['--bin', name])]);
run(process.execPath, ['build.mjs'], join(root, 'pi-durable'));

mkdirSync(dist, { recursive: true });
const stage = mkdtempSync(join(dist, '.release-'));
try {
    const dir = join(stage, 'herdr-bot');
    mkdirSync(dir);
    await buildAgentHost(dir);
    for (const binary of binaries) {
        const name = binary + '.exe';
        copyFileSync(join(metadata.target_directory, target, 'release', name), join(dir, name));
    }
    copyFileSync(join(root, 'pi-durable/dist/cli.mjs'), join(dir, 'lib/pi-durable.mjs'));
    run('cmd.exe', ['/d', '/c', `npm --prefix frontend run build -- --outDir ../dist/${basename(stage)}/herdr-bot/static`]);

    // Use one committed snapshot for declarations, product defaults and mutable definitions.
    const defaults = join(stage, 'defaults.tar');
    run('git', ['archive', '--format=tar', '-o', defaults, 'HEAD', '--',
        'herdr-bot.toml', 'setup.toml', 'setup.md', 'docs/GETTING-STARTED.md',
        'scripts/migrate-agents.py', 'backend/database/002_to_003_agents.sql',
        'scripts/migrate-docks.py', 'backend/database/003_to_004_docks.sql',
        'meta-data/tasks.json', 'meta-data/task-options.toml', 'meta-data/triggers.json',
        'meta-data/bots', 'meta-data/workflow-maps', 'meta-data/suites', 'meta-data/scripts', 'meta-data/docs']);
    run(join(process.env.SystemRoot, 'System32', 'tar.exe'), ['-xf', defaults], dir);
    renameSync(join(dir, 'docs/GETTING-STARTED.md'), join(dir, 'GETTING-STARTED.md'));
    rmSync(join(dir, 'docs'), { recursive: true });
    configurePortable(dir);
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
