import assert from 'node:assert/strict';
import test from 'node:test';
import { toolTranscript } from './tool-transcript.mjs';

function calls(id, items) {
  return { id, kind: 'pi.assistant', model: [{ role: 'assistant', content: items.map(([callId, name, args]) => ({
    type: 'toolCall', id: callId, name, arguments: args,
  })) }] };
}

function result(id, callId, value, isError = false) {
  return { id, kind: 'pi.tool-result', model: [{ role: 'toolResult', toolCallId: callId, isError,
    content: [{ type: 'text', text: typeof value === 'string' ? value : JSON.stringify(value) }],
  }] };
}

test('live and replay messages keep only their own valid Unix millisecond timestamps', () => {
  const entries = [
    { id: 1, kind: 'pi.user', model: [{ role: 'user', content: 'Question', timestamp: 1700000000123 }] },
    { id: 2, kind: 'pi.assistant', model: [{ role: 'assistant', content: [{ type: 'text', text: 'Answer' }], timestamp: 1700000000456 }] },
    { id: 3, kind: 'pi.user', timestamp: 1700000000789, model: [{ role: 'user', content: 'Undated' }] },
  ];
  const expected = [
    { entryId: 1, role: 'user', text: 'Question', timestamp: 1700000000123 },
    { entryId: 2, role: 'assistant', text: 'Answer', timestamp: 1700000000456 },
    { entryId: 3, role: 'user', text: 'Undated' },
  ];
  const live = toolTranscript(42);
  assert.deepEqual(entries.flatMap(entry => live([entry]).messages), expected);
  assert.deepEqual(toolTranscript(42)(entries).messages, expected);
  for (const timestamp of [null, '1700000000123', NaN, Infinity, -1, 1.5, Number.MAX_SAFE_INTEGER]) {
    const entry = { id: 4, kind: 'pi.assistant', model: [{ role: 'assistant', content: [{ type: 'text', text: 'Old answer' }], timestamp }] };
    assert.deepEqual(toolTranscript(42)([entry]).messages, [{ entryId: 4, role: 'assistant', text: 'Old answer' }]);
  }
});

test('projects unknown tools, bounds all three details, and leaves native records intact', () => {
  const input = 'a'.repeat(9000) + 'original argument tail';
  const output = '🟢'.repeat(5000) + 'original result tail';
  const failure = 'e'.repeat(2500) + 'original error tail';
  const entries = [calls(11, [['fetch', 'custom_tool', { input }], ['broken', 'other_tool', {}]]),
    result(12, 'fetch', output), result(13, 'broken', failure, true)];
  const original = structuredClone(entries);
  const { tools: [fetch, broken] } = toolTranscript(42)(entries);
  assert.deepEqual([fetch.conversationId, fetch.entryId, fetch.callId, fetch.name, fetch.status], [42, 11, 'fetch', 'custom_tool', 'done']);
  assert.equal(fetch.argumentsText, '{"input":"' + 'a'.repeat(7990));
  assert.equal(fetch.argumentsTruncated, true);
  assert.equal(fetch.resultText, '🟢'.repeat(4000));
  assert.equal(fetch.resultTruncated, true);
  assert.equal(fetch.isError, false);
  assert.equal(broken.isError, true);
  assert.equal(broken.errorText, 'e'.repeat(2000));
  assert.equal(broken.errorTruncated, true);
  assert.equal(broken.resultText, undefined);
  assert.deepEqual(entries, original);
});

