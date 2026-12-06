import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Readable } from 'node:stream';
import { createHostChannel, receiveNativeChiefReport } from './host-channel.mjs';

function fixture() {
  const lines = new Readable({ objectMode: true, read() {} });
  const frames = [];
  const channel = createHostChannel(lines, async frame => { frames.push(frame); });
  return { channel, frames, frame: value => lines.push(JSON.stringify(value)), close: () => lines.push(null) };
}

test('host replies reach an awaiting operation while a user command remains outstanding', { timeout: 1000 }, async () => {
  const f = fixture();
  const next = f.channel.commands().next();
  f.frame({ type: 'input', commandId: 1, text: 'work' });
  assert.equal((await next).value.text, 'work');
  const result = f.channel.operation(8, { type: 'launch', attemptId: 'attempt-1' });
  assert.equal(f.frames[0].conversationId, 8);
  f.frame({ type: 'operationResult', operationId: f.frames[0].operationId, ok: true, value: { status: 'accepted' } });
  assert.deepEqual(await result, { status: 'accepted' });
  f.close();
  await f.channel.finished;
});

test('an event handler may await host acknowledgement without blocking the pipe reader', { timeout: 1000 }, async () => {
  const f = fixture();
  const delivered = Promise.withResolvers();
  const sent = Promise.withResolvers();
  f.channel.onEvent(async (conversationId, event) => {
    const ack = f.channel.operation(conversationId, { type: 'ackEvent', requestId: event.requestId });
    sent.resolve();
    await ack;
    delivered.resolve(conversationId);
  });
  f.frame({ type: 'hostEvent', conversationId: 9, event: { type: 'report', requestId: 'report-1' } });
  await sent.promise;
  f.frame({ type: 'operationResult', operationId: f.frames[0].operationId, ok: true, value: { stage: 'accepted' } });
  assert.equal(await delivered.promise, 9);
  f.close();
  await f.channel.finished;
});

test('disconnect rejects pending operations rather than fabricating a failed external effect', { timeout: 1000 }, async () => {
  const f = fixture();
  const result = f.channel.operation(1, { type: 'launch', attemptId: 'uncertain' });
  const rejected = assert.rejects(result, /disconnected/);
  f.close();
  await rejected;
  await f.channel.finished;
});

test('cancellation refuses late replies and a new operation keeps its own identity', { timeout: 1000 }, async () => {
  const f = fixture();
  const controller = new AbortController();
  const first = f.channel.operation(1, { type: 'confirmDelegation' }, controller.signal);
  const rejected = assert.rejects(first, /cancelled/);
  controller.abort(new Error('cancelled'));
  await rejected;
  const second = f.channel.operation(2, { type: 'executionFacts' });
  f.frame({ type: 'operationResult', operationId: f.frames[0].operationId, ok: true, value: 'wrong' });
  f.frame({ type: 'operationResult', operationId: f.frames[1].operationId, ok: true, value: 'right' });
  assert.equal(await second, 'right');
  f.close();
  await f.channel.finished;
});

test('buffered events retain target identity and invalid targets terminate command processing', { timeout: 1000 }, async () => {
  const f = fixture();
  const delivered = Promise.withResolvers();
  f.frame({ type: 'hostEvent', conversationId: 12, event: { type: 'report', requestId: 'early' } });
  f.channel.onEvent((id, event) => delivered.resolve({ id, event }));
  assert.deepEqual(await delivered.promise, { id: 12, event: { type: 'report', requestId: 'early' } });
  const command = f.channel.commands().next();
  f.frame({ type: 'hostEvent', conversationId: 0, event: {} });
  await assert.rejects(command, /Invalid durable event target/);
  await f.channel.finished;
});

test('a native chief report acknowledges only after the report transaction returns', { timeout: 1000 }, async () => {
  const f = fixture();
  const entered = Promise.withResolvers();
  const durable = Promise.withResolvers();
  const report = { id: 'report-1', from: 'worker-chat', delegationId: 'worker-start', at: 1,
    body: { summary: 'Stored summary', outputs: [{ id: 'proof', path: '/work/proof.txt' }] } };
  f.frame({ type: 'nativeChiefReport', commandId: 21, reportId: report.id, report });
  const { value: command } = await f.channel.commands().next();
  const delivered = receiveNativeChiefReport({ async receiveChiefReport(input) {
    entered.resolve(input);
    return durable.promise;
  } }, command, async frame => { f.frames.push(frame); });
  try {
    assert.deepEqual(await entered.promise, { reportId: report.id, report });
    assert.deepEqual(f.frames, []);
  } finally {
    durable.resolve({ received: true, process: false });
    await delivered;
    f.close();
    await f.channel.finished;
  }
  assert.deepEqual(f.frames, [{ type: 'nativeChiefReportResult', commandId: 21, ok: true,
    value: { received: true, process: false } }]);
});

test('native chief report refusal never looks like a receipt or leaks the exception', async () => {
  const command = { commandId: 22, reportId: 'report-2', report: {} };
  const frames = [];
  await receiveNativeChiefReport({ async receiveChiefReport() { throw new Error('report body is private'); } },
    command, async frame => { frames.push(frame); });
  assert.deepEqual(frames, [{ type: 'nativeChiefReportResult', commandId: 22, ok: false,
    error: { code: 'native-chief-report-refused', message: 'Native workflow refused this chief report' } }]);
  await assert.rejects(receiveNativeChiefReport({ async receiveChiefReport() { return { received: true, process: true }; } },
    command, async frame => { frames.push(frame); throw new Error('disconnected'); }), /disconnected/);
  assert.equal(frames.length, 2, 'a lost acknowledgment does not emit a second result');
});
