import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Readable } from 'node:stream';
import { createHostChannel } from './host-channel.mjs';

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
