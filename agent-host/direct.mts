import { defineAgentHost } from './sdk.mjs';

export default defineAgentHost({
    launch: {
        command: ({ agent }) => [agent.command],
    },
});
