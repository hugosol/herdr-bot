import { test } from 'node:test';
import assert from 'node:assert/strict';
import { observeNativeWorkflow } from './native-projection.mjs';

async function project(snapshot, pending = []) {
  const delivered = Promise.withResolvers();
  const detach = observeNativeWorkflow(
    { observeCommits: () => ({ detach() {} }) },
    { snapshot: async () => snapshot, pendingApprovals: async () => pending },
    JSON.stringify, frame => delivered.resolve(JSON.parse(frame)),
  );
  try { return await delivered.promise; } finally { detach(); }
}

const definition = (node, output) => ({ limit: 1, outputs: [output], nodes: { [node]: { approval: 'manual', outputs: [output] } } });
const invocation = (id, conversationId, frozen) => ({
  id, map: 'shared.json', conversationId, definition: frozen,
  status: 'active', nodes: {}, reports: [], outputs: [],
});

test('same-named invocations display their own frozen nodes and approval output requirements', { timeout: 1000 }, async () => {
  const first = invocation('first', 2, definition('original', 'before'));
  const second = invocation('second', 3, definition('replacement', 'after'));
  first.nodes.original = {
    attemptId: 'dispatch-first', execution: { kind: 'external', chatId: 'pi-leaf' },
    approved: null, decision: 'pending', collected: false, outputs: [{ id: 'before', path: '/work/before.txt' }],
  };
  const approval = {
    id: 'approval-first', taskId: 4, tool: 'approve', args: {}, status: 'pending',
    target: { kind: 'node', parent: { callId: 'first', nodeId: 'original', attemptId: 'dispatch-first' } },
  };
  const frame = await project({ calls: { first, second }, roles: {}, approvals: { [approval.id]: approval } }, [approval]);
  assert.equal(frame.type, 'nativeProjection');
  assert.deepEqual(frame.calls.map(call => ({ id: call.callId, nodes: call.nodes.map(node => node.nodeId) })), [
    { id: 'first', nodes: ['original'] }, { id: 'second', nodes: ['replacement'] },
  ]);
  assert.equal(frame.calls[0].nodes[0].status, 'launched');
  assert.equal(frame.confirmations[0].message, 'Map：shared.json (first)\n节点：original\n输出：before: /work/before.txt');
});

test('projects each dispatched node execution as a fact, including launches without a receipt', { timeout: 1000 }, async () => {
  const nodeDefinition = { approval: 'manual', outputs: [] };
  const call = {
    id: 'root', map: 'root.json', conversationId: 1, status: 'active',
    definition: { limit: 1, outputs: [], nodes: { review: nodeDefinition, script: nodeDefinition, end: nodeDefinition, nested: nodeDefinition, idle: nodeDefinition } },
    nodes: {
      review: { attemptId: 'dispatch:1', execution: { kind: 'external' }, approved: null, decision: 'pending', collected: false, outputs: [] },
      script: { attemptId: 'dispatch:2', execution: { kind: 'script' }, approved: null, decision: 'pending', collected: false, outputs: [] },
      end: { attemptId: 'dispatch:3', execution: { kind: 'end' }, approved: null, decision: 'pending', collected: false, outputs: [] },
      nested: { attemptId: 'dispatch:4', execution: { kind: 'native', conversationId: 7, childCallId: 'dispatch:4' },
        approved: null, decision: 'pending', collected: false, outputs: [] },
    },
    reports: [], outputs: [],
  };
  const frame = await project({ calls: { root: call }, roles: {}, approvals: {} });
  // Launch receipts are absent here: the projection must keep the execution
  // kind without inventing chatId or pid, and must not leak the internal child call id.
  assert.deepEqual(frame.calls[0].nodes.slice(0, 4).map(node => node.execution), [
    { kind: 'external' }, { kind: 'script' }, { kind: 'end' }, { kind: 'native', conversationId: 7 },
  ]);
  assert.deepEqual(frame.calls[0].nodes[4], { nodeId: 'idle', status: 'pending' });
  call.nodes.review.execution = { kind: 'external', chatId: 'external-chat' };
  call.nodes.script.execution = { kind: 'script', pid: 4242 };
  call.nodes.end.execution = { kind: 'end', chatId: 'end-chat' };
  const received = await project({ calls: { root: call }, roles: {}, approvals: {} });
  assert.deepEqual(received.calls[0].nodes.slice(0, 4).map(node => node.execution), [
    { kind: 'external', chatId: 'external-chat' }, { kind: 'script', pid: 4242 }, { kind: 'end', chatId: 'end-chat' },
    { kind: 'native', conversationId: 7 },
  ]);
  assert.deepEqual(received.calls[0].nodes[4], { nodeId: 'idle', status: 'pending' });
});

test('chief Task and Map approvals show their business previews before launch', { timeout: 1000 }, async () => {
  const inputs = [{ id: 'clone_request', required: true,
    schema: { type: 'object', properties: { github_url: { type: 'string' } }, required: ['github_url'], additionalProperties: false } }];
  const parameters = { clone_request: { github_url: 'https://github.com/example/repo' } };
  const mapPlan = {
    kind: 'map', title: '确认 Bot 委派启动', message: 'Bot：Builder\nMap：Assembly\n管理者 Task：Coordinator',
    inputs, parameters,
  };
  const approvals = {
    'approval-task': {
      id: 'approval-task', taskId: 8, tool: 'chief_delegate', status: 'pending',
      plan: { kind: 'task', title: '确认 Bot 委派启动', message: 'Bot：Reviewer\n执行位置：reviews\n业务输入：Check the proofs' },
    },
    'approval-map': {
      id: 'approval-map', taskId: 9, tool: 'chief_delegate', status: 'pending', plan: mapPlan,
    },
  };
  const frame = await project({ calls: {}, roles: {}, approvals }, Object.values(approvals));
  assert.deepEqual(frame.confirmations, [
    { confirmationId: 'approval-task', expiresAt: null, replaySafe: true, title: '确认 Bot 委派启动',
      message: 'Bot：Reviewer\n执行位置：reviews\n业务输入：Check the proofs' },
    { confirmationId: 'approval-map', expiresAt: null, replaySafe: true, title: mapPlan.title,
      message: mapPlan.message, form: { inputs, parameters } },
  ]);
});
