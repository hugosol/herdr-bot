import { defineAgentHost, launchInTerminal, type LaunchRequest } from '../sdk.mjs';

// Use the installed Node distribution's global Pi package, not a shell shim.
import { dirname, join } from 'node:path';
const cli = join(dirname(process.execPath), 'node_modules/@earendil-works/pi-coding-agent/dist/bundle/cli.js');

export default defineAgentHost({
    launch(request: LaunchRequest) {
        if (request.harness !== 'pi') return { effect: 'not_started' };
        return launchInTerminal(request, process.execPath, [cli]);
    },
});
