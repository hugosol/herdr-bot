import { execFile } from 'node:child_process';
import { promisify } from 'node:util';

const execute = promisify(execFile);

const fullCommand = Symbol('agent.command');
const executable = Symbol('agent.executable');

function operation(spec, name) {
    if (typeof spec?.command !== 'function' || (spec.map !== undefined && typeof spec.map !== 'function')) {
        throw new TypeError(`Invalid ${name} command or map`);
    }
    return spec;
}

async function invoke(argv, options) {
    const [file, ...args] = argv.flat();
    return execute(file, args, { timeout: 10_000, windowsHide: true, encoding: 'utf8', ...options });
}

async function launchCommand(spec, request, config) {
    const agent = { kind: request.agent, args: request.args, command: fullCommand, executable };
    const argv = spec.command({ cwd: request.cwd, title: request.title, config, agent });
    const { agentCommand, withLaunchPlan } = await import('./agent-command.mts');
    if (!argv.includes(fullCommand)) {
        let args = argv;
        if (argv.includes(executable)) {
            const program = agentCommand(request.agent);
            if (!program) return { effect: 'not_started' };
            args = argv.map(part => part === executable ? [program.executable, ...program.prefixArgs] : part);
        }
        const reply = await invoke(args, { cwd: request.cwd, env: { ...process.env, ...request.env } });
        const result = spec.map?.(reply);
        return { effect: result?.pid ? 'started' : 'unknown', ...result };
    }
    const program = agentCommand(request.agent);
    if (!program) return { effect: 'not_started' };
    if (argv.length === 1) {
        return launchInTerminal(request, program.executable, program.prefixArgs);
    }
    // A terminal CLI's own PID is not the agent PID. Run the same local
    // bootstrap as App even when the CLI has no stdout or loses its reply.
    return withLaunchPlan(request, program, 'terminal', async (command, binding) => {
        const args = argv.map(part => part === fullCommand ? command : part);
        const reply = await invoke(args, { cwd: request.cwd }).catch(() => undefined);
        const spawn = await binding();
        let target;
        if (reply && spec.map) {
            // A malformed terminal receipt cannot invalidate a witnessed spawn.
            try { target = spec.map(reply)?.target; } catch { target = undefined; }
        }
        if (!spawn) return { effect: 'unknown', target };
        return { effect: 'started', pid: spawn.pid, allowDescendants: request.agent === 'omp', target };
    });
}

export function defineAgentHost(host) {
    // Native clients can provide the Worker operations directly.
    if (typeof host.launch === 'function') return host;
    const launch = operation(host.launch, 'launch');
    const adapter = {
        validateConfig: host.validateConfig,
        launch: (request, config) => launchCommand(launch, request, config),
    };
    for (const name of ['focus', 'close']) {
        if (host[name] === undefined) continue;
        const spec = operation(host[name], name);
        adapter[name] = async (target, config) => {
            if (target == null) return false;
            const reply = await invoke(spec.command({ target, config }));
            return spec.map ? spec.map(reply) : true;
        };
    }
    return adapter;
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
