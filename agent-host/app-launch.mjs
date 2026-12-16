// Runs inside the App PTY, outside the Worker's Job. Keep argv and the
// environment overlay out of the shell command and the core's public argv.
import { spawn } from 'node:child_process';
import { readFileSync, renameSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const [dir, nonce] = process.argv.slice(2);
const { HC_TERMINAL_ID: terminal, HC_TERMINAL_SOCKET: socket } = process.env;
const plan = JSON.parse(readFileSync(join(dir, 'request'), 'utf8'));
if (plan.nonce !== nonce || (plan.host === 'app' && (!terminal || !socket))) throw new Error('Missing terminal origin');
const child = spawn(plan.executable, plan.args, { stdio: 'inherit', env: { ...process.env, ...plan.env } });
child.once('error', () => { process.exitCode = 1; });
child.once('exit', code => { process.exitCode = code ?? 1; });
child.once('spawn', () => {
    const proof = { nonce, terminal, socket, cwd: process.cwd(), bootstrap: process.pid, parent: process.ppid, pid: child.pid };
    // A late observation failure must never terminate an already running agent.
    try {
        writeFileSync(join(dir, 'binding.tmp'), JSON.stringify(proof), { flag: 'wx', mode: 0o600 });
        renameSync(join(dir, 'binding.tmp'), join(dir, 'binding'));
    } catch (error) {
        if (error.code !== 'ENOENT') console.error('Could not publish App process binding');
    }
});
