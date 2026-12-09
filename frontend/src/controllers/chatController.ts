/**
 * Chat controller：拥有创建、历史、备忘与恢复请求；页面保留状态、竞态和展示。
 * 页面与接口同源，请求地址直接使用相对路径。
 *
 * 后端预览提供 Task 命名规则与真实上下文，页面本地预览本次规则编辑，创建时由后端再次校验名称。
 * 创建请求返回后端拥有的生命周期，页面只轮询同一次创建，不把“请求已发出”或“启动已排队”当成成功。
 */

import type { TaskSelection } from './taskController'

export type ChatCreationStage = 'starting' | 'initializing' | 'submitting' | 'retrying' | 'succeeded' | 'failed'
export type ChatFailureStage = 'workspace' | 'tab' | 'start' | 'submit'
export type AgentStartOutcome = 'started' | 'not_started' | 'unknown'

export type ChatPreview = {
  chatNo: string
  name: string
  zone: string
  taskId: string
  agent: string
  chatNameRule: string
  taskName: string
  zoneName: string
}

export type ChatCreationFailure = {
  stage: ChatFailureStage
  code: string
  message: string
}

type ChatWorkspace = {
  id: string
  label: string
  kind: 'Space' | 'Workspace'
  degradation?: { reason: string; strategy: string }
}

export type ChatCreation = {
  id: string
  chatId?: string
  name: string
  zone: string
  taskId: string
  stage: ChatCreationStage
  workspace?: ChatWorkspace
  tabId?: string
  paneId?: string
  agentName?: string
  agentStartOutcome?: AgentStartOutcome
  inputSubmitted: boolean
  inputOutcome?: 'not-submitted' | 'unknown'
  retryReason?: string
  failure?: ChatCreationFailure
}

/**
 * 一次 Chat 请求在页面一侧的可能归宿。
 *
 * - `ok`：后端返回了可理解的响应。
 * - `rejected`：后端给出明确类别与说明。
 * - `unreachable`：没有得到可用响应；不能当成成功或失败。
 */
export type ChatResult<T> =
  | { kind: 'ok'; value: T }
  | { kind: 'rejected'; code: string; message: string }
  | { kind: 'unreachable' }

function isString(value: unknown): value is string {
  return typeof value === 'string'
}

function isPositiveInteger(value: unknown): value is number {
  return typeof value === 'number' && Number.isSafeInteger(value) && value > 0
}

function isNullableString(value: unknown): value is string | undefined {
  return value === undefined || typeof value === 'string'
}

function isPreview(value: unknown): value is ChatPreview {
  if (typeof value !== 'object' || value === null) return false
  const preview = value as Record<string, unknown>
  return (
    isString(preview.chatNo) && /^[0-9a-f]{6}$/.test(preview.chatNo) &&
    isString(preview.name) &&
    isString(preview.zone) &&
    isString(preview.taskId) &&
    isString(preview.agent) &&
    isString(preview.chatNameRule) &&
    isString(preview.taskName) &&
    isString(preview.zoneName)
  )
}

const STAGES: ChatCreationStage[] = ['starting', 'initializing', 'submitting', 'retrying', 'succeeded', 'failed']
const FAILURE_STAGES: ChatFailureStage[] = ['workspace', 'tab', 'start', 'submit']

function isWorkspace(value: unknown): value is ChatWorkspace {
  if (typeof value !== 'object' || value === null) return false
  const workspace = value as Record<string, unknown>
  const degradation = workspace.degradation
  return isString(workspace.id) && isString(workspace.label) &&
    (workspace.kind === 'Space' || workspace.kind === 'Workspace') &&
    (degradation === undefined || (
      typeof degradation === 'object' && degradation !== null &&
      'reason' in degradation && isString(degradation.reason) &&
      'strategy' in degradation && isString(degradation.strategy)
    ))
}

