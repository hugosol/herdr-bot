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
function messageText(content) {
  if (typeof content === 'string') return content;
  let text = '';
  for (const part of content ?? []) if (part.type === 'text') text += part.text;
  return text;
}

// Project only summary fields. The native argument objects and result/progress
// payloads belong to the model, not to the JSON-lines or page views.
function toolSummary(conversationId, entryId, call) {
  const { id: callId, name, arguments: args } = call;
  const identity = { conversationId, entryId, callId, name, status: 'pending' };
  const string = value => typeof value === 'string' ? value : undefined;
  const number = value => Number.isFinite(value) ? value : undefined;
  switch (name) {
    case 'read': return { ...identity, path: string(args.path), offset: number(args.offset), limit: number(args.limit) };
    case 'write':
    case 'edit': return { ...identity, path: string(args.path) };
    case 'bash': return { ...identity, command: string(args.command), timeout: number(args.timeout) };
  }
}

class MissingCredential extends Error {}

function requireUsableCredential(credential) {
  if (credential === undefined) throw new MissingCredential();
  const present = value => typeof value === 'string' && value.trim().length > 0;
  if (credential?.type === 'api_key' && present(credential.key)) return credential;
  if (credential?.type === 'oauth' && present(credential.access) && present(credential.refresh) && Number.isFinite(credential.expires)) {
    return credential;
  }
  throw new Error();
}

async function* suppressAuthDiagnostics(events) {
  for await (const event of events) {
    if (event.type === 'error' && event.error.stopReason === 'error') {
      // Pi 1.7 emits SDK error messages, not HTTP status fields. Only inspect
      // SDK prefixes, never free-form provider bodies or OAuth causes.
      const detail = event.error.errorMessage ?? '';
      let code;
      if (detail.startsWith('OAuth refresh failed for ') || detail.startsWith('Credential store modify failed for ')) {
        code = 'auth-refresh-failed';
      } else if (/^(?:40[13]\b|[^():\r\n]+ \(40[13]\):)/.test(detail) ||
          /^(?:API key auth failed for |Credential store read failed for |Provider is not configured: |OAuth auth derivation failed for )/.test(detail)) {
        code = 'auth-invalid';
      }
      if (code) {
        yield { ...event, error: { ...event.error, errorMessage: code } };
        continue;
      }
    }
    yield event;
  }
}

