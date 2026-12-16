import { defineHerdrApp } from './lib/herdr-app.mts';

export default defineHerdrApp({
    launch: {
        command: ({ space, title, cwd, agent }) => ['do', 'tab.new', JSON.stringify({
            space, name: title, folder: cwd, focus: false, argv: agent.command,
        })],
        map: ({ space, tab, terminal }) => ({ space, tab, terminal }),
    },
    focus: {
        command: ({ pane }) => ['do', 'pane.focus', JSON.stringify({ pane })],
        map: reply => reply.ok === true,
    },
    close: {
        command: ({ tab }) => ['do', 'tab.close', JSON.stringify({ id: tab })],
        map: reply => reply.ok === true,
    },
});