function isCreation(value: unknown): value is ChatCreation {
  if (typeof value !== 'object' || value === null) return false
  const creation = value as Record<string, unknown>
  const failure = creation.failure
  const failureShape =
    failure === undefined ||
    (typeof failure === 'object' &&
      failure !== null &&
      isString((failure as Record<string, unknown>).stage) &&
      FAILURE_STAGES.includes((failure as Record<string, unknown>).stage as ChatFailureStage) &&
      isString((failure as Record<string, unknown>).code) &&
      isString((failure as Record<string, unknown>).message))
  return (
    isString(creation.id) &&
    isNullableString(creation.chatId) &&
    isString(creation.name) &&
    isString(creation.zone) &&
    isString(creation.taskId) &&
    isString(creation.stage) &&
    STAGES.includes(creation.stage as ChatCreationStage) &&
    (creation.workspace === undefined || isWorkspace(creation.workspace)) &&
    isNullableString(creation.tabId) &&
    isNullableString(creation.paneId) &&
    isNullableString(creation.agentName) &&
    (creation.agentStartOutcome === undefined || creation.agentStartOutcome === 'started' || creation.agentStartOutcome === 'not_started' || creation.agentStartOutcome === 'unknown') &&
    typeof creation.inputSubmitted === 'boolean' &&
    (creation.inputOutcome === undefined || creation.inputOutcome === 'not-submitted' || creation.inputOutcome === 'unknown') &&
    (creation.stage !== 'retrying' || (creation.inputOutcome === 'not-submitted' && isString(creation.retryReason))) &&
    failureShape
  )
}

function isErrorBody(value: unknown): value is { code: string; message: string } {
  if (typeof value !== 'object' || value === null) return false
  const error = value as Record<string, unknown>
  return isString(error.code) && isString(error.message)
}

async function request<T>(
  input: RequestInfo | URL,
  init: RequestInit | undefined,
  valid: (value: unknown) => value is T,
): Promise<ChatResult<T>> {
  let response: Response
  try {
    response = await fetch(input, init)
  } catch {
    return { kind: 'unreachable' }
  }

  let body: unknown
  try {
    body = await response.json()
  } catch {
    return { kind: 'unreachable' }
  }

  if (response.ok && valid(body)) {
    return { kind: 'ok', value: body }
  }
  if (!response.ok && isErrorBody(body)) {
    return { kind: 'rejected', code: body.code, message: body.message }
  }
  return { kind: 'unreachable' }
}

function jsonInit(method: string, body: unknown): RequestInit {
  return {
    method,
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  }
}

/** zone 为稳定 ID；预览与创建结果中的 zone 仍为启动时解析的实际目录。读取预览不创建 Tab 或启动 agent。 */
export function previewChat(input: { zone: string; taskId: string } & Partial<Pick<TaskSelection, 'agent' | 'suite'>>): Promise<ChatResult<ChatPreview>> {
  return request('/api/chats/preview', jsonInit('POST', input), isPreview)
}

/** 接受一次创建；响应只表示后端已经接手，后续阶段由 `fetchChatCreation` 观察。 */
export function createChat(input: {
  zone: string
  taskId: string
  chatNo: string
  expectedName: string
  chatNameRule?: string
  input: string
  prompt?: string
  workspaceTarget?: 'default' | 'current'
  retro?: NativeRecordSelector
} & Partial<TaskSelection>): Promise<ChatResult<ChatCreation>> {
  return request('/api/chats', jsonInit('POST', input), isCreation)
}

export type DurableChat = {
  model: string
  thinking: string
  chatId: string
  runId: string
  name: string
  status: 'ready' | 'aborting' | 'releasing' | 'release-unconfirmed' | 'failed'
  conversationId: number
  initialInputFailure?: { code: string; message: string }
  failure?: { code: string; message: string; exitUnconfirmed?: boolean }
}

export async function launchDurableChat(input: {
  zoneId: string
  taskId: string
  purpose?: 'chief'
  chatNo: string
  expectedName: string
  chatNameRule: string
  model: string
  thinking: string
  prompt?: string
  input: string
}): Promise<ChatResult<DurableChat>> {
  try {
    const response = await fetch('/api/chats/pi-durable', jsonInit('POST', input))
    const body = await response.json()
    if (body?.status === 'ready' && typeof body.chatId === 'string' && typeof body.runId === 'string' &&
        typeof body.name === 'string' && Number.isSafeInteger(body.conversationId) && body.conversationId > 0 &&
        (response.status === 201 || (response.status === 502 && isErrorBody(body.initialInputFailure)))) {
      return { kind: 'ok', value: body }
    }
    if (!response.ok) {
      const error = body?.status === 'failed' ? body.failure : body
      if (isErrorBody(error)) return { kind: 'rejected', code: error.code, message: error.message }
    }
  } catch { /* An absent or malformed response cannot confirm initialization. */ }
  return { kind: 'unreachable' }
}

