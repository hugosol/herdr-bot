import { defineAgentHost } from '../sdk.mjs';
import { seams } from './seams.mts';

export default defineAgentHost({
    launch: seams.launch,
});
