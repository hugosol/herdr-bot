const NATIVE_WORKFLOW_DOCUMENT = 'durable-workflow.state';

function confirmation({ id, tool, target, plan }, { calls }) {
  const view = { confirmationId: id, expiresAt: null, replaySafe: true };
  if (tool === 'chief_delegate') return { ...view, title: plan.title, message: plan.message,
    ...(plan.kind === 'map' ? { form: {
      ...(plan.inputs === undefined ? {} : { inputs: plan.inputs.filter(input => input.mode === 'text') }),
      ...(plan.parameters === undefined ? {} : { parameters: plan.parameters }),
    } } : {}) };
  const { callId, nodeId } = target.parent;
  const call = calls[callId];
  const node = call.nodes[nodeId];
  const outputPaths = new Map(node.outputs.map(({ id, path }) => [id, path]));
  const outputs = call.definition.nodes[nodeId].outputs.map(id => outputPaths.has(id) ? `${id}: ${outputPaths.get(id)}` : id);
  const lines = [`Map：${call.map} (${callId})`, `节点：${nodeId}`, `输出：${outputs.join('、') || '无'}`];
  const report = call.reports[node.latestReportIndex];
  if (report?.attemptId === node.attemptId && !report.canComplete && report.outputs.length) {
    lines.push(`进度报告中的文件（尚未交付）：${report.outputs.map(file => `${file.id}: ${file.path}`).join('、')}`);
  }
  return { ...view, title: '批准节点成果', message: lines.join('\n') };
}

function projectExecution({ kind, conversationId, agentId, pid }) {
  return { kind, ...(conversationId === undefined ? {} : { conversationId }),
    ...(agentId === undefined ? {} : { agentId }), ...(pid === undefined ? {} : { pid }) };
}

function projectCall(call, { calls, roles }) {
  return {
    callId: call.id, parentCallId: roles[call.conversationId]?.parent?.callId,
    mapTitle: call.map, conversationId: call.conversationId, status: call.status, outputs: call.outputs, bindings: call.bindings,
    nodes: Object.keys(call.definition.nodes).map(nodeId => {
      const frozenTitle = call.definition.nodes[nodeId].target?.title;
      const title = typeof frozenTitle === 'string' && frozenTitle.trim() ? frozenTitle : undefined;
      const node = call.nodes[nodeId];
      if (!node) return { nodeId, title, status: 'pending' };
      const latest = call.reports[node.latestReportIndex];
      const report = latest?.attemptId === node.attemptId ? latest : undefined;
      // Only scripts send a single terminal receipt. Other reports can describe progress.
      const status = node.decision === 'completed' ? 'completed' : report?.canComplete ? 'succeeded'
        : node.execution.kind === 'script' && report?.canComplete === false ? 'failed'
        : node.execution.kind === 'native' && calls[node.execution.childCallId]?.status === 'active' ? 'waiting-child' : 'launched';
      return {
        nodeId, title, status, attemptId: node.attemptId, approved: node.approved, execution: projectExecution(node.execution),
        collected: node.collected, files: node.files, outputs: node.outputs, latestReportBody: report?.body,
      };
    }),
  };
}

export function projectConversationPhase(live) {
  if (!live) return 'idle';
  const run = live.run;
  if (!run) return live.runFailure ? 'failed' : 'idle';
  if (run.afterRun) return 'after-run';
  if (live.generation && !live.generation.retry) return 'generating';
  if (live.tools?.some(slot => slot.status === 'running' || slot.status === 'pending')) return 'tools';
  return 'waiting';
}

export function observeNativeWorkflow(harness, workflow, encode, write, options = {}) {
  let dirty = false;
  let running = false;
  let stopped = false;
  let previous;
  const pendingTasks = new Set();
  const { liveDoc, context, rootConversationId } = options;
  const phaseKind = liveDoc?.definition?.kind;
  const loaded = new Set(rootConversationId === undefined ? [] : [rootConversationId]);
  const dirtyPhases = new Set();
  let phases = new Map();
  async function projectPhases(snapshot) {
    const ids = new Set(loaded);
    for (const call of Object.values(snapshot.calls)) {
      if (call.conversationId !== undefined) ids.add(call.conversationId);
    }
    loaded.clear();
    for (const id of ids) loaded.add(id);
    const refresh = new Set(dirtyPhases);
    dirtyPhases.clear();
    const next = new Map();
    for (const id of [...ids].sort((left, right) => left - right)) {
      if (!refresh.has(id) && phases.has(id)) { next.set(id, phases.get(id)); continue; }
      next.set(id, projectConversationPhase(await harness.snapshot(liveDoc, id, context)));
    }
    phases = next;
    return [...phases].map(([conversationId, phase]) => ({ conversationId, phase }));
  }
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
          const projectedPhases = phaseKind === undefined || context === undefined ? undefined : await projectPhases(snapshot);
          if (dirty || stopped) continue;
          const next = encode({
            type: 'nativeProjection',
            calls: Object.values(snapshot.calls).map(call => projectCall(call, snapshot)),
            confirmations: pending.filter(({ taskId }) => pendingTasks.has(taskId)).map(item => confirmation(item, snapshot)),
            ...(projectedPhases === undefined ? {} : { phases: projectedPhases }),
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
      let liveChanged = false;
      for (const change of changes) {
        if (change.type === 'document') {
          if (change.record.kind === NATIVE_WORKFLOW_DOCUMENT) return schedule();
          if (change.record.kind === phaseKind && change.conversationId !== undefined && loaded.has(change.conversationId)) {
            dirtyPhases.add(change.conversationId);
            liveChanged = true;
          }
        } else if (change.type === 'task' && pendingTasks.has(change.value.id)) return schedule();
      }
      if (liveChanged) schedule();
    },
    end() { stopped = true; },
  });
  schedule();
  return () => { stopped = true; observation.detach(); };
}
