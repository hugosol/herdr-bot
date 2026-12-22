const DETAIL_LIMIT = 8000;
const ERROR_LIMIT = 2000;
const SUMMARY_LIMIT = 500;

function prefix(text, limit) {
  if (text.length <= limit) return text;
  const last = text.charCodeAt(limit - 1);
  return text.slice(0, last >= 0xd800 && last <= 0xdbff ? limit - 1 : limit);
}

function bounded(value, limit) {
  if (typeof value === 'string') return [prefix(value, limit), value.length > limit];

  let text = '';
  let truncated = false;
  function append(chunk) {
    const remaining = limit - text.length;
    truncated = chunk.length > remaining;
    text += prefix(chunk, remaining);
  }
  function jsonString(value) {
    // JSON escaping can only grow a string. Encode no more than can fit.
    const remaining = limit - text.length;
    if (value.length <= remaining) {
      append(JSON.stringify(value));
    } else {
      append(JSON.stringify(prefix(value, remaining)).slice(0, -1));
      truncated = true;
    }
  }
  function visit(value) {
    if (typeof value === 'string') {
      jsonString(value);
    } else if (Array.isArray(value)) {
      append('[');
      for (let i = 0; !truncated && i < value.length; i++) {
        if (i > 0) append(',');
        if (!truncated) visit(value[i]);
      }
      if (!truncated) append(']');
    } else if (value !== null && typeof value === 'object') {
      append('{');
      let first = true;
      for (const key in value) {
        if (truncated) break;
        if (!Object.hasOwn(value, key) || value[key] === undefined) continue;
        if (!first) append(',');
        first = false;
        if (!truncated) jsonString(key);
        if (!truncated) append(':');
        if (!truncated) visit(value[key]);
      }
      if (!truncated) append('}');
    } else {
      append(JSON.stringify(value));
    }
  }
  visit(value);
  return [text, truncated];
}

function messageText(content) {
  if (typeof content === 'string') return content;
  let text = '';
  for (const part of content ?? []) if (part.type === 'text') text += part.text;
  return text;
}

function line(value) {
  if (typeof value !== 'string') return undefined;
  const short = value.length > SUMMARY_LIMIT ? prefix(value, SUMMARY_LIMIT - 1) + '…' : value;
  return short.replace(/[\r\n\u2028\u2029]+[ \t]*/g, ' ').trim();
}

const definitionKinds = { bots: 'Bot', maps: 'Map', tasks: 'Task', zones: '位置' };
const targetKinds = { map: 'Map', task: 'Task', agent: 'Agent', script: '脚本' };
const dispatchStatuses = { accepted: '已接纳', launched: '已启动', succeeded: '执行成功', failed: '派发失败', unknown: '派发结果未确认' };
const notificationStatuses = { submitted: '投递已提交', failed: '投递失败', uncertain: '投递未确认', 'not-attempted': '未投递' };

function join(...parts) {
  return line(parts.map(line).filter(Boolean).join(' · '));
}

function label(labels, key) {
  if (typeof key === 'string' && Object.hasOwn(labels, key)) return labels[key];
}

function summarize(name, args) {
  switch (name) {
    case 'chief_definitions': return join('查询', label(definitionKinds, args.kind) ?? args.kind, args.id);
    case 'chief_delegate': return join('Bot', args.botId, args.zoneId);
    case 'run': {
      const nodes = Array.isArray(args.nodes) ? args.nodes : [];
      const nodeLabels = nodes.slice(0, 4).map(line).filter(Boolean).join(', ');
      return join(args.action, args.nodeId ?? nodeLabels, nodes.length > 4 ? `共 ${nodes.length} 个节点` : undefined);
    }
    case 'chief_report': return join('向 chief 提交报告', args.body?.result);
    case 'chief_resend_report': return join('向 chief 重发报告', args.id);
    case 'chief_read_report': return join('读取报告', args.id);
    case 'read': case 'write': case 'edit': return line(args.path);
    case 'bash': return line(args.command);
  }
}

function reportDisposition(result) {
  if (result.saved === true) return '已保存';
  if (result.saved === false) return '未保存';
}

