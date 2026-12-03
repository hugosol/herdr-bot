import { stat } from 'node:fs/promises';
import { dirname, join } from 'node:path';
import { createInterface } from 'node:readline';
import packageManifest from './package.json' with { type: 'json' };
import { configureProxy } from './proxy.mjs';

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

// Live and historical reads use the same transcript projection. Only the
// active run contributes volatile working/streaming flags.
function transcript(conversationId) {
  let lastEntry = 0;
  const round = new Map();
  return (entries, live) => {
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
            const tool = toolSummary(conversationId, entry.id, part);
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
    for (const slot of live?.tools ?? []) {
      const tool = round.get(slot.callId);
      if (tool && tool.status !== 'done' && tool.status !== slot.status) {
        tool.status = slot.status;
        changedTools.add(tool);
      }
    }
    return { messages, tools: [...changedTools] };
  };
}

class StorageError extends Error {}

async function storedDocument(db, kind) {
  const { apply } = await import('@earendil-works/chord/delta');
  const base = db.prepare(`SELECT d.id, r.seq, r.version, r.content FROM documents d
    JOIN document_revisions r ON r.document_id = d.id
    WHERE d.kind = ? AND d.scope_kind = 'conversation' AND d.owner_id = ?
    AND d.retired_at IS NULL AND r.kind = 'base' ORDER BY r.seq DESC LIMIT 1`).get(JSON.stringify(kind), init.conversationId);
  if (!base) throw new StorageError('storage-incomplete');
  let value = JSON.parse(base.content);
  const revisions = db.prepare('SELECT kind, version, content FROM document_revisions WHERE document_id = ? AND seq > ? ORDER BY seq');
  for (const revision of revisions.iterate(base.id, base.seq)) {
    if (revision.kind !== 'delta' || revision.version !== base.version) throw new StorageError('storage-corrupt');
    value = apply(value, JSON.parse(revision.content));
  }
  return value;
}

