import { execFile } from 'node:child_process';
import { promisify } from 'node:util';

const execute = promisify(execFile);

// Runtime validation belongs to the loader, including for already-built JS.
export function defineAgentHost(host) {
    return host;
}

// Return the intent to Rust, which owns process creation and proof. Never
// spawn the interactive agent inside the Worker's kill-on-close Job.
export function launchInTerminal(request, executable, prefixArgs = []) {
    return { request, terminal: { executable, prefixArgs } };
}

// Use only the PID returned by a trusted, local launch operation, never an
// agent self-report. The backend pins its own handle before admission.
export function startedProcess(pid) {
    if (!Number.isInteger(pid) || pid <= 0 || pid > 0xffffffff) throw new TypeError('Invalid process ID');
    return { effect: 'started', pid };
}

export async function runCommand(executable, args, { cwd, env, timeout = 10_000 } = {}) {
    const { stdout } = await execute(executable, args, {
        cwd, env: env && { ...process.env, ...env }, timeout, windowsHide: true, encoding: 'utf8',
    });
    return stdout;
}

export async function runJson(...args) {
    return JSON.parse(await runCommand(...args));
}