test('emits the same recorded error and business payload for incremental live and replay views', () => {
  const entries = [calls(1, [
    ['d', 'chief_delegate', { botId: 'map-bot', zoneId: 'work', input: 'first line\nsecond line', managerTaskId: 'manager' }],
    ['f', 'chief_definitions', { kind: 'maps', id: 'sample' }],
    ['r', 'run', { action: 'dispatch', nodes: ['review'] }],
    ['s', 'chief_report', { body: { summary: 'Needs review', result: 'blocked' } }],
    ['u', 'chief_resend_report', { id: 'saved-1' }],
    ['v', 'chief_read_report', { id: 'saved-2' }],
    ['l', 'chief_delegate', { botId: 'unknown-bot', zoneId: 'work' }],
    ['t', 'chief_delegate', { botId: 'task-bot', zoneId: 'work' }],
  ]), result(2, 'f', { map: { title: 'Example' } }), result(3, 'd', { targetKind: 'map', status: 'accepted', callId: 'map-42' }),
  result(4, 'r', { status: 'accepted', mapTitle: 'Example', attempts: [{ nodeId: 'review', attemptId: 'attempt-1' }] }),
  result(5, 's', { saved: true, report: { id: 'saved-1' }, notification: { status: 'uncertain' } }),
  result(6, 'u', { code: 'confirmation-refused', message: 'Operator declined' }, true),
  result(7, 'v', { report: { id: 'saved-2', body: { summary: 'Read\nthis report', result: 'blocked' } } }),
  result(8, 'l', { code: 'launch-unknown', message: 'Receipt lost' }, true),
  result(9, 't', { launchId: 'native-task-1', name: 'Delegated agent', zone: 'work', taskId: 'leaf-task',
    agentId: 'child-agent', stage: 'starting', inputSubmitted: false })];
  const live = toolTranscript(42);
  const pending = live([entries[0]], { tools: [{ callId: 'd', status: 'waiting' }] }).tools;
  assert.equal(pending[0].status, 'waiting');
  const changes = entries.slice(1).flatMap(entry => live([entry]).tools);
  assert.equal(pending[0].status, 'waiting', 'a later receipt must not mutate a previously projected frame');
  assert.deepEqual(toolTranscript(42)(entries).tools, pending.map(item => changes.find(change => change.callId === item.callId)));
  const [definitions, delegate, run, submit, resend, read, unresolved, task] = changes;
  assert.match(definitions.summary, /Map.*sample/);
  assert.match(definitions.resultText, /Example/);
  assert.deepEqual(delegate.target, { kind: 'map', callId: 'map-42' });
  assert.deepEqual(task.target, { kind: 'task', botId: 'task-bot', taskId: 'leaf-task', agentId: 'child-agent' });
  const historical = toolTranscript(42)([entries[0], result(9, 't', {
    id: 'native-task-1', taskId: 'leaf-task', chatId: 'child-agent', stage: 'starting',
  })]);
  assert.deepEqual(historical.tools.find(tool => tool.callId === 't').target, task.target);
  assert.equal(unresolved.target, undefined);
  assert.match(delegate.summary, /map-bot.*work.*Map.*已接纳/);
  assert.doesNotMatch(delegate.summary, /已完成/);
  assert.match(delegate.argumentsText, /manager/);
  assert.match(run.summary, /dispatch.*review.*Example/);
  assert.match(submit.summary, /saved-1.*已保存.*投递未确认/);
  assert.match(resend.summary, /saved-1.*已拒绝/);
  assert.match(resend.errorText, /Operator declined/);
  assert.match(read.summary, /saved-2.*Read this report/);
  assert.match(unresolved.summary, /unknown-bot.*结果未确认/);
  assert.doesNotMatch(unresolved.summary, /已接纳|失败|已完成/);
  assert.ok(changes.every(tool => !/[\r\n\u2028\u2029]/.test(tool.summary)));
});

test('keeps script attempts attached to their recorded dispatch, including interrupted and retried calls', () => {
  const args = { action: 'dispatch', nodeId: 'same-node' };
  const entries = [calls(11, [['reused-call-id', 'run', args]]),
    result(12, 'reused-call-id', { attemptId: 'dispatch:31', pid: 991 }),
    calls(17, [['reused-call-id', 'run', args]]),
    result(19, 'reused-call-id', 'Tool interrupted', true),
    calls(23, [['external', 'run', args]]), result(24, 'external', { attemptId: 'dispatch:38', agentId: 'external-agent' })];
  const history = toolTranscript(42, { native: true, taskIds: new Map([['17:reused-call-id', 36], ['23:external', 38]]) });
  assert.deepEqual(history(entries).tools.map(({ entryId, dispatchAttempt }) => [entryId, dispatchAttempt]), [
    [11, { attemptId: 'dispatch:31', script: true }],
    [17, { attemptId: 'dispatch:36' }],
    [23, undefined],
  ]);

  const live = toolTranscript(42, { native: true });
  const pending = live([entries[0]], { tools: [{ taskId: 31, callId: 'reused-call-id', status: 'running' }] }).tools[0];
  const first = live([entries[1]]).tools[0];
  const retry = live(entries.slice(2, 4), { tools: [{ taskId: 36, callId: 'reused-call-id', status: 'done', entry: 19 }] }).tools[0];
  assert.deepEqual(pending.dispatchAttempt, { attemptId: 'dispatch:31' });
  assert.deepEqual(first.dispatchAttempt, { attemptId: 'dispatch:31', script: true });
  assert.deepEqual(retry.dispatchAttempt, { attemptId: 'dispatch:36' });
});

test('projects file and shell arguments and actual content without treating tool completion as business completion', () => {
  const command = 'echo one\r\n  echo two';
  const entries = [calls(1, [
    ['r', 'read', { path: 'owned.txt', offset: 2, limit: 1 }],
    ['w', 'write', { path: 'out.txt', content: 'literal content' }],
    ['e', 'edit', { path: 'out.txt', edits: [{ oldText: 'literal', newText: 'updated' }] }],
    ['b', 'bash', { command, timeout: 2 }],
  ]), result(2, 'r', 'existing line'), result(3, 'b', 'one\ntwo')];
  const [read, write, edit, bash] = toolTranscript(1)(entries).tools;
  assert.equal(read.summary, 'owned.txt');
  assert.equal(read.resultText, 'existing line');
  assert.match(read.argumentsText, /"offset":2,"limit":1/);
  assert.match(write.argumentsText, /literal content/);
  assert.match(edit.argumentsText, /updated/);
  assert.equal(bash.summary, 'echo one echo two');
  assert.equal(bash.resultText, 'one\ntwo');
  assert.equal(bash.command, command);
});