type DurableMessage = { entryId: number; role: 'user' | 'assistant'; text: string }

const DURABLE_STATUSES = ['ready', 'aborting', 'releasing', 'released', 'release-unconfirmed', 'failed'] as const

export type DurableTool = {
  conversationId: number
  entryId: number
  callId: string
  name: string
  status: 'pending' | 'running' | 'sleeping' | 'waiting' | 'done'
  isError?: boolean
  summary?: string
  argumentsText?: string
  argumentsTruncated?: boolean
  resultText?: string
  resultTruncated?: boolean
  errorText?: string
  errorTruncated?: boolean
  path?: string
  command?: string
  offset?: number
  limit?: number
  timeout?: number
  target?: DurableToolTarget
}

// A chief delegation receipt carries a structured target. Only the target
// shape is projected; the page never reads the child Chat.
export type DurableToolTarget = {
  kind: 'task' | 'map'
  botId?: string
  callId?: string
  taskId?: string
  chatId?: string
}

export type MapApprovalProperty = { type: 'string' | 'number' | 'integer' | 'boolean'; description?: string; minLength?: number }
export type MapApprovalSchema = { type: 'object'; properties?: Record<string, MapApprovalProperty>; required?: string[]; additionalProperties?: boolean }
export type MapApprovalInput = { id: string; required: boolean; schema?: MapApprovalSchema }
export type MapApprovalForm = { inputs?: MapApprovalInput[]; parameters?: Record<string, unknown> }

export type DurableConfirmation = {
  confirmationId: string
  title: string
  message: string
  form?: MapApprovalForm
} & ({ expiresAt: number; replaySafe?: never } | { expiresAt: null; replaySafe: true })

type WorkflowOutputs = { id: string; path: string }[]

export type DurableNodeExecution =
  | { kind: 'native'; conversationId: number }
  | { kind: 'external'; chatId?: string }
  | { kind: 'script'; pid?: number }
  | { kind: 'end'; chatId?: string }

export const DURABLE_PHASES = ['generating', 'tools', 'waiting', 'after-run', 'idle', 'failed'] as const
export type DurablePhase = typeof DURABLE_PHASES[number]
export type DurableConversationPhase = { conversationId: number; phase: DurablePhase }

export type DurableWorkflow = {
  calls: {
    callId: string
    parentCallId?: string
    mapTitle: string
    conversationId?: number
    status: 'active' | 'finished' | 'cancelled'
    outputs?: WorkflowOutputs
    nodes: {
      nodeId: string
      status: 'pending' | 'planning' | 'accepted' | 'launched' | 'succeeded' | 'failed' | 'unknown' | 'waiting-child' | 'completed'
      attemptId?: string
      execution?: DurableNodeExecution
      approved?: 'auto' | 'manual' | null
      collected?: boolean
      outputs?: WorkflowOutputs
      latestReportBody?: string
    }[]
  }[]
}

export type DurableSnapshot = {
  workflow?: DurableWorkflow
  phases?: DurableConversationPhase[]
  confirmations?: DurableConfirmation[]
  status: typeof DURABLE_STATUSES[number]
  conversationId?: number
  focusedConversationId?: number
  messages: DurableMessage[]
  tools?: DurableTool[]
  streamingText?: string
  working: boolean
  inputCompleted?: string
  abortCompleted?: boolean
  abortFailure?: { code: string; message: string }
  releaseFailure?: { code: string; message: string }
  inputFailure?: { requestId: string; code: string; message: string }
  failure?: DurableChat['failure']
}