function businessResult(tool, text) {
  switch (tool.name) {
    case 'chief_delegate': case 'run': case 'chief_report': case 'chief_resend_report': case 'chief_read_report':
      break;
    default: return tool.summary;
  }
  if (typeof text !== 'string' || text.length > DETAIL_LIMIT) return tool.summary;
  let result;
  try { result = JSON.parse(text); } catch { return tool.summary; }
  if (!result || typeof result !== 'object') return tool.summary;

  if (result.code === 'confirmation-refused' || result.code === 'action-refused' || result.approved === false) {
    return join(tool.summary, '已拒绝');
  }
  if (result.uncertain === true || result.code === 'launch-unknown' || result.code === 'report-result-uncertain' || result.code === 'workflow-unavailable') {
    return join(tool.summary, '结果未确认');
  }

  switch (tool.name) {
    case 'chief_delegate': {
      const type = result.targetKind ?? (typeof result.callId === 'string' ? 'map' : undefined);
      return join(tool.summary, label(targetKinds, type), label(dispatchStatuses, result.status));
    }
    case 'run': return join(tool.summary, result.mapTitle);
    case 'chief_report': case 'chief_resend_report': return join(tool.summary, tool.name === 'chief_report' ? result.report?.id : undefined,
      reportDisposition(result), label(notificationStatuses, result.notification?.status));
    case 'chief_read_report': {
      const report = result.report ?? result;
      return join(tool.summary, report.body?.result, report.body?.summary);
    }
  }
}

// The chief delegation receipt is the only structural target the tree needs.
// Stored tool results are immutable. Earlier native transcripts contain id/chatId.
function delegationTarget(tool, message, args) {
  if (tool.name !== 'chief_delegate' || message.isError === true) return undefined;
  const { content } = message;
  const text = typeof content === 'string' ? content : content?.[0]?.type === 'text' ? content[0].text : undefined;
  if (typeof text !== 'string' || text.length > DETAIL_LIMIT) return undefined;
  let result;
  try { result = JSON.parse(text); } catch { return undefined; }
  if (!result || typeof result !== 'object' || typeof result.code === 'string') return undefined;
  const kind = result.targetKind;
  if (kind === 'map' || (kind === undefined && typeof result.callId === 'string')) {
    return { kind: 'map', ...(typeof result.callId === 'string' ? { callId: result.callId } : {}) };
  }
  const recorded = typeof result.id === 'string' && result.launchId === undefined;
  if (kind === 'task' || (kind === undefined && typeof result.stage === 'string' && (typeof result.launchId === 'string' || recorded))) {
    const agentId = recorded ? result.chatId : result.agentId;
    return {
      kind: 'task',
      ...(typeof args?.botId === 'string' ? { botId: args.botId } : {}),
      ...(typeof result.taskId === 'string' ? { taskId: result.taskId } : {}),
      ...(typeof agentId === 'string' ? { agentId } : {}),
    };
  }
  return undefined;
}

function projectCall(conversationId, entryId, call) {
  const { id: callId, name, arguments: args } = call;
  const tool = { conversationId, entryId, callId, name, status: 'pending', summary: summarize(name, args ?? {}) ?? line(name) };
  if (args === undefined) return tool;
  const [argumentsText, argumentsTruncated] = bounded(args, DETAIL_LIMIT);
  tool.argumentsText = argumentsText;
  if (argumentsTruncated) tool.argumentsTruncated = true;
  if (name === 'bash') {
    if (typeof args?.command === 'string') tool.command = prefix(args.command, DETAIL_LIMIT);
    if (Number.isFinite(args?.timeout)) tool.timeout = args.timeout;
  } else if (name === 'read' || name === 'write' || name === 'edit') {
    if (typeof args?.path === 'string') tool.path = prefix(args.path, DETAIL_LIMIT);
    if (name === 'read') {
      if (Number.isFinite(args?.offset)) tool.offset = args.offset;
      if (Number.isFinite(args?.limit)) tool.limit = args.limit;
    }
  }
  return tool;
}

function dispatchAttempt(tool, args, taskId) {
  if (tool.name === 'run' && args?.action === 'dispatch' && Number.isSafeInteger(taskId) && taskId > 0) {
    return { attemptId: `dispatch:${taskId}` };
  }
}

