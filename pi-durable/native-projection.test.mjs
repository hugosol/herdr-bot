import { test } from 'node:test';
import assert from 'node:assert/strict';
import { nativeDelegationPlan, observeNativeWorkflow, projectConversationPhase, reviewedDelegationPlan } from './native-projection.mjs';

async function project(snapshot, pending = []) {
  const delivered = Promise.withResolvers();
  const detach = observeNativeWorkflow(
    { observeCommits: () => ({ detach() {} }) },
    { snapshot: async () => snapshot, pendingApprovals: async () => pending },
    JSON.stringify, frame => delivered.resolve(JSON.parse(frame)),
  );
  try { return await delivered.promise; } finally { detach(); }
}

function loadedSession({ calls = {}, live = {}, rootConversationId = 1 }) {
  const frames = [];
  const reads = [];
  const observers = [];
  const harness = {
    observeCommits(observer) { observers.push(observer); return { detach() {} }; },
    async snapshot(_token, conversationId) { reads.push(conversationId); return live[conversationId]; },
    watch() { throw new Error('phase projection must not open conversation watches'); },
  };
  const detach = observeNativeWorkflow(harness,
    { snapshot: async () => ({ calls, roles: {}, approvals: {} }), pendingApprovals: async () => [] },
    JSON.stringify, frame => frames.push(JSON.parse(frame)),
    { liveDoc: { definition: { kind: 'pi.live' } }, context: {}, rootConversationId });
  return { frames, reads, observers, detach };
}

async function waitForFrames(frames, count) {
  const deadline = Date.now() + 1000;
  while (frames.length < count && Date.now() < deadline) await new Promise(resolve => setTimeout(resolve, 5));
  assert.ok(frames.length >= count, `expected ${count} frame(s), received ${frames.length}`);
}

const activeCall = (id, conversationId) => ({ id, map: 'map.json', conversationId, status: 'active',
  definition: { nodes: {} }, nodes: {}, reports: [], outputs: [] });
const phaseFrame = frame => frame.phases;
const run = { taskId: 1, inputs: [], turns: 0 };

test('only the current script attempt’s negative receipt is a failure, not an external progress report', async () => {
  const call = activeCall('root', 1);
  call.definition.nodes = { script: {}, external: {} };
  call.nodes = {
    script: { attemptId: 'old', execution: { kind: 'script' }, latestReportIndex: 0 },
    external: { attemptId: 'task', execution: { kind: 'external' }, latestReportIndex: 1 },
  };
  call.reports = [
    { attemptId: 'old', body: 'failed to write', canComplete: false },
    { attemptId: 'task', body: 'in progress', canComplete: false },
  ];
  const snapshot = { calls: { root: call }, roles: {}, approvals: {} };
  const nodes = (await project(snapshot)).calls[0].nodes;
  assert.deepEqual(nodes.map(node => node.status), ['failed', 'launched']);
  assert.equal(nodes[0].latestReportBody, 'failed to write');
  call.nodes.script.attemptId = 'retry';
  const retried = (await project(snapshot)).calls[0].nodes[0];
  assert.equal(retried.status, 'launched');
  assert.equal(retried.latestReportBody, undefined);
  call.nodes.script.latestReportIndex = 2;
  call.reports.push({ attemptId: 'retry', body: 'done', canComplete: true });
  assert.equal((await project(snapshot)).calls[0].nodes[0].status, 'succeeded');
});

test('classifies pi.live run state into one of the six tree phases', () => {
  assert.equal(projectConversationPhase(undefined), 'idle');
  assert.equal(projectConversationPhase({}), 'idle');
  assert.equal(projectConversationPhase({ runFailure: { taskId: 1, inputs: [], reason: 'model_error' } }), 'failed');
  assert.equal(projectConversationPhase({ run: { ...run, afterRun: { tasks: [] } } }), 'after-run');
  assert.equal(projectConversationPhase({ run, generation: { attempt: 1 } }), 'generating');
  assert.equal(projectConversationPhase({ run, generation: { attempt: 1, retry: { at: 1, error: 'backoff' } } }), 'waiting');
  assert.equal(projectConversationPhase({ run, tools: [{ status: 'pending' }] }), 'tools');
  assert.equal(projectConversationPhase({ run, tools: [{ status: 'running' }] }), 'tools');
  assert.equal(projectConversationPhase({ run, tools: [{ status: 'sleeping' }] }), 'waiting');
  assert.equal(projectConversationPhase({ run, tools: [{ status: 'done' }] }), 'waiting');
  assert.equal(projectConversationPhase({ run }), 'waiting');
});

