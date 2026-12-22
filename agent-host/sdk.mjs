import { execFile } from 'node:child_process';
import { promisify } from 'node:util';

const execute = promisify(execFile);

async function invoke(command, defaults) {
    const { argv, options } = Array.isArray(command) ? { argv: command, options: defaults } : command;
    const [executable, ...args] = argv.some(Array.isArray) ? argv.flat() : argv;
    const { stdout, stderr } = await exec(executable, args, options);
    return { stdout, stderr, get json() { return JSON.parse(stdout); } };
}

function exec(file, args, { cwd, env, timeout = 10_000 } = {}) {
    return execute(file, args, {
        cwd, env: env && { ...process.env, ...env }, timeout, windowsHide: true, encoding: 'utf8',
    });
}

async function dispatchLaunch(spec, input, command, binding) {
    const receipt = invoke(command, { cwd: input.cwd, env: binding ? undefined : input.env }).then(async reply => {
        const result = await spec.map?.(reply, input);
        return { effect: result?.pid ? 'started' : 'unknown', ...result };
    });
    if (spec.observe) {
        // Observe in parallel: some hosts wait for admission before their CLI returns.
        const settled = receipt.catch(() => undefined);
        try {
            return await spec.observe({ ...input, receipt, binding });
        } finally {
            await settled;
        }
    }
    if (!binding) return receipt;
    // A malformed or lost CLI receipt must not erase a witnessed spawn.
    const result = await receipt.catch(() => undefined);
    const spawn = await binding();
    if (!spawn) return { effect: 'unknown', target: result?.target };
    return { effect: 'started', pid: spawn.pid, allowDescendants: input.harness.kind === 'omp', target: result?.target };
}

async function launchCommand(spec, request, config, bind) {
    const { harnessCommand, terminalPlan } = await import('./harness-command.mts');
    let plan, program, executableRequested = false;
    const harness = {
        kind: request.harness,
        args: request.args,
        get command() { return (plan ??= terminalPlan()).command; },
        get executable() {
            executableRequested = true;
            program ??= harnessCommand(request.harness, request);
            return program ? [program.executable, ...program.prefixArgs] : [];
        },
    };
    const { cwd, title, env, harnessPath, bunPath, nodePath } = request;
    const input = { cwd, title, env, harnessPath, bunPath, nodePath, config, harness, bind };
    const preparation = await spec.prepare?.(input);
    if (preparation?.effect === 'not_started') return preparation;
    input.prepared = preparation?.prepared;
    const command = await spec.command(input);
    if (executableRequested && !program) return { effect: 'not_started', reason: 'unavailable' };
    if (command.options?.terminal === true) {
        const [executable, ...prefixArgs] = command.argv;
        return launchInTerminal(request, executable, prefixArgs);
    }
    if (!plan) return dispatchLaunch(spec, input, command);
    program ??= harnessCommand(request.harness, request);
    if (!program) return { effect: 'not_started', reason: 'unavailable' };
    return plan.run(request, program, spec.captureEnv ?? [], binding => dispatchLaunch(spec, input, command, binding));
}

async function control(spec, target, config, evidence) {
    if (target == null) return false;
    const input = { target, config, evidence };
    const checked = spec.verify ? await spec.verify(input) : true;
    if (!checked) return false;
    const reply = invoke(await spec.command(input));
    if (spec.map) {
        const accepted = await reply.then(value => spec.map(value, input)).catch(() => false);
        if (accepted !== true) return false;
    } else {
        await reply;
    }
    return spec.confirm ? await spec.confirm({ ...input, checked }) === true : true;
}

export function defineAgentHost(host) {
    // Native clients can provide the Worker operations directly.
    if (typeof host.launch === 'function') return host;
    const adapter = { validateConfig: host.validateConfig };
    for (const name of ['launch', 'focus', 'close']) {
        const spec = host[name];
        if (name !== 'launch' && spec === undefined) continue;
        const optional = name === 'launch' ? ['prepare', 'observe', 'map'] : ['verify', 'map', 'confirm'];
        if (typeof spec?.command !== 'function' || optional.some(key => spec[key] !== undefined && typeof spec[key] !== 'function')) {
            throw new TypeError('Invalid ' + name + ' operation');
        }
        adapter[name] = name === 'launch' ? launchCommand.bind(null, spec) : control.bind(null, spec);
    }
    return adapter;
}

// Return the intent to Rust, which owns process creation and proof. Never
// spawn the interactive harness inside the Worker's kill-on-close Job.
export function launchInTerminal(request, executable, prefixArgs = []) {
    return { request, terminal: { executable, prefixArgs } };
}

// Use only the PID returned by a trusted, local launch operation, never an
// harness self-report. The backend pins its own handle before admission.
export function startedProcess(pid) {
    if (!Number.isInteger(pid) || pid <= 0 || pid > 0xffffffff) throw new TypeError('Invalid process ID');
    return { effect: 'started', pid };
}

export async function runCommand(executable, args, { cwd, env, timeout = 10_000 } = {}) {
    const { stdout } = await exec(executable, args, { cwd, env, timeout });
    return stdout;
}

export async function runJson(...args) {
    return JSON.parse(await runCommand(...args));
}
