import { defineAgentHost, startedProcess } from '../sdk.mjs';

// The local launcher owns the console and returns the newly created harness's
// PID. No redirects or automatic retries: a lost response is not a rejection.
export default defineAgentHost({
    validateConfig({ port }) {
        return typeof port === 'number' && Number.isInteger(port) && port > 0 && port <= 65535;
    },
    async launch(request, { port }) {
        const response = await fetch(`http://127.0.0.1:${port}/launch`, {
            method: 'POST', redirect: 'error', signal: AbortSignal.timeout(10_000),
            headers: { 'content-type': 'application/json' }, body: JSON.stringify(request),
        });
        if (!response.ok) return { effect: 'unknown' };
        return startedProcess((await response.json()).pid);
    },
});
