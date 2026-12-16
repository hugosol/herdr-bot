import { defineHerdrTui } from './lib/herdr-tui.mts';

export default defineHerdrTui({
    launch: {
        create: ({ workspace, cwd, title, env }) => [
            'tab', 'create', '--workspace', workspace, '--cwd', cwd, '--label', title, '--no-focus',
            ...Object.entries(env).flatMap(([key, value]) => ['--env', `${key}=${value}`]),
        ],
        map: ({ tab, root_pane }) => ({ tab, pane: root_pane }),
        command: ({ name, pane, agent }) => [
            'agent', 'start', name, '--kind', agent.kind, '--pane', pane, '--timeout', '30000',
            ...(agent.args.length ? ['--', ...agent.args] : []),
        ],
    },
    focus: {
        command: ({ tab_id }) => ['tab', 'focus', tab_id],
    },
    close: {
        command: ({ tab_id }) => ['tab', 'close', tab_id],
        map: reply => reply.type === 'ok',
    },
});
