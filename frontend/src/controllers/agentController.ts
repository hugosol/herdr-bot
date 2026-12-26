/**
 * Agent controller：拥有发起、历史、备注与恢复请求；页面保留状态、竞态和展示。
 * 页面与接口同源，请求地址直接使用相对路径。
 *
 * 后端预览提供 Task 命名规则与真实上下文，页面本地预览本次规则编辑，发起时由后端再次校验名称。
 * 发起请求返回后端拥有的生命周期，页面只轮询同一次发起，不把“请求已发出”或“启动已排队”当成成功。
 */

import type { Task, TaskSelection } from './taskController'
import type { MapLaunchInput, RunFileInput } from './workflowController'
import type { MapFileInput } from './schedulerController'
import { isMapTextInputs, type MapTextInputs } from './workflowController'

export type AgentLaunchStage = 'starting' | 'initializing' | 'submitting' | 'succeeded' | 'failed'
export type AgentFailureStage = 'workspace' | 'tab' | 'start' | 'submit'
export type HarnessStartOutcome = 'started' | 'not_started' | 'unknown'

export type AgentPreview = {
  agentNo: string
  name: string
  dock: string
  taskId: string
  harness: string
  taskName: string
  dockName: string
}

export type AgentLaunchFailure = {
  stage: AgentFailureStage
  code: string
  message: string
}

export type AgentLaunch = {
  launchId: string
  agentId?: string
  name: string
  dock: string
  taskId: string
  stage: AgentLaunchStage
  progress?: {
    nativeIdentity: boolean
    registered: boolean
    admitted: boolean
    inputReady: boolean
    inputRequired: boolean | null
  }
  harnessStartOutcome?: HarnessStartOutcome
  admissionTimedOut?: boolean
  inputSubmitted: boolean
  inputOutcome?: 'not-submitted' | 'rejected' | 'unknown'
  failure?: AgentLaunchFailure
}

/**
 * 一次 Agent 请求在页面一侧的可能归宿。
 *
 * - `ok`：后端返回了可理解的响应。
 * - `rejected`：后端给出明确类别与说明。
 * - `unreachable`：没有得到可用响应；不能当成成功或失败。
 */
export type AgentResult<T> =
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

function isPreview(value: unknown): value is AgentPreview {
  if (typeof value !== 'object' || value === null) return false
  const preview = value as Record<string, unknown>
  return (
    isString(preview.agentNo) && /^[0-9a-f]{6}$/.test(preview.agentNo) &&
    isString(preview.name) &&
    isString(preview.dock) &&
    isString(preview.taskId) &&
    isString(preview.harness) &&
    isString(preview.taskName) &&
    isString(preview.dockName)
  )
}

const STAGES: AgentLaunchStage[] = ['starting', 'initializing', 'submitting', 'succeeded', 'failed']
const FAILURE_STAGES: AgentFailureStage[] = ['workspace', 'tab', 'start', 'submit']