test('projects pi.live phases for loaded tree conversations only, without persisting them', async () => {
  const session = loadedSession({
    calls: { two: activeCall('two', 2), three: activeCall('three', 3), four: activeCall('four', 4),
      five: activeCall('five', 5), six: activeCall('six', 6) },
    live: {
      1: { run: { taskId: 1, inputs: [], turns: 0 }, generation: { attempt: 1 } },
      2: { run: { taskId: 2, inputs: [], turns: 0 }, tools: [{ callId: 'read', name: 'read', status: 'running' }] },
      3: { run: { taskId: 3, inputs: [], turns: 1, afterRun: { tasks: [] } } },
      4: { runFailure: { taskId: 4, inputs: [], reason: 'model_error' } },
      5: { run: { taskId: 5, inputs: [], turns: 0 } },
    },
  });
  try {
    await waitForFrames(session.frames, 1);
    assert.deepEqual(phaseFrame(session.frames[0]), [
      { conversationId: 1, phase: 'generating' },
      { conversationId: 2, phase: 'tools' },
      { conversationId: 3, phase: 'after-run' },
      { conversationId: 4, phase: 'failed' },
      { conversationId: 5, phase: 'waiting' },
      { conversationId: 6, phase: 'idle' },
    ]);
    assert.deepEqual([...session.reads].sort((left, right) => left - right), [1, 2, 3, 4, 5, 6]);
  } finally { session.detach(); }
});

test('updates an unfocused loaded conversation when its pi.live document commits', async () => {
  const live = {
    1: { run: { taskId: 1, inputs: [], turns: 0 }, generation: { attempt: 1 } },
    2: { runFailure: { taskId: 2, inputs: [], reason: 'model_error' } },
  };
  const session = loadedSession({ calls: { child: activeCall('child', 2) }, live });
  try {
    await waitForFrames(session.frames, 1);
    assert.deepEqual(phaseFrame(session.frames[0]), [
      { conversationId: 1, phase: 'generating' }, { conversationId: 2, phase: 'failed' },
    ]);
    live[2] = { run: { taskId: 2, inputs: [], turns: 0 } };
    session.observers[0].advance({ changes: [
      { type: 'document', kind: 'change', conversationId: 2, record: { kind: 'pi.live' } },
    ] }, {});
    await waitForFrames(session.frames, 2);
    assert.deepEqual(phaseFrame(session.frames[1]), [
      { conversationId: 1, phase: 'generating' }, { conversationId: 2, phase: 'waiting' },
    ]);
    assert.equal(session.reads.filter(conversationId => conversationId === 1).length, 1,
      'an unfocused phase read must not re-read the focused conversation');
    assert.equal(session.reads.filter(conversationId => conversationId === 2).length, 2);
    const frameCount = session.frames.length;
    const readCount = session.reads.length;
    session.observers[0].advance({ changes: [
      { type: 'document', kind: 'change', conversationId: 99, record: { kind: 'pi.live' } },
    ] }, {});
    await new Promise(resolve => setTimeout(resolve, 20));
    assert.equal(session.frames.length, frameCount, 'a conversation outside the tree must not repaint the tree');
    assert.equal(session.reads.length, readCount, 'a conversation outside the tree must not be read');
  } finally { session.detach(); }
});

const definition = (node, output) => ({ limit: 1, outputs: [output], nodes: { [node]: { approval: 'manual', outputs: [output] } } });
const invocation = (id, conversationId, frozen) => ({
  id, map: 'shared.json', conversationId, definition: frozen,
  status: 'active', nodes: {}, reports: [], outputs: [],
});

