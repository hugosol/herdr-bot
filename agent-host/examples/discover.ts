import { dirname, join } from 'node:path';
import { defineAgentHost, launchInTerminal, runCommand, runJson } from '../sdk.mjs';

// Discover the global Pi CLI from npm's install root and package metadata.
const node = process.execPath;
const npm = join(dirname(node), 'node_modules/npm/bin/npm-cli.js');

export default defineAgentHost({
    async launch(request) {
        if (request.harness !== 'pi') return { effect: 'not_started' };
        const root: string = (await runCommand(node, [npm, 'root', '--global'])).trim();
        const dir = join(root, '@earendil-works/pi-coding-agent');
        const cli = await runJson(node, ['-p', 'JSON.stringify(require(process.argv[1]).bin.pi)', join(dir, 'package.json')]);
        if (typeof cli !== 'string') throw new Error('Missing Pi CLI');
        return launchInTerminal(request, node, [join(dir, cli)]);
    },
});
