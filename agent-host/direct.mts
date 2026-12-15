import { agentCommand } from './agent-command.mts';
import { defineAgentHost, launchInTerminal } from './sdk.mjs';

export default defineAgentHost({
    launch(request) {
        const command = agentCommand(request.agent);
        if (!command) return { effect: 'not_started' };
        return launchInTerminal(request, command.executable, command.prefixArgs);
    },
});
