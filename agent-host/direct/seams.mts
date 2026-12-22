import type { AgentHostSeams } from '../seams.mjs';

export const seams = {
    launch: {
        command: ({ harness }) => ({ argv: harness.executable, options: { terminal: true } }),
    },
} satisfies AgentHostSeams;