const toolStatuses = { pending: true, running: true, sleeping: true, waiting: true, done: true }
const phaseNames = new Set<string>(DURABLE_PHASES)
const optionalToolNumber = (value: unknown) => value === undefined || (typeof value === 'number' && Number.isFinite(value))
const optionalToolFlag = (value: unknown) => value === undefined || typeof value === 'boolean'
const boundedToolText = (value: unknown, limit: number) => value === undefined || (isString(value) && value.length <= limit)

function isToolTarget(value: unknown): value is DurableToolTarget {
  if (!value || typeof value !== 'object') return false
  const target = value as Record<string, unknown>
  return (target.kind === 'task' || target.kind === 'map') &&
    isNullableString(target.botId) && isNullableString(target.callId) &&
    isNullableString(target.taskId) && isNullableString(target.chatId)
}

function isDurableTool(value: unknown): value is DurableTool {
  if (typeof value !== 'object' || value === null) return false
  const tool = value as Record<string, unknown>
  return Number.isSafeInteger(tool.conversationId) && Number.isSafeInteger(tool.entryId) && isString(tool.callId) &&
    isString(tool.name) && tool.name.length > 0 && isString(tool.status) && Object.hasOwn(toolStatuses, tool.status) &&
    isNullableString(tool.summary) && optionalToolFlag(tool.isError) &&
    boundedToolText(tool.argumentsText, 8000) && optionalToolFlag(tool.argumentsTruncated) &&
    boundedToolText(tool.resultText, 8000) && optionalToolFlag(tool.resultTruncated) &&
    boundedToolText(tool.errorText, 2000) && optionalToolFlag(tool.errorTruncated) &&
    isNullableString(tool.path) && isNullableString(tool.command) && optionalToolNumber(tool.offset) &&
    optionalToolNumber(tool.limit) && optionalToolNumber(tool.timeout) &&
    (tool.target === undefined || isToolTarget(tool.target))
}

function isTranscript(value: unknown): value is DurableTranscript {
  if (typeof value !== 'object' || value === null) return false
  const view = value as Record<string, unknown>
  return Array.isArray(view.messages) && view.messages.every(message => message && Number.isSafeInteger(message.entryId) &&
    (message.role === 'user' || message.role === 'assistant') && isString(message.text)) &&
    (view.tools === undefined || (Array.isArray(view.tools) && view.tools.every(isDurableTool)))
}

function isOptionalWorkflowOutputs(value: unknown): value is WorkflowOutputs | undefined {
  return value === undefined || (Array.isArray(value) && value.every(output => output && isString(output.id) && isString(output.path)))
}

function isConversationPhase(value: unknown): value is DurableConversationPhase {
  if (!value || typeof value !== 'object') return false
  const entry = value as Record<string, unknown>
  return isPositiveInteger(entry.conversationId) && typeof entry.phase === 'string' && phaseNames.has(entry.phase)
}

function isNodeExecution(value: unknown): value is DurableNodeExecution {
  if (!value || typeof value !== 'object' || !('kind' in value)) return false
  const execution = value as Record<string, unknown>
  if (execution.kind === 'native') return Number.isSafeInteger(execution.conversationId) && (execution.conversationId as number) > 0
  if (execution.kind === 'external' || execution.kind === 'end') return execution.chatId === undefined || isString(execution.chatId)
  if (execution.kind === 'script') return execution.pid === undefined || (Number.isSafeInteger(execution.pid) && (execution.pid as number) > 0)
  return false
}

function isDurableWorkflow(value: unknown): value is DurableWorkflow {
  if (!value || typeof value !== 'object' || !('calls' in value) || !Array.isArray(value.calls)) return false
  const nodeStatuses = ['pending', 'planning', 'accepted', 'launched', 'succeeded', 'failed', 'unknown', 'waiting-child', 'completed']
  return value.calls.every(call => call && isString(call.callId) && isString(call.mapTitle) &&
    isNullableString(call.parentCallId) && ['active', 'finished', 'cancelled'].includes(call.status) &&
    (call.conversationId === undefined || (Number.isSafeInteger(call.conversationId) && call.conversationId > 0)) &&
    isOptionalWorkflowOutputs(call.outputs) && Array.isArray(call.nodes) && call.nodes.every((node: Record<string, unknown>) => node &&
      isString(node.nodeId) && isString(node.status) && nodeStatuses.includes(node.status) && isNullableString(node.attemptId) &&
      (node.execution === undefined || isNodeExecution(node.execution)) &&
      (node.approved == null || node.approved === 'auto' || node.approved === 'manual') &&
      (node.collected === undefined || typeof node.collected === 'boolean') && isOptionalWorkflowOutputs(node.outputs) &&
      (node.latestReportBody === undefined || isString(node.latestReportBody))))
}

