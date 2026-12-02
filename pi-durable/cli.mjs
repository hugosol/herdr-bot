import { stat } from 'node:fs/promises';
import { dirname, join } from 'node:path';
import { createInterface } from 'node:readline';
import packageManifest from './package.json' with { type: 'json' };

// Stdout is a UTF-8 JSON-lines protocol, not an agent terminal. Errors are
// deliberately categorized here; exceptions can contain provider credentials.
const input = createInterface({ input: process.stdin, crlfDelay: Infinity })[Symbol.asyncIterator]();
const command = await input.next();
if (command.done) process.exit(1);
const init = JSON.parse(command.value);
const { chatId, runId, cwd, authFile, database, model, thinking } = init;
const send = (frame) => new Promise((resolve, reject) => {
  process.stdout.write(`${JSON.stringify({ chatId, runId, ...frame })}\n`, error => error ? reject(error) : resolve());
});
let failure = 'runtime-version';
try {
  if (process.versions.node !== packageManifest.engines.node) throw new Error();
  failure = 'runtime-dependency';
  const [
    { BACKGROUND_CONTEXT: context }, { ModelRuntime }, { createRegistry, Harness },
    { NodeExecutionEnv }, { CodingTools }, { openNodeSqliteStorage }, { version },
  ] = await Promise.all([
    import('@earendil-works/chord/context'), import('@earendil-works/pi-coding-agent'),
    import('@earendil-works/pi-durable'), import('@earendil-works/pi-durable/env/node'),
    import('@earendil-works/pi-durable/tools'), import('@earendil-works/pi-durable/storage/sqlite/node'),
    import('@earendil-works/pi-durable/package.json', { with: { type: 'json' } }).then(module => module.default),
  ]);
  if (version !== packageManifest.dependencies['@earendil-works/pi-durable']) throw new Error();

  failure = 'auth-file';
  if (!(await stat(authFile)).isFile()) throw new Error();
  failure = 'model-configuration';
  const models = await ModelRuntime.create({
    authPath: authFile,
    modelsPath: join(dirname(authFile), 'models.json'),
    refreshOnCreate: false,
  });
  const separator = model.indexOf('/');
  const provider = model.slice(0, separator);
  const modelId = model.slice(separator + 1);
  if (models.getError() || !models.getModel(provider, modelId)) throw new Error();

  failure = 'storage-initialization';
  const registry = createRegistry();
  registry.install(CodingTools);
  const harness = await Harness.open(await openNodeSqliteStorage(database), {
    models, registry, env: target => new NodeExecutionEnv({ cwd: target.cwd ?? cwd }),
  }, context);
  try {
    const root = await harness.root(context, { agent: { cwd, model: { provider, modelId }, thinkingLevel: thinking } });
    const watch = await root.watch(context);
    let lastEntry = 0;
    watch.start(async call => {
      if (call.kind === 'failed') {
        await send({ type: 'error', code: 'observation-failed' });
        return;
      }
      for (const entry of call.value.entries) {
        if (entry.id <= lastEntry) continue;
        lastEntry = entry.id;
        if (entry.kind !== 'pi.user' && entry.kind !== 'pi.assistant') continue;
        for (const message of entry.model ?? []) {
          if (message.role !== 'user' && message.role !== 'assistant') continue;
          if (message.stopReason === 'error' || message.stopReason === 'aborted') continue;
          const text = typeof message.content === 'string' ? message.content :
            message.content.filter(part => part.type === 'text').map(part => part.text).join('');
          if (text) await send({ type: 'message', message: { entryId: entry.id, role: message.role, text } });
        }
      }
    });
    await send({ type: 'ready', conversationId: root.id, pid: process.pid });
    failure = 'invalid-protocol';
    for (;;) {
      const line = await input.next();
      if (line.done) break;
      const { commandId, requestId, text } = JSON.parse(line.value);
      let submission;
      try {
        submission = await root.submit({ type: 'input', requestId, content: text, whenBusy: 'followUp' }, context);
      } catch {
        await send({ type: 'inputRejected', commandId });
        continue;
      }
      await send({ type: 'inputAccepted', commandId, submissionId: submission.id });
      void submission.wait(context).then(
        result => result.status === 'unanswered' && send({ type: 'inputFailed', requestId }),
        () => send({ type: 'inputFailed', requestId }),
      ).catch(() => {}); // Pipe failure is handled by the owning backend.
    }
  } finally {
    await harness.close(context);
  }
} catch {
  await send({ type: 'error', code: failure });
  process.exit(1);
}
