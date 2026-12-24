import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { DatabaseSync } from 'node:sqlite';
import { fileURLToPath } from 'node:url';
import { BACKGROUND_CONTEXT as context } from '@earendil-works/chord/context';
import { createModels } from '@earendil-works/pi-ai';
import { Harness, UserEntry, createRegistry, defineDoc, defineExtension, defineTask } from '@earendil-works/pi-durable';
import { openNodeSqliteStorage } from '@earendil-works/pi-durable/storage/sqlite/node';

const cli = fileURLToPath(new URL('./dist/cli.mjs', import.meta.url));
const launchId = 'scheduler-launch';
const callId = 'scheduler:scheduler-launch';
const requestText = 'Use the approved scheduler input.';

async function fixture(t, version = 5, approvals = {}) {
  const directory = await mkdtemp(join(tmpdir(), 'native-scheduler-reader-'));
  t.after(() => rm(directory, { recursive: true, force: true }));
  const database = join(directory, 'data.sqlite');
  const stateDoc = defineDoc({ kind: 'durable-workflow.state', version: 1, scope: 'session', checkpointWhen: () => false,
    initial: () => ({ deployment: { version }, calls: {}, roles: {}, approvals, collections: {}, launches: {}, taskLaunches: {}, chiefReports: {} }) });
  const lifetime = defineTask({ name: 'durable-workflow.lifetime', version: 1, initial: () => ({ phase: 'start' }), phases: {
    start: (_task, runtime, ctx) => runtime.commit(() => ({ status: 'terminal', outcome: { status: 'completed', result: null } }), ctx),
  } });
  const registry = createRegistry();
  registry.install(defineExtension({ name: 'reader-fixture', tasks: [lifetime] }));
  const harness = await Harness.open(await openNodeSqliteStorage(database), { registry, models: createModels() }, context);
  try {
    const root = await harness.root(context, { init: async tx => { await tx.doc(stateDoc); } });
    const receipt = await harness.commit(async tx => {
      const taskId = await tx.createTask(lifetime, {}, { ownership: { kind: 'conversation' }, conversationId: root.id, background: true });
      const manager = await tx.createConversation({ ownership: { kind: 'task', taskId } });
      const receipt = { launchId, callId, conversationId: manager.id, anchorConversationId: root.id };
      const state = await tx.doc(stateDoc);
      state.launches[launchId] = receipt;
      state.calls[callId] = { id: callId, conversationId: manager.id, origin: { kind: 'scheduler', launchId } };
      state.roles[manager.id] = { manages: callId };
      await tx.appendEntry(UserEntry, manager.id, { model: [{ role: 'user', content: requestText, timestamp: 1 }] });
      return receipt;
    }, context);
    return { database, receipt };
  } finally {
    await harness.close(context);
  }
}

function read(mode, database, fields = {}, { status = 0, agentId = launchId } = {}) {
  const child = spawnSync(process.execPath, [cli, mode], {
    input: JSON.stringify({ agentId, runId: 'reader-run', database, runtimeKind: 'native', ...fields }) + '\n',
    encoding: 'utf8', timeout: 3000, windowsHide: true,
  });
  assert.ifError(child.error);
  assert.equal(child.status, status, `${child.stdout}\n${child.stderr}`);
  return child.stdout.trim().split('\n').map(line => JSON.parse(line));
}

for (const version of [4, 5]) test(`native v${version} map receipt can be read after close without a provider or workflow module`, async t => {
  const { database, receipt } = await fixture(t, version);
  const before = await readFile(database);
  const lookup = id => read('--map-launch', database, { launchId: id, commandId: 2 });
  assert.deepEqual(lookup(launchId), [{ agentId: launchId, runId: 'reader-run', type: 'mapLaunchResult', commandId: 2, launchId, receipt }]);
  assert.deepEqual(lookup('constructor'), [{ agentId: launchId, runId: 'reader-run', type: 'mapLaunchResult', commandId: 2,
    launchId: 'constructor', receipt: null }]);
  assert.deepEqual(await readFile(database), before);
});

test('offline delegation receipts distinguish a refusal from an unconfirmed request without rewriting history', async t => {
  const requestId = 'a'.repeat(32);
  const confirmationId = 'approval:3';
  const { database } = await fixture(t, 5, {
    [confirmationId]: { tool: 'chief_delegate', status: 'refused', decision: { requestId, approved: false, feedback: 'Revise' } },
  });
  const before = await readFile(database);
  const lookup = (id, request) => read('--delegation-receipt', database, { confirmationId: id, requestId: request, commandId: 4 })[0];
  assert.deepEqual(lookup(confirmationId, requestId), { agentId: launchId, runId: 'reader-run', type: 'approvalAnswered',
    commandId: 4, accepted: true, approved: false });
  for (const reply of [lookup(confirmationId, 'b'.repeat(32)), lookup('approval:4', requestId)]) {
    assert.equal(reply.accepted, false);
    assert.equal(reply.error.code, 'launch-pending');
  }
  assert.deepEqual(await readFile(database), before);
});

test('old storage schema is rejected without rewriting the database', async t => {
  const { database, receipt } = await fixture(t);
  const db = new DatabaseSync(database);
  try { db.exec('UPDATE durable_schema SET version = 2'); }
  finally { db.close(); }
  const before = await readFile(database);
  for (const [mode, fields] of [
    ['--history', { conversationId: receipt.anchorConversationId, managerConversationId: receipt.conversationId }],
    ['--map-launch', { launchId, commandId: 2 }],
  ]) {
    assert.deepEqual(read(mode, database, fields, { status: 1 }),
      [{ agentId: launchId, runId: 'reader-run', type: 'error', code: 'storage-incomplete' }]);
  }
  assert.deepEqual(await readFile(database), before);
});

for (const version of [2, 3]) {
  test(`workflow v${version} rejects history and launch lookup without rewriting storage`, async t => {
    const { database, receipt } = await fixture(t, version);
    const before = await readFile(database);
    for (const [mode, fields] of [
      ['--history', { conversationId: receipt.anchorConversationId, managerConversationId: receipt.conversationId }],
      ['--map-launch', { launchId, commandId: 2 }],
    ]) {
      assert.deepEqual(read(mode, database, fields, { status: 1 }),
        [{ agentId: launchId, runId: 'reader-run', type: 'error', code: 'workflow-incompatible' }]);
    }
    assert.deepEqual(await readFile(database), before);
  });
}

test('native manager history reads the visible conversation and rejects mismatched launch identity', async t => {
  const { database, receipt } = await fixture(t);
  const ids = { conversationId: receipt.anchorConversationId, managerConversationId: receipt.conversationId };
  const frames = read('--history', database, ids);
  assert.deepEqual(frames.flatMap(frame => frame.messages ?? []).map(({ role, text, timestamp }) => ({ role, text, timestamp })),
    [{ role: 'user', text: requestText, timestamp: 1 }]);
  assert.equal(frames.at(-1).type, 'historyEnd');
  assert.equal(frames.at(-1).conversationId, ids.managerConversationId);
  for (const [fields, agentId] of [[ids, 'wrong-launch'], [{ conversationId: ids.conversationId }, launchId],
    [{ ...ids, managerConversationId: ids.conversationId }, launchId]]) {
    assert.deepEqual(read('--history', database, fields, { status: 1, agentId }),
      [{ agentId, runId: 'reader-run', type: 'error', code: 'storage-incomplete' }]);
  }
});