function projectResult(tool, message, args, dispatch) {
  const { content, details, isError } = message;
  const firstText = typeof content === 'string' ? content : content?.[0]?.type === 'text' ? content[0].text : undefined;
  const projected = { ...tool, status: 'done', isError, summary: businessResult(tool, firstText) };
  const target = delegationTarget(tool, message, args);
  if (target) projected.target = target;
  if (dispatch && tool.name === 'run' && args?.action === 'dispatch' && !isError && typeof firstText === 'string' && firstText.length <= DETAIL_LIMIT) {
    // A script PID receipt identifies this dispatch, not the node's latest execution.
    let result;
    try { result = JSON.parse(firstText); } catch {}
    if (typeof result?.attemptId === 'string' && result.attemptId.length > 0 && result.attemptId.length <= 128) {
      if (Number.isSafeInteger(result.pid) && result.pid > 0) projected.dispatchAttempt = { attemptId: result.attemptId, script: true };
      else if (typeof result.agentId === 'string' || typeof result.chatId === 'string' || Number.isSafeInteger(result.conversationId)) delete projected.dispatchAttempt;
    }
  }
  const payload = details === undefined
    ? (typeof content === 'string' || content?.length === 1 ? firstText ?? content : content)
    : { content, details };
  if (payload !== undefined) {
    const [text, truncated] = bounded(payload, isError ? ERROR_LIMIT : DETAIL_LIMIT);
    if (isError) {
      projected.errorText = text;
      if (truncated) projected.errorTruncated = true;
    } else {
      projected.resultText = text;
      if (truncated) projected.resultTruncated = true;
    }
  }
  return projected;
}

export function toolTranscript(conversationId, { native = false, taskIds } = {}) {
  let lastEntry = 0;
  const round = new Map();
  const roundArgs = new Map();
  const key = tool => `${tool.entryId}:${tool.callId}`;
  return (entries, live) => {
    const messages = [];
    const changedTools = new Map();
    for (const entry of entries) {
      if (entry.id <= lastEntry) continue;
      lastEntry = entry.id;
      if (entry.kind === 'pi.assistant') { round.clear(); roundArgs.clear(); }
      if (entry.kind === 'pi.tool-result') {
        for (const message of entry.model ?? []) {
          let tool = round.get(message.toolCallId);
          if (!tool) continue;
          const args = roundArgs.get(message.toolCallId);
          if (native && !tool.dispatchAttempt) {
            const slot = live?.tools?.find(slot => slot.entry === entry.id && slot.callId === tool.callId);
            const attempt = dispatchAttempt(tool, args, slot?.taskId);
            if (attempt) tool = { ...tool, dispatchAttempt: attempt };
          }
          round.delete(message.toolCallId);
          changedTools.set(key(tool), projectResult(tool, message, args, native));
          roundArgs.delete(message.toolCallId);
        }
        continue;
      }
      if (entry.kind !== 'pi.user' && entry.kind !== 'pi.assistant') continue;
      for (const message of entry.model ?? []) {
        if (message.role === 'assistant') {
          for (const part of message.content) {
            if (part.type !== 'toolCall') continue;
            const tool = projectCall(conversationId, entry.id, part);
            if (taskIds) {
              const attempt = dispatchAttempt(tool, part.arguments, taskIds.get(key(tool)));
              if (attempt) tool.dispatchAttempt = attempt;
            }
            round.set(tool.callId, tool);
            roundArgs.set(tool.callId, part.arguments);
            changedTools.set(key(tool), tool);
          }
        }
        if (message.role !== 'user' && message.role !== 'assistant') continue;
        if (message.stopReason === 'error' || message.stopReason === 'aborted') continue;
        const text = messageText(message.content);
        if (!text) continue;
        const projected = { entryId: entry.id, role: message.role, text };
        const { timestamp } = message;
        // Keep only Unix milliseconds in the range supported by Date.
        if (Number.isInteger(timestamp) && timestamp >= 0 && timestamp <= 8_640_000_000_000_000) projected.timestamp = timestamp;
        messages.push(projected);
      }
    }
    for (const slot of live?.tools ?? []) {
      const tool = round.get(slot.callId);
      if (!tool) continue;
      const attempt = native && !tool.dispatchAttempt ? dispatchAttempt(tool, roundArgs.get(tool.callId), slot.taskId) : undefined;
      if (tool.status !== slot.status || attempt) {
        const updated = { ...tool, status: slot.status, ...(attempt && { dispatchAttempt: attempt }) };
        round.set(slot.callId, updated);
        changedTools.set(key(tool), updated);
      }
    }
    return { messages, tools: [...changedTools.values()] };
  };
}