function isDurableConfirmation(value: unknown): value is DurableConfirmation {
  if (!value || typeof value !== 'object') return false
  const item = value as Record<string, unknown>
  return isString(item.confirmationId) && item.confirmationId.length > 0 && isString(item.title) && isString(item.message) &&
    (item.replaySafe === true ? item.expiresAt === null : item.replaySafe === undefined &&
      typeof item.expiresAt === 'number' && Number.isFinite(item.expiresAt))
}

function isDurableSnapshot(value: unknown): value is DurableSnapshot & Pick<DurableChat, 'chatId' | 'runId'> {
  if (typeof value !== 'object' || value === null) return false
  const view = value as Record<string, unknown>
  return isString(view.chatId) && isString(view.runId) && DURABLE_STATUSES.some(status => view.status === status) &&
    (view.conversationId === undefined || isPositiveInteger(view.conversationId)) &&
    (view.focusedConversationId === undefined || isPositiveInteger(view.focusedConversationId)) &&
    typeof view.working === 'boolean' && isNullableString(view.streamingText) && isNullableString(view.inputCompleted) &&
    (view.inputFailure === undefined || (isErrorBody(view.inputFailure) &&
      'requestId' in view.inputFailure && isString(view.inputFailure.requestId))) &&
    (view.abortCompleted === undefined || typeof view.abortCompleted === 'boolean') &&
    (view.abortFailure === undefined || isErrorBody(view.abortFailure)) &&
    (view.releaseFailure === undefined || isErrorBody(view.releaseFailure)) &&
    (view.failure === undefined || isErrorBody(view.failure)) &&
    (view.workflow === undefined || isDurableWorkflow(view.workflow)) &&
    (view.phases === undefined || (Array.isArray(view.phases) && view.phases.every(isConversationPhase))) &&
    (view.confirmations === undefined || (Array.isArray(view.confirmations) && view.confirmations.every(isDurableConfirmation))) && isTranscript(view)
}

const durableBase = '/api/chats/pi-durable'
const durableChatUrl = (chatId: string) => durableBase + '/' + encodeURIComponent(chatId)
const durableHistoryUrl = durableBase + '/history'

export type DurableHistoryItem = {
  zoneId: string
  chatId: string
  name: string
  conversationId: number
  status: DurableSnapshot['status'] | 'starting' | 'occupied'
}

export type DurableTranscript = Pick<DurableSnapshot, 'messages' | 'tools'>
export type DurableHistoryTranscript = DurableHistoryItem & DurableTranscript & { transcriptConversationId?: number }

function isHistoryItem(value: unknown): value is Omit<DurableHistoryItem, 'zoneId'> {
  if (!value || typeof value !== 'object') return false
  const item = value as Record<string, unknown>
  return isString(item.chatId) && isString(item.name) && typeof item.conversationId === 'number' &&
    Number.isSafeInteger(item.conversationId) && item.conversationId > 0 &&
    (item.status === 'starting' || item.status === 'occupied' || DURABLE_STATUSES.some(status => item.status === status))
}

export function fetchActiveDurableChats() {
  return request(durableBase, { cache: 'no-store' }, (value): value is { chats: DurableChat[] } => {
    return Boolean(value && typeof value === 'object' && 'chats' in value && Array.isArray(value.chats) &&
      value.chats.every(chat => isHistoryItem(chat) && 'runId' in chat && isString(chat.runId) &&
        (chat.status === 'ready' || chat.status === 'aborting' || chat.status === 'releasing' ||
          chat.status === 'release-unconfirmed' || chat.status === 'failed')))
  })
}

