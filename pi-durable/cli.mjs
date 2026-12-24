import { readFile, stat } from 'node:fs/promises';
import { delegationPreview, nativeDelegationPlan, observeNativeWorkflow, reviewedDelegationPlan } from './native-projection.mjs';
import { dirname, join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { createHostChannel, receiveNativeChiefReport } from './host-channel.mjs';
import { createInterface } from 'node:readline';
import packageManifest from './package.json' with { type: 'json' };
import { configureProxy } from './proxy.mjs';
import { toolTranscript } from './tool-transcript.mjs';

// Stdout is a UTF-8 JSON-lines protocol, not an agent terminal. Errors are
// deliberately categorized here; exceptions can contain provider credentials.
const input = createInterface({ input: process.stdin, crlfDelay: Infinity })[Symbol.asyncIterator]();
const command = await input.next();
if (command.done) process.exit(1);
const init = JSON.parse(command.value);
const { agentId, runId, cwd, authFile, database, model, thinking, managerConversationId } = init;
const MAX_FRAME = 4 * 1024 * 1024;
const encode = frame => `${JSON.stringify({ agentId, runId, ...frame })}\n`;
const write = line => new Promise((resolve, reject) => {
  process.stdout.write(line, error => error ? reject(error) : resolve());
});
const send = frame => write(encode(frame));

function messageText(content) {
  if (typeof content === 'string') return content;
  let text = '';
  for (const part of content ?? []) if (part.type === 'text') text += part.text;
  return text;
}

async function sendConversation(conversationId, { messages, tools }, streamingText = '', working = false) {
  const flags = { type: 'conversation', conversationId, streamingText, working };
  const line = encode({ ...flags, messages, tools });
  if (Buffer.byteLength(line) < MAX_FRAME) return write(line);
  const interim = { ...flags, streamingText: '' };
  for (const message of messages) await send({ ...interim, messages: [message], tools: [] });
  for (const tool of tools) await send({ ...interim, messages: [], tools: [tool] });
  if (streamingText) await send({ ...flags, messages: [], tools: [] });
}

class StorageError extends Error {}

async function storedDocument(db, kind, ownerId, expectedVersion) {
  const base = db.prepare(`SELECT d.id, r.seq, r.version, r.content FROM documents d
    JOIN document_revisions r ON r.document_id = d.id
    WHERE d.kind = ? AND d.scope_kind = ? AND d.owner_id = ? AND d.family = 0
    AND d.retired_at IS NULL AND r.kind = 'base' ORDER BY r.seq DESC LIMIT 1`).get(
      kind, ownerId === undefined ? 'session' : 'conversation', ownerId ?? 0,
    );
  if (!base) return undefined;
  if (expectedVersion !== undefined && base.version !== expectedVersion) throw new StorageError('workflow-incompatible');
  let value = JSON.parse(base.content);
  const revisions = db.prepare('SELECT kind, version, content FROM document_revisions WHERE document_id = ? AND seq > ? ORDER BY seq');
  const { apply } = await import('@earendil-works/chord/delta');
  for (const revision of revisions.iterate(base.id, base.seq)) {
    if (revision.kind !== 'delta' || revision.version !== base.version) throw new StorageError('storage-corrupt');
    value = apply(value, JSON.parse(revision.content));
  }
  return value;
}

function delegationReply(commandId, approved) {
  const reply = { type: 'approvalAnswered', commandId, accepted: typeof approved === 'boolean' };
  if (reply.accepted) reply.approved = approved;
  else reply.error = { code: 'launch-pending', message: '尚未查到本次委派决定，请稍后核实。' };
  return reply;
}

function mapLaunchReceipt(state, launchId) {
  return state?.launches && Object.hasOwn(state.launches, launchId) ? state.launches[launchId] : null;
}

// The SQLite adapter runs a write transaction for
// migrations, even over a read-only connection. Use read-only SQLite directly
// for history and launch receipts without opening a Harness or provider.
async function existingDatabase({ expectedAgent, receiptOnly = false } = {}) {
  const readOnly = expectedAgent === undefined;
  let db;
  try {
    const file = await stat(database);
    if (!file.isFile() || file.size === 0) throw new StorageError('storage-incomplete');
    const [{ DatabaseSync }, { CURRENT_SQLITE_SCHEMA_VERSION }] = await Promise.all([
      import('node:sqlite'), import('@earendil-works/pi-durable/storage/sqlite'),
    ]);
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
    if (schema?.version !== CURRENT_SQLITE_SCHEMA_VERSION || !metadata) throw new StorageError('storage-incomplete');
    const native = init.nativeWorkflow || init.runtimeKind === 'native';
    const state = native ? await storedDocument(db, 'durable-workflow.state', undefined, 1) : undefined;
    if (native && state && state.deployment?.version !== 5 && !(readOnly && state.deployment?.version === 4)) {
      throw new StorageError('workflow-incompatible');
    }
    if (receiptOnly) return { db, state };

    const { conversationId: anchorId } = init;
    const getConversation = db.prepare('SELECT record FROM conversations WHERE id = ?');
    const rootRow = getConversation.get(anchorId);
    const root = rootRow && JSON.parse(rootRow.record);
    if (!root || root.id !== anchorId || root.parent || root.owner) throw new StorageError('storage-incomplete');
    const visibleId = managerConversationId ?? anchorId;
    if (native && managerConversationId !== undefined) {
      const receipt = mapLaunchReceipt(state, agentId);
      const row = getConversation.get(visibleId);
      const manager = row && JSON.parse(row.record);
      if (receipt?.anchorConversationId !== anchorId || managerConversationId !== receipt.conversationId || manager?.owner?.conversationId !== anchorId) {
        throw new StorageError('storage-incomplete');
      }
      const call = state.calls[receipt.callId];
      if (receipt.launchId !== agentId || call?.conversationId !== managerConversationId ||
          call.origin?.kind !== 'scheduler' || call.origin.launchId !== agentId) throw new StorageError('storage-incomplete');
    } else if (managerConversationId !== undefined || (native && state?.roles?.[anchorId]?.origin !== 'root')) {
      throw new StorageError('storage-incomplete');
    }

    const docs = db.prepare(`SELECT DISTINCT d.kind FROM documents d JOIN document_revisions r ON r.document_id = d.id
      WHERE d.scope_kind = 'conversation' AND d.owner_id = ? AND d.retired_at IS NULL AND r.kind = 'base'
      AND d.kind IN ('pi.agent', 'pi.live', 'pi.inbox', 'pi.usage', 'pi.provider')`).all(visibleId);
    if (docs.length !== 5) throw new StorageError('storage-incomplete');
    let historyId = visibleId;
    if (init.historyConversationId !== undefined) {
      if (!getConversation.get(init.historyConversationId)) throw new StorageError('storage-incomplete');
      historyId = init.historyConversationId;
    }
    if (!readOnly) {
      const actual = await storedDocument(db, 'pi.agent', visibleId);
      if (actual?.model?.provider !== expectedAgent.provider || actual?.model?.modelId !== expectedAgent.modelId ||
          (!native && (actual.cwd !== cwd || actual.thinkingLevel !== thinking))) {
        throw new StorageError('storage-incomplete');
      }
      if (db.prepare('PRAGMA quick_check(1)').get().quick_check !== 'ok') throw new StorageError('storage-corrupt');
      db.exec('COMMIT');
    }
    return { db, visibleId, historyId };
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

async function credentialStore(native) {
  if (native) {
    const read = async signal => JSON.parse(await readFile(authFile, { encoding: 'utf8', signal }));
    const denied = () => { throw new Error('Native workflow credentials are read-only'); };
    return {
      async read(id, options) {
        const entries = await read(options?.signal);
        return requireUsableCredential(Object.hasOwn(entries, id) ? entries[id] : undefined);
      },
      async list(options) {
        const result = [];
        for (const [providerId, credential] of Object.entries(await read(options?.signal))) {
          const type = credential?.type;
          if (type === 'api_key' || type === 'oauth') result.push({ providerId, type });
        }
        return result;
      },
      // Do not invoke a refresh callback: the provider could rotate the token
      // even if the driver then declined to write it.
      modify: denied,
      delete: denied,
    };
  }
  const { AuthStorage } = await import('#pi-core/auth-storage.js');
  const store = AuthStorage.create(authFile);
  return {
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

let failure = 'runtime-dependency';
try {
  const { default: durablePackage } = await import('@earendil-works/pi-durable/package.json', { with: { type: 'json' } });
  if (durablePackage.version !== packageManifest.dependencies['@earendil-works/pi-durable']) throw new Error();
  if (process.argv[2] === '--history') {
    failure = 'storage-corrupt';
    const { db, historyId } = await existingDatabase();
    try {
      const rows = db.prepare('SELECT record FROM entries WHERE conversation_id = ? ORDER BY id').iterate(historyId);
      const native = init.runtimeKind === 'native';
      let taskIds;
      if (native) {
        // The native workflow keys an attempt by its dispatch tool task. This
        // retained SDK record still links the row if the tool never returned a PID.
        const tasks = db.prepare(`SELECT id, json_extract(record, '$.input.assistant') AS assistant,
          json_extract(record, '$.input.callId') AS callId FROM tasks
          WHERE conversation_id = ? AND kind = 'pi.tool' AND json_extract(record, '$.input.kind') = 'model'`);
        taskIds = new Map();
        for (const { id, assistant, callId } of tasks.iterate(historyId)) taskIds.set(`${assistant}:${callId}`, id);
      }
      const project = toolTranscript(historyId, { native, taskIds });
      for (const { record } of rows) {
        const projected = project([JSON.parse(record)]);
        if (projected.messages.length || projected.tools.length) await sendConversation(historyId, projected);
      }
      const final = project([], await storedDocument(db, 'pi.live', historyId));
      if (final.tools.length) await sendConversation(historyId, final);
    } finally {
      db.close();
    }
    await send({ type: 'historyEnd', conversationId: historyId });
  } else if (process.argv[2] === '--map-launch' || process.argv[2] === '--delegation-receipt') {
    failure = 'storage-corrupt';
    const { launchId, commandId, confirmationId, requestId } = init;
    const { db, state } = await existingDatabase({ receiptOnly: true });
    try {
      if (process.argv[2] === '--delegation-receipt') {
        const approval = state?.approvals && Object.hasOwn(state.approvals, confirmationId) ? state.approvals[confirmationId] : undefined;
        const decision = approval?.tool === 'chief_delegate' ? approval.decision : undefined;
        await send(delegationReply(commandId, decision?.requestId === requestId ? decision?.approved : null));
      } else {
        const receipt = mapLaunchReceipt(state, launchId);
        await send({ type: 'mapLaunchResult', commandId, launchId, receipt });
      }
    } finally {
      db.close();
    }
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
  // The default loaders look up provider files relative to the installed pi-ai package.
  (await import('@earendil-works/pi-ai/lazy-oauth')).registerLazyOAuthFlows();
  (await import('@earendil-works/pi-ai/lazy-bedrock-provider')).registerLazyBedrockProvider();
  const [
    { BACKGROUND_CONTEXT: context }, sdk, { NodeSqliteDatabase, openNodeSqliteStorage },
    { ModelRuntime }, { lazyStream }, { NodeExecutionEnv }, { CodingTools },
  ] = await Promise.all([
    import('@earendil-works/chord/context'), import('@earendil-works/pi-durable'),
    import('@earendil-works/pi-durable/storage/sqlite/node'), import('#pi-core/model-runtime.js'),
    import('@earendil-works/pi-ai'), import('@earendil-works/pi-durable/env/node'), import('@earendil-works/pi-durable/tools'),
  ]);
  const { createRegistry, Harness, LiveDoc } = sdk;
  const { nativeWorkflow: nativeConfig, nativeMap, conversationId } = init;
  const resumed = conversationId !== undefined;
  if (nativeMap && (!nativeConfig || nativeMap.launchId !== agentId || (!resumed && managerConversationId !== undefined))) {
    failure = 'invalid-protocol';
    throw new Error();
  }
  const separator = model.indexOf('/');
  const provider = model.slice(0, separator);
  const modelId = model.slice(separator + 1);
  const selectedModel = { provider, modelId };

  failure = 'auth-file';
  if (!(await stat(authFile)).isFile()) throw new Error();
  failure = 'runtime-dependency';
  const credentials = await credentialStore(nativeConfig);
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

  let registry;
  const channel = createHostChannel(input, send);
  let native;
  if (nativeConfig) {
    failure = 'workflow-incompatible';
    const { createNativeWorkflow } = await import(pathToFileURL(nativeConfig.module).href);
    const operation = value => channel.operation(sdk.ROOT_CONVERSATION_ID, value);
    native = createNativeWorkflow(sdk, context, {
      loadMap: map => operation({ type: 'nativeLoadMap', map }),
      prepareFiles: input => operation({ type: 'nativePrepareFiles', ...input }),
      checkFiles: input => operation({ type: 'nativeCheckFiles', ...input }),
      resolveNode: input => operation({ type: 'nativeResolveNode', ...input }),
      startNode: input => operation({ type: 'nativeStartNode', ...input }),
      submitNode: input => operation({ type: 'nativeSubmitNode', ...input }),
      closeNode: input => operation({ type: 'nativeCloseNode', ...input }),
      launchScript: input => operation({ type: 'nativeLaunchScript', ...input }),
      awaitScript: input => operation({ type: 'nativeAwaitScript', ...input }),
      chiefDefinitions: args => operation({ type: 'nativeChiefDefinitions', args }),
      prepareDelegation: args => operation({ type: 'nativePrepareDelegation', args }).then(nativeDelegationPlan),
      authorizeChief: () => operation({ type: 'nativeAuthorizeChief' }),
      operator: {
        proposal: message => delegationPreview(message).delegation,
        review: input => operation({ type: 'nativeReviewDelegation', ...input }).then(reviewedDelegationPlan),
      },
      launchTask: input => operation({ type: 'nativeLaunchTask', ...input }),
      readChiefReport: input => operation({ type: 'nativeReadChiefReport', ...input }),
      model: selectedModel, baseExtensions: [CodingTools],
    });
    if (typeof native.decideDelegation !== 'function' || typeof native.delegationReceipt !== 'function') {
      throw new StorageError('workflow-incompatible');
    }
    if (resumed && conversationId !== sdk.ROOT_CONVERSATION_ID) throw new StorageError('storage-incomplete');
  } else {
    registry = createRegistry();
    registry.install(CodingTools);
  }
  failure = resumed ? 'storage-corrupt' : 'storage-initialization';
  let storage;
  if (resumed) {
    const { SqliteStorage } = await import('@earendil-works/pi-durable/storage/sqlite');
    const { db } = await existingDatabase({ expectedAgent: selectedModel });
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
  const env = target => new NodeExecutionEnv({ cwd: target.cwd ?? cwd });
  if (native && resumed) failure = 'workflow-incompatible';
  const harness = native ? await native.open(storage, { models, env })
    : await Harness.open(storage, { models, registry, env }, context);
  let stopWorkflow;
  let stopFocusedRuntime;
  try {
    let root;
    let visible;
    if (nativeMap) {
      const receipt = resumed ? await native.mapLaunch(nativeMap.launchId) : await native.openMap(nativeMap);
      if (!receipt || (resumed && (receipt.anchorConversationId !== conversationId || receipt.conversationId !== managerConversationId))) {
        throw new StorageError('storage-incomplete');
      }
      root = await harness.conversation(receipt.anchorConversationId, context);
      visible = await harness.conversation(receipt.conversationId, context);
    } else {
      root = native ? await native.openChief() : resumed ? await harness.conversation(conversationId, context)
        : await harness.root(context, { agent: { cwd, model: selectedModel, thinkingLevel: thinking } });
      visible = root;
    }
    if (!root || !visible) throw new StorageError('storage-incomplete');
    const watch = await visible.watch(context, { min: 100 });
    const project = toolTranscript(visible.id, { native: Boolean(native) });
    let previousText = '';
    let previousWorking = false;
    let scheduled = !resumed;
    let focused;
    let focusEpoch = 0;
    let focusedSend = Promise.resolve();
    const liveOf = value => value.docs?.[LiveDoc.definition.kind];
    function queueFocusedSend(epoch, task) {
      focusedSend = focusedSend.then(async () => {
        if (focused?.epoch !== epoch) return;
        await task();
      }).catch(() => {});
    }
    async function stopFocused() {
      const current = focused;
      focused = undefined;
      focusEpoch++;
      if (!current) return;
      await current.watch.stop().catch(() => {});
      await focusedSend;
    }
    stopFocusedRuntime = stopFocused;
    async function prepareFocus(target) {
      if (target === visible.id) {
        const live = liveOf(watch.value);
        const projected = toolTranscript(visible.id, { native: Boolean(native) })(watch.value.entries, live);
        const streamingText = messageText(live?.generation?.message?.content);
        const working = live?.run !== undefined;
        await stopFocused();
        return () => sendConversation(visible.id, projected, streamingText, working);
      }
      if (!native) return undefined;
      let conversation;
      let focusedWatch;
      try {
        const snapshot = await native.snapshot();
        if (!Object.values(snapshot?.calls ?? {}).some(call => call.conversationId === target)) return undefined;
        conversation = await harness.conversation(target, context);
        if (!conversation) return undefined;
        focusedWatch = await conversation.watch(context, { min: 100 });
      } catch {
        return undefined;
      }
      const projectFocused = toolTranscript(conversation.id, { native: true });
      const live = liveOf(focusedWatch.value);
      const projected = projectFocused(focusedWatch.value.entries, live);
      let focusedText = messageText(live?.generation?.message?.content);
      let focusedWorking = live?.run !== undefined;
      await stopFocused();
      const epoch = ++focusEpoch;
      focused = { watch: focusedWatch, epoch, conversationId: conversation.id };
      return async () => {
        await sendConversation(conversation.id, projected, focusedText, focusedWorking);
        focusedWatch.start(async call => {
          if (focused?.epoch !== epoch) return;
          if (call.kind === 'failed') {
            await send({ type: 'error', code: 'observation-failed' });
            return;
          }
          const { entries, docs } = call.value;
          const live = docs[LiveDoc.definition.kind];
          const projected = projectFocused(entries, live);
          const working = live?.run !== undefined;
          const streamingText = messageText(live?.generation?.message?.content);
          if (projected.messages.length || projected.tools.length || streamingText !== focusedText || working !== focusedWorking) {
            focusedText = streamingText;
            focusedWorking = working;
            queueFocusedSend(epoch, () => sendConversation(conversation.id, projected, streamingText, working));
          }
        });
      };
    }
    if (resumed) {
      for (const entry of watch.value.entries) {
        const restored = project([entry]);
        if (restored.messages.length || restored.tools.length) await sendConversation(visible.id, restored);
      }
    }
    await send({ type: 'ready', conversationId: root.id, ...(visible.id !== root.id && { managerConversationId: visible.id }), pid: process.pid });
    if (native) stopWorkflow = observeNativeWorkflow(harness, native, encode, write,
      { liveDoc: LiveDoc, context, rootConversationId: root.id });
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
        await sendConversation(visible.id, projected, streamingText, working);
      }
    });
    if (!resumed && native) harness.resume();
    failure = 'invalid-protocol';
    for await (const command of channel.commands()) {
      const { type, commandId, requestId, text, launchId, conversationId } = command;
      if (type === 'mapLaunch' && native) {
        const receipt = await native.mapLaunch(launchId);
        await send({ type: 'mapLaunchResult', commandId, launchId, receipt });
        continue;
      }
      if ((type === 'delegationDecision' || type === 'delegationReceipt') && native) {
        const { confirmationId, approved, selection, feedback } = command;
        if (!Number.isSafeInteger(commandId) || commandId < 1 || typeof confirmationId !== 'string' || !confirmationId.trim()
            || typeof requestId !== 'string' || !/^[a-f0-9]{32}$/.test(requestId)) throw new Error();
        let reply;
        try {
          const recorded = type === 'delegationReceipt' ? await native.delegationReceipt(confirmationId, requestId)
            : await native.decideDelegation(confirmationId, { requestId, approved,
              ...(selection !== undefined && { selection }), ...(feedback !== undefined && { feedback }) });
          reply = delegationReply(commandId, recorded);
        } catch (error) {
          reply = delegationReply(commandId, null);
          if (typeof error?.code === 'string' && error instanceof Error) reply.error = { code: error.code, message: error.message };
        }
        await send(reply);
        continue;
      }
      if (!scheduled) {
        if (type !== 'resume') throw new Error();
        scheduled = true;
        harness.resume();
        continue;
      }
      if (type === 'focus') {
        const target = command.conversationId;
        if (!Number.isSafeInteger(commandId) || commandId < 1 || !Number.isSafeInteger(target) || target < 1) throw new Error();
        let prepared;
        try { prepared = await prepareFocus(target); } catch { prepared = undefined; }
        if (!prepared) {
          await send({ type: 'focusApplied', commandId, applied: false });
          continue;
        }
        await send({ type: 'focusApplied', commandId, applied: true, conversationId: target });
        await prepared();
        continue;
      }
      if (type === 'nativeChiefReport' && native) {
        await receiveNativeChiefReport(native, command, send);
        continue;
      }
      if (type === 'nativeNode' && native) {
        const { action, agentId: nodeAgentId, executionId, source, report } = command;
        if (!Number.isSafeInteger(commandId) || commandId < 1 || typeof nodeAgentId !== 'string' || !nodeAgentId.trim()
            || !['context', 'approve', 'report'].includes(action)) throw new Error();
        try {
          const value = action === 'context' ? await native.nodeContext(nodeAgentId)
            : action === 'approve' ? await native.approveNode(nodeAgentId, executionId, source)
            : await native.reportNode(nodeAgentId, report);
          await send({ type: 'nativeNodeResult', commandId, ok: true, value });
        } catch (cause) {
          const message = cause instanceof Error ? cause.message : '';
          const rejection = /^(report-output-(?:unknown|duplicate)|file-unreadable):/.exec(message);
          const error = rejection ? { code: rejection[1], message }
            : { code: 'native-node-refused', message: 'Native workflow refused this node operation' };
          await send({ type: 'nativeNodeResult', commandId, ok: false, error });
        }
        continue;
      }
      if (type === 'approval' && native) {
        const { confirmationId, approved, parameters } = command;
        if (!Number.isSafeInteger(commandId) || commandId < 1 || typeof confirmationId !== 'string' || !confirmationId.trim()
            || typeof approved !== 'boolean'
            || (parameters !== undefined && (parameters === null || typeof parameters !== 'object' || Array.isArray(parameters)))) throw new Error();
        try {
          const accepted = await native.answerApproval(confirmationId, approved, parameters);
          await send({ type: 'approvalAnswered', commandId, accepted });
        } catch (error) {
          const code = error && typeof error === 'object' && typeof error.code === 'string' ? error.code : 'durable-approval-refused';
          const message = error instanceof Error ? error.message : String(error);
          await send({ type: 'approvalAnswered', commandId, accepted: false, error: { code, message } });
        }
        continue;
      }
      if (type === 'abort') {
        let aborted = false;
        try {
          await (nativeMap ? visible : root).abort(context);
          aborted = true;
        } catch { /* Report native failure without exposing an exception. */ }
        await send({ type: 'abortFinished', commandId, aborted });
        continue;
      }
      if (type !== 'input') throw new Error();
      let submission;
      try {
        const target = conversationId == null ? visible : await harness.conversation(conversationId, context);
        submission = await target.submit({ type: 'input', requestId, content: text, whenBusy: 'followUp' }, context);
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
    stopWorkflow?.();
    await stopFocusedRuntime?.();
    await harness.close(context);
    await models.settleCredentialWrites();
  }
}
