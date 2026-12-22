import { defineAgentHost } from '../sdk.mjs';
import { seams, row, text, address, type Config, type Target, type Prepared } from './seams.mts';

export default defineAgentHost<Config, Target, Prepared>({
    validateConfig: seams.validateConfig,

    launch: {
        captureEnv: seams.launch.captureEnv,
        prepare: seams.launch.prepare,
        command: ({ config, prepared, title, cwd, harness }) => ({
            argv: [config.app_executable ?? 'herdr-app', 'do', 'tab.new', JSON.stringify({
                space: prepared.space, name: title, folder: cwd, focus: false, argv: harness.command,
            })],
        }),
        observe: seams.launch.observe,
        map({ json }, { prepared: { space } }) {
            if (!row(json) || json.space !== space || !text(json.tab) || !address(json.terminal)) return {};
            return { target: { space, tab: json.tab, terminal: json.terminal } };
        },
    },

    focus: {
        verify: seams.focus.verify,
        command: ({ target, config }) => [
            config.app_executable ?? 'herdr-app', 'do', 'pane.focus', JSON.stringify({ pane: target.owner!.pane }),
        ],
        map: ({ json }) => row(json) && json.ok === true,
        confirm: seams.focus.confirm,
    },

    close: {
        verify: seams.close.verify,
        // Do not grant confirmation to close a Space if this is now its last Tab.
        command: ({ target, config }) => [
            config.app_executable ?? 'herdr-app', 'do', 'tab.close', JSON.stringify({ id: target.tab }),
        ],
        map: ({ json }) => row(json) && json.ok === true,
        confirm: seams.close.confirm,
    },
});