export function fetchDurableHistory() {
  return request(durableHistoryUrl, undefined, (value): value is { chats: DurableHistoryItem[] } => {
    return Boolean(value && typeof value === 'object' && 'chats' in value && Array.isArray(value.chats) && value.chats.every(chat => isHistoryItem(chat) && 'zoneId' in chat && isString(chat.zoneId)))
  })
}

export function fetchDurableTranscript(chatId: string, conversationId?: number) {
  const query = conversationId === undefined ? '' : '?conversationId=' + conversationId
  return request(durableHistoryUrl + '/' + encodeURIComponent(chatId) + query, { cache: 'no-store' }, (value): value is DurableHistoryTranscript => {
    if (!isHistoryItem(value) || !('zoneId' in value) || !isString(value.zoneId) || value.chatId !== chatId) return false
    const transcriptConversationId = (value as Record<string, unknown>).transcriptConversationId
    return (transcriptConversationId === undefined || isPositiveInteger(transcriptConversationId)) &&
      (conversationId === undefined || transcriptConversationId === conversationId) && isTranscript(value)
  })
}

export async function resumeDurableChat(chatId: string): Promise<ChatResult<DurableChat>> {
  try {
    const response = await fetch(durableChatUrl(chatId) + '/resume', { method: 'POST' })
    const body = await response.json()
    if (isHistoryItem(body) && body.chatId === chatId && 'runId' in body && isString(body.runId)) {
      if ((response.status === 200 || response.status === 201) && (body.status === 'ready' || body.status === 'aborting')) {
        return { kind: 'ok', value: body as DurableChat }
      }
      // The native startup was not confirmed, and Windows hasn't confirmed
      // exit either. Keep this run visible so the user can release it.
      if (response.status === 502 && body.status === 'failed' && 'failure' in body && isErrorBody(body.failure) &&
          'exitUnconfirmed' in body.failure && body.failure.exitUnconfirmed === true) {
        return { kind: 'ok', value: body as DurableChat }
      }
    }
    if (!response.ok) {
      const error = body?.status === 'failed' ? body.failure : body
      if (isErrorBody(error)) return { kind: 'rejected', code: error.code, message: error.message }
    }
  } catch { /* An absent or malformed response cannot confirm Resume. */ }
  return { kind: 'unreachable' }
}

const DURABLE_INPUT_REJECTIONS = new Set(['durable-chat-not-found', 'durable-run-not-ready', 'invalid-durable-input',
  'durable-input-rejected', 'durable-input-unknown'])

export async function sendDurableInput(chat: Pick<DurableChat, 'chatId' | 'runId'>, requestId: string, text: string,
  conversationId?: number): Promise<ChatResult<{ submissionId: number }>> {
  const result = await request(durableChatUrl(chat.chatId) + '/input',
    jsonInit('POST', { runId: chat.runId, requestId, text, ...(conversationId === undefined ? {} : { conversationId }) }),
    (value): value is { submissionId: number } => {
      if (typeof value !== 'object' || value === null) return false
      const receipt = value as Record<string, unknown>
      return receipt.chatId === chat.chatId && receipt.runId === chat.runId && receipt.requestId === requestId &&
        typeof receipt.submissionId === 'number' && Number.isSafeInteger(receipt.submissionId) && receipt.submissionId > 0
    })
  return result.kind === 'rejected' && !DURABLE_INPUT_REJECTIONS.has(result.code) ? { kind: 'unreachable' } : result
}

const DURABLE_FOCUS_REJECTIONS = new Set([
  'durable-chat-not-found', 'durable-run-mismatch', 'durable-run-not-ready', 'durable-focus-unknown',
  'durable-focus-unavailable', 'durable-focus-unconfirmed', 'invalid-durable-focus',
])

export async function focusDurableConversation(chat: Pick<DurableChat, 'chatId' | 'runId'>, conversationId: number): Promise<ChatResult<{ conversationId: number }>> {
  const result = await request(durableChatUrl(chat.chatId) + '/focus', jsonInit('POST', { runId: chat.runId, conversationId }),
    (value): value is { conversationId: number } => {
      if (typeof value !== 'object' || value === null) return false
      const receipt = value as Record<string, unknown>
      return receipt.chatId === chat.chatId && receipt.runId === chat.runId && receipt.conversationId === conversationId
    })
  return result.kind === 'rejected' && !DURABLE_FOCUS_REJECTIONS.has(result.code) ? { kind: 'unreachable' } : result
}

