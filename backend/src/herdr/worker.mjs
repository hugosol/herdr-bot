import { createInterface } from 'node:readline';
import { pathToFileURL } from 'node:url';

// Keep ordinary host logs (including exceptions containing private settings)
// off the protocol stream. This is framing, not an isolation boundary.
const send = process.stdout.write.bind(process.stdout);
process.stdout.write = process.stderr.write.bind(process.stderr);
const lines = createInterface({ input: process.stdin, crlfDelay: Infinity });
const requests = lines[Symbol.asyncIterator]();
const { entry, config } = JSON.parse((await requests.next()).value);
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
            const result = await host.launch(request, config);
            if (result?.terminal !== undefined) {
                if (result.request !== request || result.effect !== undefined) throw new TypeError();
                send(`${JSON.stringify({ terminal: result.terminal })}\n`);
                continue;
            }
            const effect = result?.effect;
            if (result?.pid !== undefined) {
                if (effect !== 'started' || !Number.isInteger(result.pid) || result.pid <= 0 || result.pid > 0xffffffff) throw new TypeError();
                send(`${JSON.stringify({ pid: result.pid })}\n`);
            } else {
                send(effect === 'started' || effect === 'not_started' ? `${effect}\n` : 'unknown\n');
            }
        } catch {
            send('unknown\n');
        }
    }
} catch {
    send(`${phase}\n`);
    lines.close();
    process.exitCode = 1;
}
