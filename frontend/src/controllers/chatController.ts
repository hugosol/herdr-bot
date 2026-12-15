/**
 * Chat controller：拥有创建、历史、备忘与恢复请求；页面保留状态、竞态和展示。
 * 页面与接口同源，请求地址直接使用相对路径。
 *
 * 后端预览提供 Task 命名规则与真实上下文，页面本地预览本次规则编辑，创建时由后端再次校验名称。
 * 创建请求返回后端拥有的生命周期，页面只轮询同一次创建，不把“请求已发出”或“启动已排队”当成成功。
 */

import type { TaskSelection } from './taskController'

export type ChatCreationStage = 'starting' | 'initializing' | 'submitting' | 'succeeded' | 'failed'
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
  admissionTimedOut?: boolean
  inputSubmitted: boolean
  inputOutcome?: 'not-submitted' | 'rejected' | 'unknown'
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

const STAGES: ChatCreationStage[] = ['starting', 'initializing', 'submitting', 'succeeded', 'failed']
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

export function isCreation(value: unknown): value is ChatCreation {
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
    (creation.admissionTimedOut === undefined || typeof creation.admissionTimedOut === 'boolean') &&
    typeof creation.inputSubmitted === 'boolean' &&
    (creation.inputOutcome === undefined || creation.inputOutcome === 'not-submitted' || creation.inputOutcome === 'rejected' || creation.inputOutcome === 'unknown') &&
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
  skillArgs?: string
  sendInitialMessage?: boolean
  prompt?: string
  retro?: NativeRecordSelector
} & Partial<TaskSelection>): Promise<ChatResult<ChatCreation>> {
  return request('/api/chats', jsonInit('POST', input), isCreation)
}