export function isAgentLaunch(value: unknown): value is AgentLaunch {
  if (typeof value !== 'object' || value === null) return false
  const launch = value as Record<string, unknown>
  const progress = launch.progress as Record<string, unknown> | undefined
  if (progress !== undefined && (typeof progress !== 'object' || progress === null ||
    typeof progress.nativeIdentity !== 'boolean' || typeof progress.registered !== 'boolean' ||
    typeof progress.admitted !== 'boolean' || typeof progress.inputReady !== 'boolean' ||
    !(progress.inputRequired === null || typeof progress.inputRequired === 'boolean'))) return false
  const failure = launch.failure
  const failureShape =
    failure === undefined ||
    (typeof failure === 'object' &&
      failure !== null &&
      isString((failure as Record<string, unknown>).stage) &&
      FAILURE_STAGES.includes((failure as Record<string, unknown>).stage as AgentFailureStage) &&
      isString((failure as Record<string, unknown>).code) &&
      isString((failure as Record<string, unknown>).message))
  return (
    isString(launch.launchId) &&
    isNullableString(launch.agentId) &&
    isString(launch.name) &&
    isString(launch.dock) &&
    isString(launch.taskId) &&
    isString(launch.stage) &&
    STAGES.includes(launch.stage as AgentLaunchStage) &&
    (launch.harnessStartOutcome === undefined || launch.harnessStartOutcome === 'started' || launch.harnessStartOutcome === 'not_started' || launch.harnessStartOutcome === 'unknown') &&
    (launch.admissionTimedOut === undefined || typeof launch.admissionTimedOut === 'boolean') &&
    typeof launch.inputSubmitted === 'boolean' &&
    (launch.inputOutcome === undefined || launch.inputOutcome === 'not-submitted' || launch.inputOutcome === 'rejected' || launch.inputOutcome === 'unknown') &&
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
  uncertainOnServerError = false,
): Promise<AgentResult<T>> {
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
  if (uncertainOnServerError && response.status >= 500) return { kind: 'unreachable' }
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

/** Dock 为稳定 ID；预览与发起结果中的 Dock 仍为启动时解析的实际目录。读取预览不创建 Tab 或启动 harness。 */
export function previewAgent(input: { dock: string; taskId: string } & Partial<Pick<TaskSelection, 'harness' | 'suite'>>): Promise<AgentResult<AgentPreview>> {
  return request('/api/agents/preview', jsonInit('POST', input), isPreview)
}

/** 接受一次发起；响应只表示后端已经接手，后续阶段由 `fetchAgentLaunch` 观察。 */
export function launchAgent(input: {
  dock: string
  taskId: string
  agentNo: string
  expectedName: string
  quickTitle?: string
  input: string
  skillArgs?: string
  sendInitialMessage?: boolean
  prompt?: string
  retro?: NativeRecordSelector
} & Partial<TaskSelection>): Promise<AgentResult<AgentLaunch>> {
  return request('/api/agents', jsonInit('POST', input), isAgentLaunch)
}

export type ConsoleAgent = {
  model: string
  thinking: string
  agentId: string
  runId: string
  name: string
  status: 'ready' | 'aborting' | 'releasing' | 'release-unconfirmed' | 'failed'
  conversationId: number
  initialInputFailure?: { code: string; message: string }
  failure?: { code: string; message: string; exitUnconfirmed?: boolean }
}

export async function launchConsoleAgent(input: {
  dockId: string
  taskId: string
  purpose?: 'chief'
  agentNo: string
  expectedName: string
  quickTitle?: string
  model: string
  thinking: string
  prompt?: string
  input: string
  sendInitialMessage?: boolean
}): Promise<AgentResult<ConsoleAgent>> {
  try {
    const response = await fetch('/api/agents/console', jsonInit('POST', input))
    const body = await response.json()
    if (body?.status === 'ready' && typeof body.agentId === 'string' && typeof body.runId === 'string' &&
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

type ConsoleMessage = { entryId: number; role: 'user' | 'assistant'; text: string; timestamp?: number }

const CONSOLE_STATUSES = ['ready', 'aborting', 'releasing', 'released', 'release-unconfirmed', 'failed'] as const

export type ConsoleTool = {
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
  target?: ConsoleToolTarget
  dispatchAttempt?: { attemptId: string; script?: boolean }
}

const scriptPreviewStates = ['tracking', 'finished', 'interrupted', 'missing', 'unavailable'] as const
export type ScriptOutputObservation = {
  state: typeof scriptPreviewStates[number]
  preview?: { lines: string[]; lastOutputAt: number }
  saveFailed: boolean
}

// A chief delegation receipt carries a structured target. Only the target
// shape is projected; the page never reads the child Agent.
export type ConsoleToolTarget = {
  kind: 'task' | 'map'
  botId?: string
  callId?: string
  taskId?: string
  agentId?: string
}

type WorkflowFiles = { id: string; path: string; dockId?: string }[]
type DelegationSource = 'chief' | 'default'
type DelegationInput = Pick<MapFileInput, 'id' | 'mode' | 'required' | 'description'> & {
  default?: { text: string } | { path: string; dockId?: string }
}

// The original delegation, not the editable form draft or an authorization payload.
export type ConsoleDelegation = {
  botId: string
  botName: string
  dockId: string
  dockSource: DelegationSource
  cwd: string
  userInput: string
  materials: { id: string; path: string; dockId: string }[]
  files: WorkflowFiles
  outputRule: { id: string }[]
} & ({ kind: 'task'; taskId: string; taskName: string } | {
  kind: 'map'
  mapName: string
  mapFile: string
  managerTaskId: string
  managerTaskName: string
  managerSource: DelegationSource
  parameters: MapTextInputs
  inputs: DelegationInput[]
})

export type DelegationSelection =
  | (MapLaunchInput & { kind: 'map'; mapFile: string })
  | (TaskSelection & {
      kind: 'task'
      autoComplete?: boolean
      taskId: string
      expectedTask: Task
      dock: string
      userInput: string
      quickTitle: string
      skillArgs: string
      fileInputs: RunFileInput[]
      outputRule: { id: string }[]
    })

export type ConsoleConfirmation = {
  confirmationId: string
  title: string
  message: string
  delegation?: ConsoleDelegation
} & ({ expiresAt: number; replaySafe?: never } | { expiresAt: null; replaySafe: true })

export type ConsoleNodeExecution =
  | { kind: 'native'; conversationId: number }
  | { kind: 'external'; agentId?: string }
  | { kind: 'script'; pid?: number }
  | { kind: 'end'; agentId?: string }

export const CONSOLE_PHASES = ['generating', 'tools', 'waiting', 'after-run', 'idle', 'failed'] as const
export type ConsolePhase = typeof CONSOLE_PHASES[number]
export type ConsoleConversationPhase = { conversationId: number; phase: ConsolePhase }

export type ConsoleWorkflow = {
  calls: {
    callId: string
    parentCallId?: string
    mapTitle: string
    mapName?: string
    conversationId?: number
    status: 'active' | 'finished' | 'cancelled'
    bindings?: WorkflowFiles
    outputs?: WorkflowFiles
    nodes: {
      nodeId: string
      title?: string
      request?: string
      status: 'pending' | 'planning' | 'accepted' | 'launched' | 'succeeded' | 'failed' | 'unknown' | 'waiting-child' | 'completed'
      attemptId?: string
      execution?: ConsoleNodeExecution
      approved?: 'auto' | 'manual' | null
      collected?: boolean
      files?: WorkflowFiles
      outputs?: WorkflowFiles
      latestReportBody?: string
    }[]
  }[]
}

export type ConsoleSnapshot = {
  workflow?: ConsoleWorkflow
  phases?: ConsoleConversationPhase[]
  confirmations?: ConsoleConfirmation[]
  status: typeof CONSOLE_STATUSES[number]
  conversationId?: number
  focusedConversationId?: number
  messages: ConsoleMessage[]
  tools?: ConsoleTool[]
  streamingText?: string
  working: boolean
  inputCompleted?: string
  abortCompleted?: boolean
  abortFailure?: { code: string; message: string }
  releaseFailure?: { code: string; message: string }
  inputFailure?: { requestId: string; code: string; message: string }
  failure?: ConsoleAgent['failure']
}

const toolStatuses = { pending: true, running: true, sleeping: true, waiting: true, done: true }
const phaseNames = new Set<string>(CONSOLE_PHASES)
const optionalToolNumber = (value: unknown) => value === undefined || (typeof value === 'number' && Number.isFinite(value))
const optionalToolFlag = (value: unknown) => value === undefined || typeof value === 'boolean'
const boundedToolText = (value: unknown, limit: number) => value === undefined || (isString(value) && value.length <= limit)

function isToolTarget(value: unknown): value is ConsoleToolTarget {
  if (!value || typeof value !== 'object') return false
  const target = value as Record<string, unknown>
  return (target.kind === 'task' || target.kind === 'map') &&
    isNullableString(target.botId) && isNullableString(target.callId) &&
    isNullableString(target.taskId) && isNullableString(target.agentId)
}

function isConsoleTool(value: unknown): value is ConsoleTool {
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

function isDispatchAttempt(value: unknown): value is NonNullable<ConsoleTool['dispatchAttempt']> {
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

function isTranscript(value: unknown): value is ConsoleTranscript {
  if (typeof value !== 'object' || value === null) return false
  const view = value as Record<string, unknown>
  return Array.isArray(view.messages) && view.messages.every(message => message && Number.isSafeInteger(message.entryId) &&
    (message.role === 'user' || message.role === 'assistant') && isString(message.text) &&
    (message.timestamp === undefined || (Number.isSafeInteger(message.timestamp) && Math.abs(message.timestamp) <= 8.64e15))) &&
    (view.tools === undefined || (Array.isArray(view.tools) && view.tools.every(isConsoleTool)))
}

function isOptionalWorkflowFiles(value: unknown): value is WorkflowFiles | undefined {
  return value === undefined || (Array.isArray(value) && value.every(file => file && isString(file.id) && isString(file.path) &&
    (file.dockId === undefined || isString(file.dockId))))
}

function isConversationPhase(value: unknown): value is ConsoleConversationPhase {
  if (!value || typeof value !== 'object') return false
  const entry = value as Record<string, unknown>
  return isPositiveInteger(entry.conversationId) && typeof entry.phase === 'string' && phaseNames.has(entry.phase)
}

function isNodeExecution(value: unknown): value is ConsoleNodeExecution {
  if (!value || typeof value !== 'object' || !('kind' in value)) return false
  const execution = value as Record<string, unknown>
  if (execution.kind === 'native') return Number.isSafeInteger(execution.conversationId) && (execution.conversationId as number) > 0
  if (execution.kind === 'external' || execution.kind === 'end') return execution.agentId === undefined || isString(execution.agentId)
  if (execution.kind === 'script') return execution.pid === undefined || (Number.isSafeInteger(execution.pid) && (execution.pid as number) > 0)
  return false
}

function isConsoleWorkflow(value: unknown): value is ConsoleWorkflow {
  if (!value || typeof value !== 'object' || !('calls' in value) || !Array.isArray(value.calls)) return false
  const nodeStatuses = ['pending', 'planning', 'accepted', 'launched', 'succeeded', 'failed', 'unknown', 'waiting-child', 'completed']
  return value.calls.every(call => call && isString(call.callId) && isString(call.mapTitle) &&
    (call.mapName === undefined || isString(call.mapName)) &&
    isNullableString(call.parentCallId) && ['active', 'finished', 'cancelled'].includes(call.status) &&
    (call.conversationId === undefined || (Number.isSafeInteger(call.conversationId) && call.conversationId > 0)) &&
    isOptionalWorkflowFiles(call.bindings) && isOptionalWorkflowFiles(call.outputs) && Array.isArray(call.nodes) && call.nodes.every((node: Record<string, unknown>) => node &&
      isString(node.nodeId) && (node.title === undefined || isString(node.title)) &&
      (node.request === undefined || isString(node.request)) &&
      isString(node.status) && nodeStatuses.includes(node.status) && isNullableString(node.attemptId) &&
      (node.execution === undefined || isNodeExecution(node.execution)) &&
      (node.approved == null || node.approved === 'auto' || node.approved === 'manual') &&
      (node.collected === undefined || typeof node.collected === 'boolean') &&
      isOptionalWorkflowFiles(node.files) && isOptionalWorkflowFiles(node.outputs) &&
      (node.latestReportBody === undefined || isString(node.latestReportBody))))
}

function isDelegationInput(value: unknown): value is DelegationInput {
  if (!value || typeof value !== 'object') return false
  const { id, mode, required, description, default: initial } = value as Record<string, unknown>
  if (!isString(id) || (mode !== 'file' && mode !== 'text') || typeof required !== 'boolean' ||
    (description !== undefined && !isString(description))) return false
  if (initial === undefined) return true
  if (!initial || typeof initial !== 'object') return false
  if ('text' in initial) return isString(initial.text) && !('path' in initial)
  return 'path' in initial && isString(initial.path) && (!('dockId' in initial) || isString(initial.dockId))
}

function isConsoleDelegation(value: unknown): value is ConsoleDelegation {
  if (!value || typeof value !== 'object') return false
  const item = value as Record<string, unknown>
  if (!isString(item.botId) || !isString(item.botName) || !isString(item.dockId) || !isString(item.cwd) ||
    (item.dockSource !== 'chief' && item.dockSource !== 'default') || !isString(item.userInput) ||
    !Array.isArray(item.materials) || !item.materials.every(file => file && isString(file.id) && isString(file.path) && isString(file.dockId)) ||
    item.files === undefined || !isOptionalWorkflowFiles(item.files) || !Array.isArray(item.outputRule) ||
    !item.outputRule.every(output => output && isString(output.id))) return false
  if (item.kind === 'task') return isString(item.taskId) && isString(item.taskName)
  return item.kind === 'map' && isString(item.mapName) && isString(item.mapFile) &&
    isString(item.managerTaskId) && isString(item.managerTaskName) && (item.managerSource === 'chief' || item.managerSource === 'default') &&
    isMapTextInputs(item.parameters) && Array.isArray(item.inputs) && item.inputs.every(isDelegationInput)
}

function isConsoleConfirmation(value: unknown): value is ConsoleConfirmation {
  if (!value || typeof value !== 'object') return false
  const item = value as Record<string, unknown>
  if (item.delegation !== undefined && !isConsoleDelegation(item.delegation)) return false
  return isString(item.confirmationId) && item.confirmationId.length > 0 && isString(item.title) && isString(item.message) &&
    (item.replaySafe === true ? item.expiresAt === null : item.replaySafe === undefined &&
      typeof item.expiresAt === 'number' && Number.isFinite(item.expiresAt))
}

function isConsoleSnapshot(value: unknown): value is ConsoleSnapshot & Pick<ConsoleAgent, 'agentId' | 'runId'> {
  if (typeof value !== 'object' || value === null) return false
  const view = value as Record<string, unknown>
  return isString(view.agentId) && isString(view.runId) && CONSOLE_STATUSES.some(status => view.status === status) &&
    (view.conversationId === undefined || isPositiveInteger(view.conversationId)) &&
    (view.focusedConversationId === undefined || isPositiveInteger(view.focusedConversationId)) &&
    typeof view.working === 'boolean' && isNullableString(view.streamingText) && isNullableString(view.inputCompleted) &&
    (view.inputFailure === undefined || (isErrorBody(view.inputFailure) &&
      'requestId' in view.inputFailure && isString(view.inputFailure.requestId))) &&
    (view.abortCompleted === undefined || typeof view.abortCompleted === 'boolean') &&
    (view.abortFailure === undefined || isErrorBody(view.abortFailure)) &&
    (view.releaseFailure === undefined || isErrorBody(view.releaseFailure)) &&
    (view.failure === undefined || isErrorBody(view.failure)) &&
    (view.workflow === undefined || isConsoleWorkflow(view.workflow)) &&
    (view.phases === undefined || (Array.isArray(view.phases) && view.phases.every(isConversationPhase))) &&
    (view.confirmations === undefined || (Array.isArray(view.confirmations) && view.confirmations.every(isConsoleConfirmation))) && isTranscript(view)
}

const consoleBase = '/api/agents/console'
const consoleAgentUrl = (agentId: string) => consoleBase + '/' + encodeURIComponent(agentId)
const consoleHistoryUrl = consoleBase + '/history'

type ConsoleHistoryMetadata = {
  dockId: string
  agentId: string
  name: string
  conversationId: number
  status: ConsoleSnapshot['status'] | 'starting' | 'occupied'
}

export type ConsoleHistoryItem = ConsoleHistoryMetadata & {
  memo?: string
  firstRecordedAt: number
  purpose?: 'chief' | 'manager'
  model: string
  thinking: string
}
export type ConsoleHistoryQuery = { page: number; q: string; purpose?: ConsoleHistoryItem['purpose'] | 'normal' }
export type ConsoleTranscript = Pick<ConsoleSnapshot, 'messages' | 'tools'>
export type ConsoleHistoryTranscript = ConsoleHistoryMetadata & ConsoleTranscript & { transcriptConversationId?: number }

function isHistoryItem(value: unknown): value is Omit<ConsoleHistoryMetadata, 'dockId'> {
  if (!value || typeof value !== 'object') return false
  const item = value as Record<string, unknown>
  return isString(item.agentId) && isString(item.name) && typeof item.conversationId === 'number' &&
    Number.isSafeInteger(item.conversationId) && item.conversationId > 0 &&
    (item.status === 'starting' || item.status === 'occupied' || CONSOLE_STATUSES.some(status => item.status === status))
}

export function fetchActiveConsoleAgents() {
  return request(consoleBase, { cache: 'no-store' }, (value): value is { agents: ConsoleAgent[] } => {
    return Boolean(value && typeof value === 'object' && 'agents' in value && Array.isArray(value.agents) &&
      value.agents.every(agent => isHistoryItem(agent) && 'runId' in agent && isString(agent.runId) &&
        (agent.status === 'ready' || agent.status === 'aborting' || agent.status === 'releasing' ||
          agent.status === 'release-unconfirmed' || agent.status === 'failed')))
  })
}

export type ConsoleHistoryPage = {
  agents: ConsoleHistoryItem[]
  page: number
  pageSize: number
  total: number
  totalPages: number
}

export function fetchConsoleHistory({ page, q, purpose }: ConsoleHistoryQuery, signal: AbortSignal) {
  const query = new URLSearchParams({ page: String(page) })
  if (q) query.set('q', q)
  if (purpose) query.set('purpose', purpose)
  return request(`${consoleHistoryUrl}?${query}`, { signal, cache: 'no-store' }, (value): value is ConsoleHistoryPage => {
    if (!value || typeof value !== 'object') return false
    const body = value as Record<string, unknown>
    return isPositiveInteger(body.page) && body.pageSize === 50 && (body.total === 0 || isPositiveInteger(body.total)) &&
      isPositiveInteger(body.totalPages) && body.page <= body.totalPages && Array.isArray(body.agents) &&
      body.agents.every(agent => isHistoryItem(agent) && 'dockId' in agent && isString(agent.dockId) &&
        'model' in agent && isString(agent.model) && 'thinking' in agent && isString(agent.thinking) &&
        (!('purpose' in agent) || agent.purpose === 'chief' || agent.purpose === 'manager') &&
        (!('memo' in agent) || isString(agent.memo)) &&
        'firstRecordedAt' in agent && typeof agent.firstRecordedAt === 'number' &&
        Number.isSafeInteger(agent.firstRecordedAt) && Math.abs(agent.firstRecordedAt) <= 8.64e15)
  })
}

export function fetchConsoleTranscript(agentId: string, conversationId?: number) {
  const query = conversationId === undefined ? '' : '?conversationId=' + conversationId
  return request(consoleHistoryUrl + '/' + encodeURIComponent(agentId) + query, { cache: 'no-store' }, (value): value is ConsoleHistoryTranscript => {
    if (!isHistoryItem(value) || !('dockId' in value) || !isString(value.dockId) || value.agentId !== agentId) return false
    const transcriptConversationId = (value as Record<string, unknown>).transcriptConversationId
    return (transcriptConversationId === undefined || isPositiveInteger(transcriptConversationId)) &&
      (conversationId === undefined || transcriptConversationId === conversationId) && isTranscript(value)
  })
}

export function fetchScriptOutputPreviews(agentId: string, attemptIds: string[], signal: AbortSignal) {
  return request(consoleAgentUrl(agentId) + '/script-output-previews', {
    ...jsonInit('POST', { attemptIds }), cache: 'no-store',
    signal: AbortSignal.any([signal, AbortSignal.timeout(5000)]),
  }, (value): value is { previews: Record<string, ScriptOutputObservation> } => {
    if (!value || typeof value !== 'object' || !('previews' in value)) return false
    const { previews } = value
    return !!previews && typeof previews === 'object' && !Array.isArray(previews) &&
      Object.entries(previews).every(([id, preview]) => attemptIds.includes(id) && isScriptOutputObservation(preview))
  })
}

export async function resumeConsoleAgent(agentId: string): Promise<AgentResult<ConsoleAgent>> {
  try {
    const response = await fetch(consoleAgentUrl(agentId) + '/resume', { method: 'POST' })
    const body = await response.json()
    if (isHistoryItem(body) && body.agentId === agentId && 'runId' in body && isString(body.runId)) {
      if ((response.status === 200 || response.status === 201) && (body.status === 'ready' || body.status === 'aborting')) {
        return { kind: 'ok', value: body as ConsoleAgent }
      }
      // The native startup was not confirmed, and Windows hasn't confirmed
      // exit either. Keep this run visible so the user can release it.
      if (response.status === 502 && body.status === 'failed' && 'failure' in body && isErrorBody(body.failure) &&
          'exitUnconfirmed' in body.failure && body.failure.exitUnconfirmed === true) {
        return { kind: 'ok', value: body as ConsoleAgent }
      }
    }
    if (!response.ok) {
      const error = body?.status === 'failed' ? body.failure : body
      if (isErrorBody(error)) return { kind: 'rejected', code: error.code, message: error.message }
    }
  } catch { /* An absent or malformed response cannot confirm Resume. */ }
  return { kind: 'unreachable' }
}

const CONSOLE_INPUT_REJECTIONS = new Set(['console-agent-not-found', 'console-run-not-ready', 'invalid-console-input',
  'console-input-rejected', 'console-input-unknown'])

export async function sendConsoleInput(agent: Pick<ConsoleAgent, 'agentId' | 'runId'>, requestId: string, text: string,
  conversationId?: number): Promise<AgentResult<{ submissionId: number }>> {
  const result = await request(consoleAgentUrl(agent.agentId) + '/input',
    jsonInit('POST', { runId: agent.runId, requestId, text, ...(conversationId === undefined ? {} : { conversationId }) }),
    (value): value is { submissionId: number } => {
      if (typeof value !== 'object' || value === null) return false
      const receipt = value as Record<string, unknown>
      return receipt.agentId === agent.agentId && receipt.runId === agent.runId && receipt.requestId === requestId &&
        typeof receipt.submissionId === 'number' && Number.isSafeInteger(receipt.submissionId) && receipt.submissionId > 0
    })
  return result.kind === 'rejected' && !CONSOLE_INPUT_REJECTIONS.has(result.code) ? { kind: 'unreachable' } : result
}

const CONSOLE_FOCUS_REJECTIONS = new Set([
  'console-agent-not-found', 'console-run-mismatch', 'console-run-not-ready', 'console-focus-unknown',
  'console-focus-unavailable', 'console-focus-unconfirmed', 'invalid-console-focus',
])

export async function focusConsoleConversation(agent: Pick<ConsoleAgent, 'agentId' | 'runId'>, conversationId: number): Promise<AgentResult<{ conversationId: number }>> {
  const result = await request(consoleAgentUrl(agent.agentId) + '/focus', jsonInit('POST', { runId: agent.runId, conversationId }),
    (value): value is { conversationId: number } => {
      if (typeof value !== 'object' || value === null) return false
      const receipt = value as Record<string, unknown>
      return receipt.agentId === agent.agentId && receipt.runId === agent.runId && receipt.conversationId === conversationId
    })
  return result.kind === 'rejected' && !CONSOLE_FOCUS_REJECTIONS.has(result.code) ? { kind: 'unreachable' } : result
}

export async function delegationDecision(
  agent: Pick<ConsoleAgent, 'agentId' | 'runId'>, confirmationId: string, requestId: string,
  approved: boolean, decision?: { selection: DelegationSelection } | { feedback: string },
) {
  const target = { agentId: agent.agentId, runId: agent.runId, confirmationId }
  const url = `/api/workflow/launches/${encodeURIComponent(requestId)}`
  const result = await request(
    decision ? `${url}/commit` : `${url}?${new URLSearchParams(target)}`,
    decision && jsonInit('POST', { ...target, approved, ...decision }),
    (value): value is { kind: 'delegation'; requestId: string; confirmationId: string; approved: boolean } => {
      if (!value || typeof value !== 'object') return false
      const receipt = value as Record<string, unknown>
      return receipt.kind === 'delegation' && receipt.requestId === requestId &&
        receipt.confirmationId === confirmationId && receipt.approved === approved
    },
    true,
  )
  if (result.kind === 'rejected' && ['launch-unknown', 'launch-pending', 'console-approval-unconfirmed'].includes(result.code)) {
    return { kind: 'unreachable' } as const
  }
  return result
}

export function confirmConsoleOperation(agent: Pick<ConsoleAgent, 'agentId' | 'runId'>, confirmationId: string, approved: boolean) {
  return request(consoleAgentUrl(agent.agentId) + '/confirm', jsonInit('POST', {
    runId: agent.runId, confirmationId, approved,
  }),
    (value): value is { confirmationId: string; approved: boolean } => {
      if (!value || typeof value !== 'object') return false
      const receipt = value as Record<string, unknown>
      return receipt.agentId === agent.agentId && receipt.runId === agent.runId &&
        receipt.confirmationId === confirmationId && receipt.approved === approved
    })
}

export function operateConsoleAgent(agent: Pick<ConsoleAgent, 'agentId' | 'runId'>, operation: 'abort' | 'release') {
  const outcome = operation === 'abort' ? 'aborted' : 'released'
  return request(consoleAgentUrl(agent.agentId) + '/' + operation, jsonInit('POST', { runId: agent.runId }),
    (value): value is { outcome: typeof outcome } => {
      if (typeof value !== 'object' || value === null) return false
      const receipt = value as Record<string, unknown>
      return receipt.agentId === agent.agentId && receipt.runId === agent.runId && receipt.outcome === outcome
    })
}

export function observeConsoleAgents(agents: readonly ConsoleAgent[], receive: (runId: string, snapshot: ConsoleSnapshot) => void, reconnect: () => void) {
  const expectedRuns = new Map(agents.map(agent => [agent.agentId, agent.runId]))
  const query = new URLSearchParams({ ids: [...expectedRuns.keys()].join(',') })
  const url = consoleBase + '/events?' + query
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
      if (isConsoleSnapshot(value) && expectedRuns.get(value.agentId) === value.runId) receive(value.runId, value)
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

/** 读取同一次发起当前阶段；成功只在后端确认就绪与提交之后出现。 */
export function fetchAgentLaunch(launchId: string): Promise<AgentResult<AgentLaunch>> {
  return request(`/api/agents/${encodeURIComponent(launchId)}`, undefined, isAgentLaunch)
}

export type NativeRecordSelector = { agentId: string; sessionId: string; harness: 'omp' | 'pi' }

export type NativeSessionRecord = {
  sessionId: string
  harness: string
  cwd: string | null
  displayName: string
  sessionName?: string | null
  launchTitle?: string
  firstRecordedAt: number
  sessionFile?: string
  sourceTaskId?: string
  launchOptions?: HistoryLaunchOptions
}

export type HistoryLaunchOptions = {
  harness?: TaskSelection['harness'] | null
  suite?: string | null
  trigger?: {
    model?: TaskSelection['model'] | null
    thinking?: TaskSelection['thinking'] | null
    skill?: TaskSelection['skill']
    prompt?: string | null
  } | null
  dockId?: string | null
  quickTitle?: string | null
  input?: string | null
  skillArgs?: string
  sendInitialMessage?: boolean
  retro?: NativeRecordSelector | null
}

export type HistoryAgent = {
  agentId?: string
  root?: Pick<NativeSessionRecord, 'harness' | 'sessionId'>
  title: string
  harness?: string | null
  memo?: string
  firstRecordedAt: number
  records: NativeSessionRecord[]
}

export type HistoryPage = { sessions: HistoryAgent[]; page: number; pageSize: number; total: number; totalPages: number }

export async function fetchAgentHistory(selection: { page: number; q: string } | { agentId: string }, signal: AbortSignal): Promise<HistoryPage> {
  const query = new URLSearchParams()
  if ('agentId' in selection) {
    query.set('agentId', selection.agentId)
  } else {
    query.set('page', String(selection.page))
    if (selection.q) query.set('q', selection.q)
  }
  const response = await fetch(`/api/agents/history?${query}`, { signal, cache: 'no-store' })
  if (!response.ok) throw new Error(`HTTP ${response.status}`)
  return await response.json() as HistoryPage
}

export type HistoryDirectory = 'agent' | 'console'

export async function saveAgentMemo(directory: HistoryDirectory, agentId: string, memo: string): Promise<string> {
  const history = directory === 'console' ? consoleHistoryUrl : '/api/agents/history'
  const response = await fetch(history + '/memo', jsonInit('PUT', { agentId, memo }))
  if (!response.ok) throw new Error(`HTTP ${response.status}`)
  const body: unknown = await response.json()
  if (typeof body !== 'object' || body === null || !('agentId' in body) || body.agentId !== agentId || !('memo' in body) || typeof body.memo !== 'string') {
    throw new Error('unconfirmed memo response')
  }
  return body.memo
}

export type AgentResumeResult = {
  failed: boolean
  message: string
  stages?: string
}

export async function resumeAgent(record: NativeRecordSelector): Promise<AgentResumeResult> {
  const response = await fetch('/api/agents/resume', jsonInit('POST', record))
  const body: unknown = await response.json()
  if (typeof body !== 'object' || body === null || !('message' in body) || typeof body.message !== 'string') {
    throw new Error('unconfirmed response')
  }
  const outcome = 'outcome' in body ? body.outcome : undefined
  if (response.ok && outcome !== 'restored' && outcome !== 'unconfirmed') {
    throw new Error('unconfirmed outcome')
  }
  const start = 'harnessStartOutcome' in body ? body.harnessStartOutcome : undefined
  const admitted = outcome === 'restored' || ('stage' in body && body.stage === 'focus')
  const admission = admitted ? 'Agent 已接入' : start === 'not_started' ? '未接入'
    : 'admissionTimedOut' in body && body.admissionTimedOut === true ? 'Agent 接入超时' : 'Agent 接入未确认'
  const stages = start === 'started' || start === 'not_started' || start === 'unknown'
    ? `${startLabel(start)}；${admission}；恢复不重发初始指示。${'admissionTimedOut' in body && body.admissionTimedOut === true ? '请检查终端和 connect-argo 扩展。' : ''}` : undefined
  return { failed: !response.ok || outcome !== 'restored', message: body.message, stages }
}

export function startLabel(start?: HarnessStartOutcome) {
  return start === 'started' ? 'harness 已启动' : start === 'not_started' ? 'harness 未启动' : 'harness 启动未确认'
}

export type ChiefOpenResult =
  | { kind: 'absent' }
  | { kind: 'starting' }
  | { kind: 'console'; agent: ConsoleAgent }
  | { kind: 'located'; message: string }
  | { kind: 'unavailable'; agentId: string; message: string }

/** Resolve on every click; a different browser may have changed chief authority. */
export async function openChiefAgent(): Promise<ChiefOpenResult> {
  const response = await fetch('/api/chief', { cache: 'no-store' })
  if (!response.ok) throw new Error('unconfirmed authority')
  const body = await response.json()
  if (!body || !Object.hasOwn(body, 'current')) throw new Error('unconfirmed authority')
  if (body.current === null) return { kind: 'absent' }
  if (typeof body.current?.phase !== 'string') throw new Error('unconfirmed authority')
  if (body.current.phase !== 'registered') return { kind: 'starting' }
  if (body.current.target?.kind === 'pi-durable' && typeof body.current.target.agentId === 'string') {
    const active = await fetchActiveConsoleAgents()
    if (active.kind !== 'ok') throw new Error('unconfirmed console chief')
    const agent = active.value.agents.find(item => item.agentId === body.current.target.agentId)
    return agent ? { kind: 'console', agent }
      : { kind: 'unavailable', agentId: body.current.target.agentId, message: '当前 chief 不在线，请从 Console 历史恢复。' }
  }
  if (typeof body.current.agentId === 'string') {
    const reply = await fetch('/api/chief/locate', { method: 'POST' })
    const result: unknown = await reply.json()
    if (typeof result !== 'object' || result === null || !('message' in result) || typeof result.message !== 'string') {
      throw new Error('unconfirmed navigation')
    }
    if (!reply.ok) return { kind: 'unavailable', agentId: body.current.agentId, message: result.message }
    if ('outcome' in result && result.outcome === 'located') return { kind: 'located', message: result.message }
    throw new Error('unconfirmed navigation')
  }
  throw new Error('unconfirmed authority')
}
