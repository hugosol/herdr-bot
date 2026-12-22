import { defineAgentHost } from '../sdk.mjs';
import { seams, sessionArgs, result, owns, type Config, type Target, type Prepared, type Checked } from './seams.mts';

export default defineAgentHost<Config, Target, Prepared, Checked>({
    validateConfig: seams.validateConfig,

    launch: {
        prepare: seams.launch.prepare,
        command: ({ config, harness, prepared: { target, args } }) => ({
            argv: [
                config.executable, ...sessionArgs(config), 'agent', 'start', target.name, '--kind', harness.kind,
                '--pane', target.pane_id, '--timeout', '30000', ...(args.length ? ['--', ...args] : []),
            ],
            options: { timeout: 40_000 },
        }),
        observe: seams.launch.observe,
        map({ json }, { prepared: { target } }) {
            const reply = result(json);
            return { effect: reply.type === 'agent_started' && owns(target, reply.agent) && reply.agent.interactive_ready === true
                ? 'started' : 'unknown' };
        },
    },

    focus: {
        verify: seams.focus.verify,
        command: ({ config, target }) => [config.executable, ...sessionArgs(config), 'tab', 'focus', target.tab_id],
        map: ({ json }) => !!result(json),
        confirm: seams.focus.confirm,
    },

    close: {
        verify: seams.close.verify,
        command: ({ config, target }) => [config.executable, ...sessionArgs(config), 'tab', 'close', target.tab_id],
        map: ({ json }) => result(json).type === 'ok',
        confirm: seams.close.confirm,
    },
});
