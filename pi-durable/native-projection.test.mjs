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

test('chief Task and Map approvals show their business previews before launch', { timeout: 1000 }, async () => {
  const mapPlan = {
    kind: 'map', title: '确认 Bot 委派启动', message: 'Bot：Builder\nMap：Assembly\n管理者 Task：Coordinator',
    definition: { limit: 1, outputs: [], nodes: {}, inputs: [{ id: 'clone_request', required: true,
      schema: { type: 'object', properties: { github_url: { type: 'string' } }, required: ['github_url'], additionalProperties: false } }] },
    parameters: { clone_request: { github_url: 'https://github.com/example/repo' } },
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
      message: mapPlan.message, plan: mapPlan },
  ]);
});
