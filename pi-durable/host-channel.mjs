export async function receiveNativeChiefReport(native, { commandId, reportId, report }, send) {
  if (!Number.isSafeInteger(commandId) || commandId < 1 || typeof reportId !== 'string' || !reportId.trim()) {
    throw new Error('Invalid native chief report command');
  }
  const reply = { type: 'nativeChiefReportResult', commandId };
  let value;
  try {
    value = await native.receiveChiefReport({ reportId, report });
  } catch {
    await send({ ...reply, ok: false, error: { code: 'native-chief-report-refused', message: 'Native workflow refused this chief report' } });
    return;
  }
  await send({ ...reply, ok: true, value });
}

export function createHostChannel(lines, send) {
  const pending = new Map();
  const commands = [];
  let sequence = 0;
  let ended = false;
  let failure;
  let wake;

  function close(error) {
    if (ended) return;
    ended = true;
    failure = error;
    for (const operation of pending.values()) operation.reject(error ?? new Error('Durable host disconnected'));
    pending.clear();
    wake?.();
  }

  const finished = (async () => {
    try {
      for await (const line of lines) {
        const frame = JSON.parse(line);
        if (frame.type === 'operationResult') {
          const operation = pending.get(frame.operationId);
          if (!operation) continue;
          pending.delete(frame.operationId);
          if (frame.ok === true) operation.resolve(frame.value);
          else if (frame.ok === false && typeof frame.error?.message === 'string') {
            operation.reject(Object.assign(new Error(frame.error.message), { code: frame.error.code, issues: frame.error.issues }));
          } else operation.reject(new Error('Invalid durable operation receipt'));
        } else {
          commands.push(frame);
          wake?.();
        }
      }
      close();
    } catch (error) {
      close(error);
    }
  })();

  return {
    finished,
    async operation(conversationId, operation, signal) {
      if (ended) throw failure ?? new Error('Durable host disconnected');
      signal?.throwIfAborted();
      const operationId = `operation-${++sequence}`;
      let rejectPending;
      const response = new Promise((resolve, reject) => {
        rejectPending = reject;
        pending.set(operationId, { resolve, reject });
      });
      const abort = () => {
        pending.delete(operationId);
        rejectPending(signal.reason ?? new Error('Operation cancelled'));
      };
      signal?.addEventListener('abort', abort, { once: true });
      // Observe rejection before writing: the pipe can fail or cancellation can arrive during write.
      response.catch(() => {});
      try {
        await send({ type: 'operation', operationId, conversationId, operation });
        return await response;
      } finally {
        pending.delete(operationId);
        signal?.removeEventListener('abort', abort);
      }
    },
    async *commands() {
      for (;;) {
        if (failure) throw failure;
        if (commands.length) {
          yield commands.shift();
          continue;
        }
        if (ended) return;
        await new Promise(resolve => { wake = resolve; });
        wake = undefined;
      }
    },
  };
}