export type OrchestrateChat = {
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

export async function launchOrchestrateChat(input: {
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
  sendInitialMessage?: boolean
}): Promise<ChatResult<OrchestrateChat>> {
  try {
    const response = await fetch('/api/chats/orchestrate', jsonInit('POST', input))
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

type OrchestrateMessage = { entryId: number; role: 'user' | 'assistant'; text: string }

const ORCHESTRATE_STATUSES = ['ready', 'aborting', 'releasing', 'released', 'release-unconfirmed', 'failed'] as const

export type OrchestrateTool = {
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
  target?: OrchestrateToolTarget
  dispatchAttempt?: { attemptId: string; script?: boolean }
}

const scriptPreviewStates = ['tracking', 'finished', 'interrupted', 'missing', 'unavailable'] as const
export type ScriptOutputObservation = {
  state: typeof scriptPreviewStates[number]
  preview?: { lines: string[]; lastOutputAt: number }
  saveFailed: boolean
}

// A chief delegation receipt carries a structured target. Only the target
// shape is projected; the page never reads the child Chat.
export type OrchestrateToolTarget = {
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

export type OrchestrateConfirmation = {
  confirmationId: string
  title: string
  message: string
  form?: MapApprovalForm
} & ({ expiresAt: number; replaySafe?: never } | { expiresAt: null; replaySafe: true })

type WorkflowOutputs = { id: string; path: string }[]

export type OrchestrateNodeExecution =
  | { kind: 'native'; conversationId: number }
  | { kind: 'external'; chatId?: string }
  | { kind: 'script'; pid?: number }
  | { kind: 'end'; chatId?: string }

export const ORCHESTRATE_PHASES = ['generating', 'tools', 'waiting', 'after-run', 'idle', 'failed'] as const
export type OrchestratePhase = typeof ORCHESTRATE_PHASES[number]
export type OrchestrateConversationPhase = { conversationId: number; phase: OrchestratePhase }

export type OrchestrateWorkflow = {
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
      execution?: OrchestrateNodeExecution
      approved?: 'auto' | 'manual' | null
      collected?: boolean
      outputs?: WorkflowOutputs
      latestReportBody?: string
    }[]
  }[]
}

export type OrchestrateSnapshot = {
  workflow?: OrchestrateWorkflow
  phases?: OrchestrateConversationPhase[]
  confirmations?: OrchestrateConfirmation[]
  status: typeof ORCHESTRATE_STATUSES[number]
  conversationId?: number
  focusedConversationId?: number
  messages: OrchestrateMessage[]
  tools?: OrchestrateTool[]
  streamingText?: string
  working: boolean
  inputCompleted?: string
  abortCompleted?: boolean
  abortFailure?: { code: string; message: string }
  releaseFailure?: { code: string; message: string }
  inputFailure?: { requestId: string; code: string; message: string }
  failure?: OrchestrateChat['failure']
}

const toolStatuses = { pending: true, running: true, sleeping: true, waiting: true, done: true }
const phaseNames = new Set<string>(ORCHESTRATE_PHASES)
const optionalToolNumber = (value: unknown) => value === undefined || (typeof value === 'number' && Number.isFinite(value))
const optionalToolFlag = (value: unknown) => value === undefined || typeof value === 'boolean'
const boundedToolText = (value: unknown, limit: number) => value === undefined || (isString(value) && value.length <= limit)

function isToolTarget(value: unknown): value is OrchestrateToolTarget {
  if (!value || typeof value !== 'object') return false
  const target = value as Record<string, unknown>
  return (target.kind === 'task' || target.kind === 'map') &&
    isNullableString(target.botId) && isNullableString(target.callId) &&
    isNullableString(target.taskId) && isNullableString(target.chatId)
}

function isOrchestrateTool(value: unknown): value is OrchestrateTool {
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
    (tool.target === undefined || isToolTarget(tool.target)) &&
    (tool.dispatchAttempt === undefined || isDispatchAttempt(tool.dispatchAttempt))
}

function isDispatchAttempt(value: unknown): value is NonNullable<OrchestrateTool['dispatchAttempt']> {
  if (!value || typeof value !== 'object') return false
  const { attemptId, script } = value as Record<string, unknown>
  return isString(attemptId) && attemptId.length > 0 && attemptId.length <= 128 && optionalToolFlag(script)
}

function isScriptOutputObservation(value: unknown): value is ScriptOutputObservation {
  if (!value || typeof value !== 'object') return false
  const { state, preview, saveFailed } = value as Record<string, unknown>
  if (!scriptPreviewStates.some(candidate => candidate === state) || typeof saveFailed !== 'boolean') return false
  if (preview === undefined) return state !== 'finished' && state !== 'interrupted'
  if (!preview || typeof preview !== 'object') return false
  const { lines, lastOutputAt } = preview as Record<string, unknown>
  return Array.isArray(lines) && lines.length > 0 && lines.length <= 5 &&
    lines.every(line => isString(line) && line.length <= 512) && isPositiveInteger(lastOutputAt)
}

function isTranscript(value: unknown): value is OrchestrateTranscript {
  if (typeof value !== 'object' || value === null) return false
  const view = value as Record<string, unknown>
  return Array.isArray(view.messages) && view.messages.every(message => message && Number.isSafeInteger(message.entryId) &&
    (message.role === 'user' || message.role === 'assistant') && isString(message.text)) &&
    (view.tools === undefined || (Array.isArray(view.tools) && view.tools.every(isOrchestrateTool)))
}

function isOptionalWorkflowOutputs(value: unknown): value is WorkflowOutputs | undefined {
  return value === undefined || (Array.isArray(value) && value.every(output => output && isString(output.id) && isString(output.path)))
}

function isConversationPhase(value: unknown): value is OrchestrateConversationPhase {
  if (!value || typeof value !== 'object') return false
  const entry = value as Record<string, unknown>
  return isPositiveInteger(entry.conversationId) && typeof entry.phase === 'string' && phaseNames.has(entry.phase)
}

function isNodeExecution(value: unknown): value is OrchestrateNodeExecution {
  if (!value || typeof value !== 'object' || !('kind' in value)) return false
  const execution = value as Record<string, unknown>
  if (execution.kind === 'native') return Number.isSafeInteger(execution.conversationId) && (execution.conversationId as number) > 0
  if (execution.kind === 'external' || execution.kind === 'end') return execution.chatId === undefined || isString(execution.chatId)
  if (execution.kind === 'script') return execution.pid === undefined || (Number.isSafeInteger(execution.pid) && (execution.pid as number) > 0)
  return false
}

function isOrchestrateWorkflow(value: unknown): value is OrchestrateWorkflow {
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

function isOrchestrateConfirmation(value: unknown): value is OrchestrateConfirmation {
  if (!value || typeof value !== 'object') return false
  const item = value as Record<string, unknown>
  return isString(item.confirmationId) && item.confirmationId.length > 0 && isString(item.title) && isString(item.message) &&
    (item.replaySafe === true ? item.expiresAt === null : item.replaySafe === undefined &&
      typeof item.expiresAt === 'number' && Number.isFinite(item.expiresAt))
}

function isOrchestrateSnapshot(value: unknown): value is OrchestrateSnapshot & Pick<OrchestrateChat, 'chatId' | 'runId'> {
  if (typeof value !== 'object' || value === null) return false
  const view = value as Record<string, unknown>
  return isString(view.chatId) && isString(view.runId) && ORCHESTRATE_STATUSES.some(status => view.status === status) &&
    (view.conversationId === undefined || isPositiveInteger(view.conversationId)) &&
    (view.focusedConversationId === undefined || isPositiveInteger(view.focusedConversationId)) &&
    typeof view.working === 'boolean' && isNullableString(view.streamingText) && isNullableString(view.inputCompleted) &&
    (view.inputFailure === undefined || (isErrorBody(view.inputFailure) &&
      'requestId' in view.inputFailure && isString(view.inputFailure.requestId))) &&
    (view.abortCompleted === undefined || typeof view.abortCompleted === 'boolean') &&
    (view.abortFailure === undefined || isErrorBody(view.abortFailure)) &&
    (view.releaseFailure === undefined || isErrorBody(view.releaseFailure)) &&
    (view.failure === undefined || isErrorBody(view.failure)) &&
    (view.workflow === undefined || isOrchestrateWorkflow(view.workflow)) &&
    (view.phases === undefined || (Array.isArray(view.phases) && view.phases.every(isConversationPhase))) &&
    (view.confirmations === undefined || (Array.isArray(view.confirmations) && view.confirmations.every(isOrchestrateConfirmation))) && isTranscript(view)
}

const orchestrateBase = '/api/chats/orchestrate'
const orchestrateChatUrl = (chatId: string) => orchestrateBase + '/' + encodeURIComponent(chatId)
const orchestrateHistoryUrl = orchestrateBase + '/history'

export type OrchestrateHistoryItem = {
  zoneId: string
  chatId: string
  name: string
  conversationId: number
  status: OrchestrateSnapshot['status'] | 'starting' | 'occupied'
}

export type OrchestrateTranscript = Pick<OrchestrateSnapshot, 'messages' | 'tools'>
export type OrchestrateHistoryTranscript = OrchestrateHistoryItem & OrchestrateTranscript & { transcriptConversationId?: number }

function isHistoryItem(value: unknown): value is Omit<OrchestrateHistoryItem, 'zoneId'> {
  if (!value || typeof value !== 'object') return false
  const item = value as Record<string, unknown>
  return isString(item.chatId) && isString(item.name) && typeof item.conversationId === 'number' &&
    Number.isSafeInteger(item.conversationId) && item.conversationId > 0 &&
    (item.status === 'starting' || item.status === 'occupied' || ORCHESTRATE_STATUSES.some(status => item.status === status))
}

export function fetchActiveOrchestrateChats() {
  return request(orchestrateBase, { cache: 'no-store' }, (value): value is { chats: OrchestrateChat[] } => {
    return Boolean(value && typeof value === 'object' && 'chats' in value && Array.isArray(value.chats) &&
      value.chats.every(chat => isHistoryItem(chat) && 'runId' in chat && isString(chat.runId) &&
        (chat.status === 'ready' || chat.status === 'aborting' || chat.status === 'releasing' ||
          chat.status === 'release-unconfirmed' || chat.status === 'failed')))
  })
}

export function fetchOrchestrateHistory() {
  return request(orchestrateHistoryUrl, undefined, (value): value is { chats: OrchestrateHistoryItem[] } => {
    return Boolean(value && typeof value === 'object' && 'chats' in value && Array.isArray(value.chats) && value.chats.every(chat => isHistoryItem(chat) && 'zoneId' in chat && isString(chat.zoneId)))
  })
}

export function fetchOrchestrateTranscript(chatId: string, conversationId?: number) {
  const query = conversationId === undefined ? '' : '?conversationId=' + conversationId
  return request(orchestrateHistoryUrl + '/' + encodeURIComponent(chatId) + query, { cache: 'no-store' }, (value): value is OrchestrateHistoryTranscript => {
    if (!isHistoryItem(value) || !('zoneId' in value) || !isString(value.zoneId) || value.chatId !== chatId) return false
    const transcriptConversationId = (value as Record<string, unknown>).transcriptConversationId
    return (transcriptConversationId === undefined || isPositiveInteger(transcriptConversationId)) &&
      (conversationId === undefined || transcriptConversationId === conversationId) && isTranscript(value)
  })
}

export function fetchScriptOutputPreviews(chatId: string, attemptIds: string[], signal: AbortSignal) {
  return request(orchestrateChatUrl(chatId) + '/script-output-previews', {
    ...jsonInit('POST', { attemptIds }), cache: 'no-store',
    signal: AbortSignal.any([signal, AbortSignal.timeout(5000)]),
  }, (value): value is { previews: Record<string, ScriptOutputObservation> } => {
    if (!value || typeof value !== 'object' || !('previews' in value)) return false
    const { previews } = value
    return !!previews && typeof previews === 'object' && !Array.isArray(previews) &&
      Object.entries(previews).every(([id, preview]) => attemptIds.includes(id) && isScriptOutputObservation(preview))
  })
}

export async function resumeOrchestrateChat(chatId: string): Promise<ChatResult<OrchestrateChat>> {
  try {
    const response = await fetch(orchestrateChatUrl(chatId) + '/resume', { method: 'POST' })
    const body = await response.json()
    if (isHistoryItem(body) && body.chatId === chatId && 'runId' in body && isString(body.runId)) {
      if ((response.status === 200 || response.status === 201) && (body.status === 'ready' || body.status === 'aborting')) {
        return { kind: 'ok', value: body as OrchestrateChat }
      }
      // The native startup was not confirmed, and Windows hasn't confirmed
      // exit either. Keep this run visible so the user can release it.
      if (response.status === 502 && body.status === 'failed' && 'failure' in body && isErrorBody(body.failure) &&
          'exitUnconfirmed' in body.failure && body.failure.exitUnconfirmed === true) {
        return { kind: 'ok', value: body as OrchestrateChat }
      }
    }
    if (!response.ok) {
      const error = body?.status === 'failed' ? body.failure : body
      if (isErrorBody(error)) return { kind: 'rejected', code: error.code, message: error.message }
    }
  } catch { /* An absent or malformed response cannot confirm Resume. */ }
  return { kind: 'unreachable' }
}

const ORCHESTRATE_INPUT_REJECTIONS = new Set(['orchestrate-chat-not-found', 'orchestrate-run-not-ready', 'invalid-orchestrate-input',
  'orchestrate-input-rejected', 'orchestrate-input-unknown'])

export async function sendOrchestrateInput(chat: Pick<OrchestrateChat, 'chatId' | 'runId'>, requestId: string, text: string,
  conversationId?: number): Promise<ChatResult<{ submissionId: number }>> {
  const result = await request(orchestrateChatUrl(chat.chatId) + '/input',
    jsonInit('POST', { runId: chat.runId, requestId, text, ...(conversationId === undefined ? {} : { conversationId }) }),
    (value): value is { submissionId: number } => {
      if (typeof value !== 'object' || value === null) return false
      const receipt = value as Record<string, unknown>
      return receipt.chatId === chat.chatId && receipt.runId === chat.runId && receipt.requestId === requestId &&
        typeof receipt.submissionId === 'number' && Number.isSafeInteger(receipt.submissionId) && receipt.submissionId > 0
    })
  return result.kind === 'rejected' && !ORCHESTRATE_INPUT_REJECTIONS.has(result.code) ? { kind: 'unreachable' } : result
}

const ORCHESTRATE_FOCUS_REJECTIONS = new Set([
  'orchestrate-chat-not-found', 'orchestrate-run-mismatch', 'orchestrate-run-not-ready', 'orchestrate-focus-unknown',
  'orchestrate-focus-unavailable', 'orchestrate-focus-unconfirmed', 'invalid-orchestrate-focus',
])

export async function focusOrchestrateConversation(chat: Pick<OrchestrateChat, 'chatId' | 'runId'>, conversationId: number): Promise<ChatResult<{ conversationId: number }>> {
  const result = await request(orchestrateChatUrl(chat.chatId) + '/focus', jsonInit('POST', { runId: chat.runId, conversationId }),
    (value): value is { conversationId: number } => {
      if (typeof value !== 'object' || value === null) return false
      const receipt = value as Record<string, unknown>
      return receipt.chatId === chat.chatId && receipt.runId === chat.runId && receipt.conversationId === conversationId
    })
  return result.kind === 'rejected' && !ORCHESTRATE_FOCUS_REJECTIONS.has(result.code) ? { kind: 'unreachable' } : result
}

export function confirmOrchestrateOperation(chat: Pick<OrchestrateChat, 'chatId' | 'runId'>, confirmationId: string, approved: boolean, parameters?: Record<string, unknown>) {
  return request(orchestrateChatUrl(chat.chatId) + '/confirm', jsonInit('POST', {
    runId: chat.runId, confirmationId, approved, ...(parameters === undefined ? {} : { parameters }),
  }),
    (value): value is { confirmationId: string; approved: boolean } => {
      if (!value || typeof value !== 'object') return false
      const receipt = value as Record<string, unknown>
      return receipt.chatId === chat.chatId && receipt.runId === chat.runId &&
        receipt.confirmationId === confirmationId && receipt.approved === approved
    })
}

export function operateOrchestrateChat(chat: Pick<OrchestrateChat, 'chatId' | 'runId'>, operation: 'abort' | 'release') {
  const outcome = operation === 'abort' ? 'aborted' : 'released'
  return request(orchestrateChatUrl(chat.chatId) + '/' + operation, jsonInit('POST', { runId: chat.runId }),
    (value): value is { outcome: typeof outcome } => {
      if (typeof value !== 'object' || value === null) return false
      const receipt = value as Record<string, unknown>
      return receipt.chatId === chat.chatId && receipt.runId === chat.runId && receipt.outcome === outcome
    })
}

export function observeOrchestrateChats(chats: readonly OrchestrateChat[], receive: (runId: string, snapshot: OrchestrateSnapshot) => void, reconnect: () => void) {
  const expectedRuns = new Map(chats.map(chat => [chat.chatId, chat.runId]))
  const query = new URLSearchParams({ ids: [...expectedRuns.keys()].join(',') })
  const url = orchestrateBase + '/events?' + query
  let source: EventSource | undefined
  function pause() {
    source?.close()
    source = undefined
  }
  function sync() {
    // Safari can silently lose an OPEN stream while the page is suspended.
    if (document.visibilityState === 'hidden') return pause()
    if (source) return
    const current = new EventSource(url)
    source = current
    // Both a fresh stream and a native reconnect need the missed transcript.
    current.addEventListener('open', () => { if (source === current) reconnect() })
    current.addEventListener('snapshot', event => {
      if (source !== current) return
      let value: unknown
      try { value = JSON.parse(event.data) } catch { return }
      if (isOrchestrateSnapshot(value) && expectedRuns.get(value.chatId) === value.runId) receive(value.runId, value)
    })
  }
  document.addEventListener('visibilitychange', sync)
  window.addEventListener('pagehide', pause)
  window.addEventListener('pageshow', sync)
  sync()
  return () => {
    document.removeEventListener('visibilitychange', sync)
    window.removeEventListener('pagehide', pause)
    window.removeEventListener('pageshow', sync)
    pause()
  }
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
  chatNameRule?: string | null
  input?: string | null
  skillArgs?: string
  sendInitialMessage?: boolean
  retro?: NativeRecordSelector | null
}

export type HistoryChat = {
  chatId?: string
  root?: Pick<NativeSessionRecord, 'agentType' | 'sessionId'>
  title?: string | null
  agentType?: string | null
  cwd?: string | null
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
  stages?: string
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
  const start = 'agentStartOutcome' in body ? body.agentStartOutcome : undefined
  const admitted = outcome === 'restored' || ('stage' in body && body.stage === 'focus')
  const admission = admitted ? 'Chat 已接入' : start === 'not_started' ? '未接入'
    : 'admissionTimedOut' in body && body.admissionTimedOut === true ? 'Chat 接入超时' : 'Chat 接入未确认'
  const stages = start === 'started' || start === 'not_started' || start === 'unknown'
    ? `${startLabel(start)}；${admission}；恢复不重发初始指示。${'admissionTimedOut' in body && body.admissionTimedOut === true ? '请检查终端和 connect-bot 扩展。' : ''}` : undefined
  return { failed: !response.ok || outcome !== 'restored', message: body.message, stages }
}

export function startLabel(start?: AgentStartOutcome) {
  return start === 'started' ? 'agent 已启动' : start === 'not_started' ? 'agent 未启动' : 'agent 启动未确认'
}

export type ChiefOpenResult =
  | { kind: 'absent' }
  | { kind: 'starting' }
  | { kind: 'orchestrate'; chat: OrchestrateChat }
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
    const active = await fetchActiveOrchestrateChats()
    if (active.kind !== 'ok') throw new Error('unconfirmed orchestrate chief')
    const chat = active.value.chats.find(item => item.chatId === body.current.target.chatId)
    return chat ? { kind: 'orchestrate', chat }
      : { kind: 'unavailable', chatId: body.current.target.chatId, message: '当前 chief 不在线，请从 Orchestrate 历史恢复。' }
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
