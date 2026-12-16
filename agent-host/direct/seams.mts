import type { AgentHostSeams } from '../seams.mjs';

export const seams = {
    launch: {
        command: ({ agent }) => ({ terminal: agent.executable }),
    },
} satisfies AgentHostSeams;