// pi-durable 1.7's SQLite adapter always runs a write transaction for
// migrations, even over a read-only connection. Read history directly from
// the pinned storage format; never open a Harness or a provider to view it.
async function existingDatabase(expectedAgent) {
  const readOnly = expectedAgent === undefined;
  let db;
  try {
    const file = await stat(database);
    if (!file.isFile() || file.size === 0) throw new StorageError('storage-incomplete');
    const [{ DatabaseSync }, { CURRENT_SQLITE_SCHEMA_VERSION }] = await Promise.all([
      import('node:sqlite'), import('@earendil-works/pi-durable/storage/sqlite'),
    ]);
    const { pathToFileURL } = await import('node:url');
    const uri = pathToFileURL(database);
    // Suppress SQLite's implicit CREATE on Resume even if the file disappears
    // between the existence check and open.
    uri.searchParams.set('mode', readOnly ? 'ro' : 'rw');
    db = new DatabaseSync(uri.href, { readOnly, timeout: 3000 });
    db.exec('BEGIN');
    const tables = db.prepare("SELECT name FROM sqlite_schema WHERE type = 'table'");
    const present = new Set(tables.all().map(row => row.name));
    for (const table of ['durable_schema', 'durable_metadata', 'record_ids', 'conversations', 'entries',
      'tasks', 'submissions', 'documents', 'document_revisions']) {
      if (!present.has(table)) throw new StorageError('storage-incomplete');
    }
    const schema = db.prepare('SELECT version FROM durable_schema WHERE singleton = 1').get();
    const metadata = db.prepare('SELECT next_id, next_seq FROM durable_metadata WHERE singleton = 1').get();
    const row = db.prepare('SELECT record FROM conversations WHERE id = ?').get(init.conversationId);
    // This host creates one root per Chat, and doesn't support switching or forking it.
    const root = row && JSON.parse(row.record);
    const docs = db.prepare(`SELECT DISTINCT d.kind FROM documents d JOIN document_revisions r ON d.id = r.document_id
      WHERE d.scope_kind = 'conversation' AND d.owner_id = ? AND d.retired_at IS NULL AND r.kind = 'base'
      AND d.kind IN ('"pi.agent"', '"pi.live"', '"pi.inbox"', '"pi.usage"', '"pi.provider"')`).all(init.conversationId);
    if (schema?.version !== CURRENT_SQLITE_SCHEMA_VERSION || !metadata || !root || root.id !== init.conversationId || root.parent || docs.length !== 5) {
      throw new StorageError('storage-incomplete');
    }
    if (!readOnly) {
      const actual = await storedDocument(db, 'pi.agent');
      if (actual?.cwd !== cwd || actual.model?.provider !== expectedAgent.provider ||
          actual.model?.modelId !== expectedAgent.modelId || actual.thinkingLevel !== thinking) {
        throw new StorageError('storage-incomplete');
      }
      if (db.prepare('PRAGMA quick_check(1)').get().quick_check !== 'ok') throw new StorageError('storage-corrupt');
      db.exec('COMMIT');
    }
    return db;
  } catch (error) {
    db?.close();
    if (error instanceof StorageError) throw error;
    if (error.code === 'ENOENT' || ((error.errcode & 0xff) === 14 && !(await stat(database).catch(() => null)))) {
      throw new StorageError('storage-missing');
    }
    throw new StorageError('storage-corrupt');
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
  const { default: durablePackage } = await import('@earendil-works/pi-durable/package.json', { with: { type: 'json' } });
  if (durablePackage.version !== packageManifest.dependencies['@earendil-works/pi-durable']) throw new Error();
  if (process.argv[2] === '--history') {
    failure = 'storage-corrupt';
    const { conversationId } = init;
    const db = await existingDatabase();
    try {
      const rows = db.prepare('SELECT record FROM entries WHERE conversation_id = ? ORDER BY id').iterate(conversationId);
      const project = transcript(conversationId);
      for (const { record } of rows) {
        const projected = project([JSON.parse(record)]);
        if (projected.messages.length || projected.tools.length) {
          await send({ type: 'conversation', ...projected, streamingText: '', working: false });
        }
      }
      const final = project([], await storedDocument(db, 'pi.live'));
      if (final.tools.length) await send({ type: 'conversation', ...final, streamingText: '', working: false });
    } finally {
      db.close();
    }
    await send({ type: 'historyEnd', conversationId });
  } else {
    await run();
  }
} catch (error) {
  await send({ type: 'error', code: error instanceof StorageError ? error.message : failure });
  process.exit(1);
}

async function run() {
  failure = 'proxy-configuration';
  configureProxy(init.proxy);
  failure = 'runtime-dependency';
  const [
    { BACKGROUND_CONTEXT: context }, { createRegistry, Harness, LiveDoc }, { NodeSqliteDatabase, openNodeSqliteStorage },
    { ModelRuntime }, { lazyStream }, { NodeExecutionEnv }, { CodingTools },
  ] = await Promise.all([
    import('@earendil-works/chord/context'), import('@earendil-works/pi-durable'),
    import('@earendil-works/pi-durable/storage/sqlite/node'), import('@earendil-works/pi-coding-agent'),
    import('@earendil-works/pi-ai'), import('@earendil-works/pi-durable/env/node'), import('@earendil-works/pi-durable/tools'),
  ]);
  const registry = createRegistry();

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

  const { conversationId } = init;
  const resumed = conversationId !== undefined;
  failure = resumed ? 'storage-corrupt' : 'storage-initialization';
  registry.install(CodingTools);
  let storage;
  if (resumed) {
    const { SqliteStorage } = await import('@earendil-works/pi-durable/storage/sqlite');
    const db = await existingDatabase({ provider, modelId });
    try {
      db.exec('PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL');
    } catch (error) {
      db.close();
      throw error;
    }
    storage = await SqliteStorage.open(new NodeSqliteDatabase(db));
  } else {
    storage = await openNodeSqliteStorage(database);
  }
  const harness = await Harness.open(storage, {
    models, registry, env: target => new NodeExecutionEnv({ cwd: target.cwd ?? cwd }),
  }, context);
  try {
    const root = resumed ? await harness.conversation(conversationId, context)
      : await harness.root(context, { agent: { cwd, model: { provider, modelId }, thinkingLevel: thinking } });
    if (!root) throw new StorageError('storage-incomplete');
    const watch = await root.watch(context, { min: 100 });
    const project = transcript(root.id);
    let previousText = '';
    let previousWorking = false;
    let scheduled = !resumed;
    if (resumed) {
      // A normal long transcript need not fit in one JSON-lines frame.
      for (const entry of watch.value.entries) {
        const restored = project([entry]);
        if (restored.messages.length || restored.tools.length) {
          await send({ type: 'conversation', ...restored, streamingText: '', working: false });
        }
      }
    }
    await send({ type: 'ready', conversationId: root.id, pid: process.pid });
    watch.start(async call => {
      if (call.kind === 'failed') {
        await send({ type: 'error', code: 'observation-failed' });
        return;
      }
      const { entries, docs } = call.value;
      const live = scheduled ? docs[LiveDoc.definition.kind] : undefined;
      const projected = project(entries, live);
      const working = live?.run !== undefined;
      const streamingText = messageText(live?.generation?.message?.content);
      if (projected.messages.length || projected.tools.length || streamingText !== previousText || working !== previousWorking) {
        previousText = streamingText;
        previousWorking = working;
        // A final native commit replaces the partial and appends the committed
        // message in one snapshot, with no transient duplicate assistant row.
        await send({ type: 'conversation', ...projected, streamingText, working });
      }
    });
    failure = 'invalid-protocol';
    for (;;) {
      const line = await input.next();
      if (line.done) break;
      const { type, commandId, requestId, text } = JSON.parse(line.value);
      if (!scheduled) {
        if (type !== 'resume') throw new Error();
        scheduled = true;
        harness.resume();
        continue;
      }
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
}
