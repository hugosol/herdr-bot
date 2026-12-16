import type { AgentHostSeams } from '../seams.mjs';

export const seams = {
    launch: {
        command: ({ agent }) => ({ argv: agent.executable, options: { terminal: true } }),
    },
} satisfies AgentHostSeams;
