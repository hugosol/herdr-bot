const NATIVE_WORKFLOW_DOCUMENT = 'durable-workflow.state';

function confirmation({ id, tool, target, plan }, { calls }) {
  const view = { confirmationId: id, expiresAt: null, replaySafe: true };
  if (tool === 'chief_delegate') return { ...view, title: plan.title, message: plan.message,
    ...(plan.kind === 'map' ? { form: {
      ...(plan.inputs === undefined ? {} : { inputs: plan.inputs }),
      ...(plan.parameters === undefined ? {} : { parameters: plan.parameters }),
    } } : {}) };
  const { callId, nodeId } = target.parent;
  const call = calls[callId];
  const outputPaths = new Map(call.nodes[nodeId].outputs.map(({ id, path }) => [id, path]));
  const outputs = call.definition.nodes[nodeId].outputs.map(id => outputPaths.has(id) ? `${id}: ${outputPaths.get(id)}` : id);
  return {
    ...view, title: '批准节点成果',
    message: [`Map：${call.map} (${callId})`, `节点：${nodeId}`, `输出：${outputs.join('、') || '无'}`].join('\n'),
  };
}

function projectExecution({ kind, conversationId, chatId, pid }) {
  return { kind, ...(conversationId === undefined ? {} : { conversationId }),
    ...(chatId === undefined ? {} : { chatId }), ...(pid === undefined ? {} : { pid }) };
}

function projectCall(call, { calls, roles }) {
  return {
    callId: call.id, parentCallId: roles[call.conversationId]?.parent?.callId,
    mapTitle: call.map, conversationId: call.conversationId, status: call.status, outputs: call.outputs,
    nodes: Object.keys(call.definition.nodes).map(nodeId => {
      const node = call.nodes[nodeId];
      if (!node) return { nodeId, status: 'pending' };
      const report = call.reports[node.latestReportIndex];
      const status = node.decision === 'completed' ? 'completed' : report?.canComplete ? 'succeeded'
        : node.execution.kind === 'native' && calls[node.execution.childCallId]?.status === 'active' ? 'waiting-child' : 'launched';
      return {
        nodeId, status, attemptId: node.attemptId, approved: node.approved, execution: projectExecution(node.execution),
        collected: node.collected, outputs: node.outputs, latestReportBody: report?.body,
      };
    }),
  };
}

export function observeNativeWorkflow(harness, workflow, encode, write) {
  let dirty = false;
  let running = false;
  let stopped = false;
  let previous;
  const pendingTasks = new Set();
  function schedule() {
    dirty = true;
    if (running || stopped) return;
    running = true;
    queueMicrotask(async () => {
      try {
        while (dirty && !stopped) {
          dirty = false;
          const snapshot = await workflow.snapshot();
          pendingTasks.clear();
          for (const approval of Object.values(snapshot.approvals)) {
            if (approval.status === 'pending') pendingTasks.add(approval.taskId);
          }
          const pending = pendingTasks.size ? await workflow.pendingApprovals() : [];
          if (dirty || stopped) continue;
          const next = encode({
            type: 'nativeProjection',
            calls: Object.values(snapshot.calls).map(call => projectCall(call, snapshot)),
            confirmations: pending.filter(({ taskId }) => pendingTasks.has(taskId)).map(item => confirmation(item, snapshot)),
          });
          if (next !== previous) {
            previous = next;
            await write(next);
          }
        }
      } catch {
        if (!stopped) await write(encode({ type: 'error', code: 'observation-failed' })).catch(() => {});
      } finally {
        running = false;
      }
    });
  }
  const observation = harness.observeCommits({
    advance({ changes }) {
      if (changes.some(change => (change.type === 'document' && change.record.kind === NATIVE_WORKFLOW_DOCUMENT)
        || (change.type === 'task' && pendingTasks.has(change.value.id)))) schedule();
    },
    end() { stopped = true; },
  });
  schedule();
  return () => { stopped = true; observation.detach(); };
}