export function confirmDurableOperation(chat: Pick<DurableChat, 'chatId' | 'runId'>, confirmationId: string, approved: boolean, parameters?: Record<string, unknown>) {
  return request(durableChatUrl(chat.chatId) + '/confirm', jsonInit('POST', {
    runId: chat.runId, confirmationId, approved, ...(parameters === undefined ? {} : { parameters }),
  }),
    (value): value is { confirmationId: string; approved: boolean } => {
      if (!value || typeof value !== 'object') return false
      const receipt = value as Record<string, unknown>
      return receipt.chatId === chat.chatId && receipt.runId === chat.runId &&
        receipt.confirmationId === confirmationId && receipt.approved === approved
    })
}

export function operateDurableChat(chat: Pick<DurableChat, 'chatId' | 'runId'>, operation: 'abort' | 'release') {
  const outcome = operation === 'abort' ? 'aborted' : 'released'
  return request(durableChatUrl(chat.chatId) + '/' + operation, jsonInit('POST', { runId: chat.runId }),
    (value): value is { outcome: typeof outcome } => {
      if (typeof value !== 'object' || value === null) return false
      const receipt = value as Record<string, unknown>
      return receipt.chatId === chat.chatId && receipt.runId === chat.runId && receipt.outcome === outcome
    })
}

export function observeDurableChats(chats: readonly DurableChat[], receive: (runId: string, snapshot: DurableSnapshot) => void, reconnect: () => void) {
  const expectedRuns = new Map(chats.map(chat => [chat.chatId, chat.runId]))
  const query = new URLSearchParams({ ids: [...expectedRuns.keys()].join(',') })
  const source = new EventSource(durableBase + '/events?' + query)
  // EventSource fires open both on the initial connection and after reconnecting.
  source.addEventListener('open', reconnect)
  source.addEventListener('snapshot', event => {
    let value: unknown
    try { value = JSON.parse(event.data) } catch { return }
    if (isDurableSnapshot(value) && expectedRuns.get(value.chatId) === value.runId) receive(value.runId, value)
  })
  return () => source.close()
}

/** 读取同一次创建当前阶段；成功只在后端确认就绪与提交之后出现。 */
export function fetchChatCreation(id: string): Promise<ChatResult<ChatCreation>> {
  return request(`/api/chats/${encodeURIComponent(id)}`, undefined, isCreation)
}

export type NativeRecordSelector = { chatId: string; sessionId: string; agentType: 'omp' | 'pi' }

export type NativeSessionRecord = {
  sessionId: string
  agentType: string
  cwd: string | null
  sessionName: string | null
  launchTitle?: string
  firstRecordedAt: number
  sessionFile?: string
  sourceTaskId?: string
  launchOptions?: HistoryLaunchOptions
  originalWorkspaceId?: string
  originalWorkspaceName?: string
}

export type HistoryLaunchOptions = {
  agent?: TaskSelection['agent'] | null
  suite?: string | null
  trigger?: {
    model?: TaskSelection['model'] | null
    thinking?: TaskSelection['thinking'] | null
    skill?: TaskSelection['skill']
    prompt?: string | null
  } | null
  zoneId?: string | null
  workspaceTarget?: 'default' | 'current' | null
  chatNameRule?: string | null
  input?: string | null
  retro?: NativeRecordSelector | null
}

export type HistoryChat = {
  chatId?: string
  root?: Pick<NativeSessionRecord, 'agentType' | 'sessionId'>
  title?: string | null
  agentType?: string | null
  cwd?: string | null
  originalWorkspaceId?: string | null
  originalWorkspaceName?: string | null
  sourceTaskId?: string | null
  launchOptions?: HistoryLaunchOptions | null
  nameFromZone?: boolean | null
  memo?: string
  firstRecordedAt: number
  records: NativeSessionRecord[]
}

export type HistoryPage = { sessions: HistoryChat[]; page: number; pageSize: number; total: number; totalPages: number }

