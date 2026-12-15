import { createInterface } from 'node:readline';
import { pathToFileURL } from 'node:url';

// Keep ordinary host logs (including exceptions containing private settings)
// off the protocol stream. This is framing, not an isolation boundary.
const send = process.stdout.write.bind(process.stdout);
process.stdout.write = process.stderr.write.bind(process.stderr);
const lines = createInterface({ input: process.stdin, crlfDelay: Infinity });
const requests = lines[Symbol.asyncIterator]();
const { entry, config } = JSON.parse((await requests.next()).value);
function targetJson(key, value) {
    if (typeof value === 'number' && !Number.isFinite(value) ||
        ['undefined', 'symbol', 'function'].includes(typeof value) ||
        value && typeof value === 'object' && !Array.isArray(value) &&
            ![Object.prototype, null].includes(Object.getPrototypeOf(value))) throw new TypeError();
    return value;
}

async function launch(host, request) {
    let open = true, boundPid, hasTarget = false;
    function bind({target, pid, allowDescendants}) {
        if (!open || (target === undefined && pid === undefined)) throw new TypeError();
        const proof = {};
        if (target !== undefined && !hasTarget) {
            if (boundPid !== undefined || target === null) throw new TypeError();
            proof.target = {data:target, focus:!!host.focus, close:!!host.close};
        }
        if (pid !== undefined) {
            if (!Number.isInteger(pid) || pid <= 0 || pid > 0xffffffff ||
                (boundPid !== undefined && boundPid !== pid)) throw new TypeError();
            if (boundPid === undefined) {
                proof.pid = pid;
                proof.allowDescendants = allowDescendants === true;
                // A lost final receipt can strand controls even though the
                // process was bound independently and is already admitted.
                if (!hasTarget && target === undefined) {
                    proof.focus = !!host.focus;
                    proof.close = !!host.close;
                }
            }
        }
        if (Object.keys(proof).length) send('bind:' + JSON.stringify(proof, targetJson) + '\n');
        hasTarget ||= target !== undefined;
        boundPid ??= pid;
    }
    try {
        const result = await host.launch(request, config, bind);
        if (result?.terminal !== undefined) {
            if (boundPid !== undefined || result.pid !== undefined || result.request !== request || result.effect !== undefined) throw new TypeError();
            if (result.target !== undefined) bind({target:result.target});
            send(JSON.stringify({terminal:result.terminal}) + '\n');
            return;
        }
        const effect = result?.effect;
        if (result?.pid !== undefined && effect !== 'started' && effect !== 'unknown') throw new TypeError();
        if (effect === 'not_started' && boundPid !== undefined) throw new TypeError();
        if (result?.target !== undefined || result?.pid !== undefined) bind(result);
        if (effect === 'not_started' && result.reason !== undefined) {
            send(['placement', 'ambiguous', 'unavailable'].includes(result.reason) ? result.reason + '\n' : 'unknown\n');
        } else {
            send(effect === 'started' || effect === 'not_started' ? effect + '\n' : 'unknown\n');
        }
    } finally {
        open = false;
    }
}

let phase = 'version';
try {
    if (process.argv[1] && process.versions.node !== process.argv[1]) throw new Error();
    phase = 'typescript';
    if (!process.features.typescript) throw new Error();
    phase = 'entry';
    const host = (await import(pathToFileURL(entry).href)).default;
    phase = 'default export';
    if (!host || typeof host !== 'object' || Array.isArray(host)) throw new TypeError();
    phase = 'launch';
    if (typeof host.launch !== 'function') throw new TypeError();
    for (phase of ['focus', 'close']) {
        if (host[phase] !== undefined && typeof host[phase] !== 'function') throw new TypeError();
    }
    phase = 'config';
    if (await host.validateConfig?.(config) === false) throw new TypeError();
    send('ready\n');
    for await (const line of requests) {
        try {
            const request = JSON.parse(line);
            if (request.operation === 'focus' || request.operation === 'close') {
                const operation = host[request.operation];
                if (!operation) send('unsupported\n');
                else {
                    const ok = await operation.call(host, request.target, config, {pid:request.pid});
                    send(ok === true ? 'ok\n' : ok === false ? 'refused\n' : 'unknown\n');
                }
                continue;
            }
            await launch(host, request);
        } catch {
            send('unknown\n');
        }
    }
} catch {
    send(`${phase}\n`);
    lines.close();
    process.exitCode = 1;
}