test('same-named invocations display their own frozen nodes and approval output requirements', { timeout: 1000 }, async () => {
  const first = invocation('first', 2, definition('original', 'before'));
  const second = invocation('second', 3, definition('replacement', 'after'));
  first.definition.nodes.original.target = { title: 'Original review' };
  second.definition.nodes.replacement.target = { title: 'Updated review' };
  first.definition.nodes.original.request = 'Review the original\n  Keep annotations.';
  second.definition.nodes.replacement.request = 'Check the revision.';
  first.bindings = [{ id: 'working_doc', path: '/work/input.txt' }];
  first.nodes.original = {
    files: [{ id: 'source', path: '/work/input.txt' }],
    attemptId: 'dispatch-first', execution: { kind: 'external', agentId: 'pi-leaf' },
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
  assert.equal(frame.calls[0].nodes[0].title, 'Original review');
  assert.deepEqual(frame.calls[0].bindings, first.bindings);
  assert.deepEqual(frame.calls[0].nodes[0].files, first.nodes.original.files);
  assert.deepEqual(frame.calls[0].outputs, []);
  assert.equal(frame.calls[1].nodes[0].status, 'pending');
  assert.equal(frame.calls[1].nodes[0].title, 'Updated review');
  assert.equal(frame.calls[0].nodes[0].request, 'Review the original\n  Keep annotations.');
  assert.equal(frame.calls[1].nodes[0].request, 'Check the revision.');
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
  // kind without inventing agentId or pid, and must not leak the internal child call id.
  assert.deepEqual(frame.calls[0].nodes.slice(0, 4).map(node => node.execution), [
    { kind: 'external' }, { kind: 'script' }, { kind: 'end' }, { kind: 'native', conversationId: 7 },
  ]);
  assert.equal(Object.hasOwn(frame.calls[0].nodes[0], 'title'), false);
  assert.deepEqual(frame.calls[0].nodes[4], { nodeId: 'idle', status: 'pending' });
  call.nodes.review.execution = { kind: 'external', agentId: 'external-agent' };
  call.nodes.script.execution = { kind: 'script', pid: 4242 };
  call.nodes.end.execution = { kind: 'end', agentId: 'end-agent' };
  const received = await project({ calls: { root: call }, roles: {}, approvals: {} });
  assert.deepEqual(received.calls[0].nodes.slice(0, 4).map(node => node.execution), [
    { kind: 'external', agentId: 'external-agent' }, { kind: 'script', pid: 4242 }, { kind: 'end', agentId: 'end-agent' },
    { kind: 'native', conversationId: 7 },
  ]);
  assert.deepEqual(received.calls[0].nodes[4], { nodeId: 'idle', status: 'pending' });
});

test('serialized chief previews restore public delegation inputs without a second Map form', async () => {
  const title = '确认 Bot 委派启动';
  const message = 'Original technical preview\n{"not":"the source of display fields"}';
  const common = { dockId: 'work', dockSource: 'chief', cwd: '/work', userInput: 'Quoted "brief"\n  ', materials: [], outputRule: [] };
  const task = { ...common, kind: 'task', botId: 'analyst', botName: 'Analyst', taskId: 'worker', taskName: 'Worker', files: [] };
  const map = { ...common, kind: 'map', botId: 'builder', botName: 'Builder', mapName: 'Assembly', mapFile: 'build.json',
    managerTaskId: 'manager', managerTaskName: 'Coordinator', managerSource: 'default',
    materials: [{ id: 'policy', dockId: 'docs', path: 'rules.txt' }], outputRule: [{ id: 'package' }] };
  const parameters = { brief: '' };
  const files = [{ id: 'policy', dockId: 'docs', path: '/docs/rules.txt' }];
  const inputs = [
    { id: 'brief', mode: 'text', required: true, description: 'Brief' },
    { id: 'policy', mode: 'file', required: false },
    { id: 'missing', mode: 'file', required: true },
    { id: 'optional', mode: 'text', required: false },
  ];
  const definition = {
    inputs, inputBindings: { brief: 'source', policy: 'rules', missing: 'other', optional: 'empty' },
    variables: [{ id: 'source', default: { text: 'Overridden' } }, { id: 'empty', default: { text: '' } },
      { id: 'other' }, { id: 'rules', default: { path: 'fallback.txt', dock_id: 'fallback' } },
      { id: 'private', default: { text: 'Never expose internal variables' } }],
  };
  const taskPlan = nativeDelegationPlan({ kind: 'task', title, message, delegation: task });
  const mapPlan = nativeDelegationPlan({ kind: 'map', title, message, delegation: { ...map }, definition, files, parameters,
    instructions: 'Never expose the manager prompt' });
  // Only these fields survive the external workflow's prepareChiefDelegation.
  const pending = JSON.parse(JSON.stringify([
    { id: 'task', taskId: 1, tool: 'chief_delegate', status: 'pending', plan: { kind: 'task', title, message: taskPlan.message } },
    { id: 'map', taskId: 2, tool: 'chief_delegate', status: 'pending', plan: { kind: 'map', title, message: mapPlan.message,
      inputs: mapPlan.definition.inputs, parameters: mapPlan.parameters } },
  ]));
  const frame = await project({ calls: {}, roles: {}, approvals: { task: pending[0], map: pending[1] } }, pending);
  assert.deepEqual(frame.confirmations, [
    { confirmationId: 'task', expiresAt: null, replaySafe: true, title, message, delegation: task },
    { confirmationId: 'map', expiresAt: null, replaySafe: true, title, message,
      delegation: { ...map, files, parameters, inputs: [
        { ...inputs[0], default: { text: 'Overridden' } }, { ...inputs[1], default: { path: 'fallback.txt', dockId: 'fallback' } },
        inputs[2], { ...inputs[3], default: { text: '' } },
      ] } },
  ]);
});

test('review results show adopted Map inputs and Task options without exposing private source definitions', () => {
  const files = [{ id: 'brief', path: '/operator/edited.txt' }];
  const map = reviewedDelegationPlan({ kind: 'map', instructions: 'Private manager prompt', parameters: { topic: '' }, files,
    delegation: { mapFile: 'build.json', managerTaskId: 'chosen', userInput: '', materials: [{ path: 'proposal.txt' }] } });
  assert.deepEqual(map.adopted, { mapFile: 'build.json', managerTaskId: 'chosen', userInput: '', files, parameters: { topic: '' } });
  const task = reviewedDelegationPlan({ kind: 'task', delegation: { taskId: 'worker', model: 'provider/new', suite: null,
    skill: 'inspect', skillArgs: 'edited', autoComplete: true, files, outputRule: [{ id: 'edited' }], expectedTask: { prompt: 'Private Task prompt' } } });
  assert.deepEqual(task.adopted, { taskId: 'worker', model: 'provider/new', suite: null, skill: 'inspect', skillArgs: 'edited',
    autoComplete: true, files, outputRule: [{ id: 'edited' }] });
});

test('chief Manager names follow the approved invocation, not its Task, siblings or a changed Map target', async () => {
  const calls = {}, approvals = {};
  for (const [taskId, mapName, mapFile] of [[1, '设计评审', 'shared.json'], [2, '发布检查', 'shared.json'], [3, '原调用', 'old.json']]) {
    const id = 'chief:' + taskId;
    calls[id] = invocation(id, taskId + 1, definition('review', 'report'));
    const { message } = nativeDelegationPlan({ kind: 'map', message: 'preview', definition: { variables: [], inputs: [] },
      delegation: { kind: 'map', managerTaskName: 'Manager Task', mapFile, mapName } });
    approvals['approval:' + taskId] = { tool: 'chief_delegate', status: 'approved', taskId, plan: { kind: 'map', message } };
  }
  const frame = await project({ calls, roles: {}, approvals });
  assert.deepEqual(frame.calls.map(call => call.mapName ?? call.mapTitle), ['设计评审', '发布检查', 'shared.json']);
});

test('legacy chief Task and Map approvals still show their business previews before launch', { timeout: 1000 }, async () => {
  const inputs = [{ id: 'github_url', mode: 'text', required: true, description: 'GitHub URL' }];
  const parameters = { github_url: 'https://github.com/example/repo' };
  const mapPlan = {
    kind: 'map', title: '确认 Bot 委派启动', message: 'Bot：Builder\nMap：Assembly\n管理者 Task：Coordinator',
    inputs: [...inputs, { id: 'policy', mode: 'file', required: false }], parameters,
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