export async function fetchChatHistory(page: number, signal: AbortSignal, chatId?: string): Promise<HistoryPage> {
  const query = new URLSearchParams({ page: String(page) })
  if (chatId !== undefined) query.set('chatId', chatId)
  const response = await fetch(`/api/chats/history?${query}`, { signal, cache: 'no-store' })
  if (!response.ok) throw new Error(`HTTP ${response.status}`)
  return await response.json() as HistoryPage
}

export async function saveChatMemo(chatId: string, memo: string): Promise<string> {
  const response = await fetch('/api/chats/history/memo', jsonInit('PUT', { chatId, memo }))
  if (!response.ok) throw new Error(`HTTP ${response.status}`)
  const body: unknown = await response.json()
  if (typeof body !== 'object' || body === null || !('chatId' in body) || body.chatId !== chatId || !('memo' in body) || typeof body.memo !== 'string') {
    throw new Error('unconfirmed memo response')
  }
  return body.memo
}

export type ChatResumeResult = {
  failed: boolean
  message: string
  target: Partial<Record<'workspaceId' | 'tabId' | 'paneId', string>>
  agentName?: string
}

export async function resumeChat(record: NativeRecordSelector): Promise<ChatResumeResult> {
  const response = await fetch('/api/chats/resume', jsonInit('POST', record))
  const body: unknown = await response.json()
  if (typeof body !== 'object' || body === null || !('message' in body) || typeof body.message !== 'string') {
    throw new Error('unconfirmed response')
  }
  const outcome = 'outcome' in body ? body.outcome : undefined
  if (response.ok && outcome !== 'restored' && outcome !== 'unconfirmed') {
    throw new Error('unconfirmed outcome')
  }
  const target: ChatResumeResult['target'] = {}
  if ('target' in body && typeof body.target === 'object' && body.target !== null) {
    for (const key of ['workspaceId', 'tabId', 'paneId'] as const) {
      const value = (body.target as Record<string, unknown>)[key]
      if (typeof value === 'string' && value.length > 0) target[key] = value
    }
  }
  const agentName = 'agentName' in body && typeof body.agentName === 'string' && body.agentName.length > 0
    ? body.agentName : undefined
  return { failed: !response.ok || outcome !== 'restored', message: body.message, target, agentName }
}

export type ChiefOpenResult =
  | { kind: 'absent' }
  | { kind: 'starting' }
  | { kind: 'durable'; chat: DurableChat }
  | { kind: 'located'; message: string }
  | { kind: 'unavailable'; chatId: string; message: string }

/** Resolve on every click; a different browser may have changed chief authority. */
export async function openChiefChat(): Promise<ChiefOpenResult> {
  const response = await fetch('/api/chief', { cache: 'no-store' })
  if (!response.ok) throw new Error('unconfirmed authority')
  const body = await response.json()
  if (!body || !Object.hasOwn(body, 'current')) throw new Error('unconfirmed authority')
  if (body.current === null) return { kind: 'absent' }
  if (typeof body.current?.phase !== 'string') throw new Error('unconfirmed authority')
  if (body.current.phase !== 'registered') return { kind: 'starting' }
  if (body.current.target?.kind === 'pi-durable' && typeof body.current.target.chatId === 'string') {
    const active = await fetchActiveDurableChats()
    if (active.kind !== 'ok') throw new Error('unconfirmed durable chief')
    const chat = active.value.chats.find(item => item.chatId === body.current.target.chatId)
    return chat ? { kind: 'durable', chat }
      : { kind: 'unavailable', chatId: body.current.target.chatId, message: '当前 durable chief 不在线，请从 pi-durable 历史恢复。' }
  }
  if (typeof body.current.chatId === 'string') {
    const reply = await fetch('/api/chief/locate', { method: 'POST' })
    const result: unknown = await reply.json()
    if (typeof result !== 'object' || result === null || !('message' in result) || typeof result.message !== 'string') {
      throw new Error('unconfirmed navigation')
    }
    if (!reply.ok) return { kind: 'unavailable', chatId: body.current.chatId, message: result.message }
    if ('outcome' in result && result.outcome === 'located') return { kind: 'located', message: result.message }
    throw new Error('unconfirmed navigation')
  }
  throw new Error('unconfirmed authority')
}