let failure = 'runtime-version';
try {
  if (process.versions.node !== packageManifest.engines.node) throw new Error();
  failure = 'runtime-dependency';
  const [
    { BACKGROUND_CONTEXT: context }, { ModelRuntime }, { lazyStream }, { createRegistry, Harness, LiveDoc },
    { NodeExecutionEnv }, { CodingTools }, { openNodeSqliteStorage }, { version },
  ] = await Promise.all([
    import('@earendil-works/chord/context'), import('@earendil-works/pi-coding-agent'), import('@earendil-works/pi-ai'),
    import('@earendil-works/pi-durable'), import('@earendil-works/pi-durable/env/node'),
    import('@earendil-works/pi-durable/tools'), import('@earendil-works/pi-durable/storage/sqlite/node'),
    import('@earendil-works/pi-durable/package.json', { with: { type: 'json' } }).then(module => module.default),
  ]);
  if (version !== packageManifest.dependencies['@earendil-works/pi-durable']) throw new Error();

  failure = 'auth-file';
  if (!(await stat(authFile)).isFile()) throw new Error();
  // Pi 1.7.0 exposes CredentialStore injection, but not its file adapter at
  // the package root. Use the exact pinned adapter, including its file lock.
  failure = 'runtime-dependency';
  const { AuthStorage } = await import(new URL('./core/auth-storage.js', import.meta.resolve('@earendil-works/pi-coding-agent')));
  const store = AuthStorage.create(authFile);
  const separator = model.indexOf('/');
  const provider = model.slice(0, separator);
  const modelId = model.slice(separator + 1);
  const credentials = {
    async read(id, options) {
      // ModelRuntime normally falls back to ambient credentials on undefined.
      return requireUsableCredential(await store.read(id, options));
    },
    list: store.list.bind(store),
    modify(id, update, options) {
      return store.modify(id, async current => {
        const next = await update(current);
        // Validate rotation output inside the SDK's locked transaction.
        return next === undefined ? undefined : requireUsableCredential(next);
      }, options);
    },
    delete: store.delete.bind(store),
  };
  failure = 'model-configuration';
  const models = await ModelRuntime.create({
    credentials,
    modelsPath: join(dirname(authFile), 'models.json'),
    refreshOnCreate: false,
  });
  if (models.getError() || !models.getPhysicalModel(provider, modelId)) throw new Error();
  for (const operation of ['streamSimple', 'streamDeferred']) {
    const stream = models[operation].bind(models);
    models[operation] = (selected, request, options) => lazyStream(
      selected, async () => suppressAuthDiagnostics(stream(selected, request, options)), undefined, options?.signal,
    );
  }
  failure = 'auth-invalid';
  try {
    await credentials.read(provider, { signal: AbortSignal.timeout(3000) });
  } catch (error) {
    if (error instanceof MissingCredential) failure = 'auth-missing';
    throw error;
  }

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
    let previousText = '';
    let wasWorking = false;
    // Native result entries carry the call ID, not the assistant entry ID.
    // Model tool rounds settle before the next assistant entry; LiveDoc.tools
    // is for that same round. The summary retains the originating entry ID.
    const round = new Map();
    await send({ type: 'ready', conversationId: root.id, pid: process.pid });
    watch.start(async call => {
      if (call.kind === 'failed') {
        await send({ type: 'error', code: 'observation-failed' });
        return;
      }
      const { entries, docs } = call.value;
      const messages = [];
      const changedTools = new Set();
      for (const entry of entries) {
        if (entry.id <= lastEntry) continue;
        lastEntry = entry.id;
        if (entry.kind === 'pi.assistant') round.clear();
        if (entry.kind === 'pi.tool-result') {
          for (const message of entry.model ?? []) {
            const tool = round.get(message.toolCallId);
            if (tool) {
              tool.status = 'done';
              tool.isError = message.isError;
              changedTools.add(tool);
            }
          }
          continue;
        }
        if (entry.kind !== 'pi.user' && entry.kind !== 'pi.assistant') continue;
        for (const message of entry.model ?? []) {
          if (message.role === 'assistant') {
            for (const part of message.content) {
              if (part.type !== 'toolCall') continue;
              const tool = toolSummary(root.id, entry.id, part);
              if (tool) {
                round.set(tool.callId, tool);
                changedTools.add(tool);
              }
            }
          }
          if (message.role !== 'user' && message.role !== 'assistant') continue;
          if (message.stopReason === 'error' || message.stopReason === 'aborted') continue;
          const text = messageText(message.content);
          if (text) messages.push({ entryId: entry.id, role: message.role, text });
        }
      }
      const live = docs[LiveDoc.definition.kind];
      for (const slot of live?.tools ?? []) {
        const tool = round.get(slot.callId);
        if (tool && tool.status !== slot.status) {
          tool.status = slot.status;
          changedTools.add(tool);
        }
      }
      const working = live?.run !== undefined;
      const streamingText = messageText(live?.generation?.message?.content);
      if (messages.length !== 0 || changedTools.size !== 0 || streamingText !== previousText || working !== wasWorking) {
        previousText = streamingText;
        wasWorking = working;
        // A final native commit replaces the partial and appends the committed
        // message in one snapshot, with no transient duplicate assistant row.
        await send({ type: 'conversation', messages, tools: [...changedTools], streamingText, working });
      }
    });
    failure = 'invalid-protocol';
    for (;;) {
      const line = await input.next();
      if (line.done) break;
      const { type, commandId, requestId, text } = JSON.parse(line.value);
      if (type === 'abort') {
        let aborted = false;
        try {
          await root.abort(context);
          aborted = true;
        } catch { /* Report native failure without exposing an exception. */ }
        await send({ type: 'abortFinished', commandId, aborted });
        continue;
      }
      if (type !== 'input') throw new Error();
      let submission;
      try {
        submission = await root.submit({ type: 'input', requestId, content: text, whenBusy: 'followUp' }, context);
      } catch {
        await send({ type: 'inputRejected', commandId });
        continue;
      }
      await send({ type: 'inputAccepted', commandId, submissionId: submission.id });
      void submission.wait(context).then(
        result => {
          if (result.status === 'done') return send({ type: 'inputCompleted', requestId });
          let code = result.reason === 'aborted' ? 'input-aborted' : 'input-unanswered';
          if (result.reason === 'model_error') {
            code = result.detail === 'auth-invalid' || result.detail === 'auth-refresh-failed'
              ? result.detail : 'model-failed';
          }
          return send({ type: 'inputFailed', requestId, code });
        },
        () => send({ type: 'inputFailed', requestId, code: 'input-unanswered' }),
      ).catch(() => {}); // Pipe failure is handled by the owning backend.
    }
  } finally {
    await harness.close(context);
    await models.settleCredentialWrites();
  }
} catch {
  await send({ type: 'error', code: failure });
  process.exit(1);
}
