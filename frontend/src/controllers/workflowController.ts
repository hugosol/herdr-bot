import type { InputRule, OutputRule, WorkflowMap } from './schedulerController'
import type { AgentStartOutcome, DurableChat } from './chatController'

export type RunFileInput = { id: string; path: string }
export type RunPreflightInput = {
  managerTaskId: string
  zone: string
  userInput: string
  fileInputs?: RunFileInput[]
  githubExploration?: { githubUrl: string; parentDirectory: string }
}
export type PreflightIssue = { code: string; target: 'map' | 'node' | 'bot' | 'task' | 'manager' | 'zone' | 'run-input'; message: string; nodeId?: string; botId?: string; taskId?: string; inputId?: string; callChain?: string[] }
type LaunchRejection = { kind: 'rejected'; message: string; issues: PreflightIssue[]; runId?: string }
export type RunPreflightResult = { kind: 'valid'; workspaceName: string } | LaunchRejection

type LaunchReply = { id?: string; code?: string; message?: string; issues?: PreflightIssue[]; workspaceName?: string; runId?: string }
const schedulerMapPath = (file: string) => `/api/scheduler/maps/${encodeURIComponent(file)}`
const runPath = (id: string) => `/api/workflow/runs/${encodeURIComponent(id)}`

function jsonRequest(method: string, input: unknown): RequestInit {
  return { method, headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(input) }
}

function launchRejection(value: LaunchReply): LaunchRejection | undefined {
  if (value?.code === 'run-preflight-rejected' && Array.isArray(value.issues)) {
    return { kind: 'rejected', message: value.message ?? '启动预检未通过。', issues: value.issues, runId: value.runId }
  }
}

async function validateLaunch(url: string, command: RequestInit): Promise<RunPreflightResult> {
  const response = await fetch(url, command)
  const value: LaunchReply = await response.json()
  if (response.ok && typeof value?.workspaceName === 'string') return { kind: 'valid', workspaceName: value.workspaceName }
  const rejection = launchRejection(value)
  if (!response.ok && rejection) return rejection
  throw new Error(value?.message ?? `启动预检未取得有效响应：HTTP ${response.status}`)
}

export function preflightRun(file: string, input: RunPreflightInput): Promise<RunPreflightResult> {
  return validateLaunch(`${schedulerMapPath(file)}/preflight`, jsonRequest('POST', input))
}

export function validatePreparedRun(id: string): Promise<RunPreflightResult> {
  return validateLaunch(`${runPath(id)}/validate`, { method: 'POST' })
}

export type MapLaunchPreview = { previewId: string; title: string; message: string; expiresAt: number }
export type MapLaunchResult = { kind: 'native'; runId: string } | { kind: 'durable'; chat: DurableChat }
export type MapLaunchReceipt = { kind: 'accepted'; result: MapLaunchResult } | { kind: 'rejected' | 'uncertain'; message: string }

async function launchPreview(url: string, command: RequestInit): Promise<MapLaunchPreview | LaunchRejection> {
  const response = await fetch(url, command)
  const value = await response.json()
  if (response.ok && typeof value?.previewId === 'string' && value.previewId.length > 0 &&
      typeof value.title === 'string' && typeof value.message === 'string' && Number.isFinite(value.expiresAt)) return value
  const rejection = launchRejection(value)
  if (rejection) return rejection
  throw new Error(value?.message ?? '未取得有效发起预览；尚未请求批准或执行。')
}

export function previewMapLaunch(file: string, input: RunPreflightInput): Promise<MapLaunchPreview | LaunchRejection> {
  return launchPreview(`${schedulerMapPath(file)}/launch-preview`, jsonRequest('POST', input))
}

export function previewPreparedMapLaunch(id: string): Promise<MapLaunchPreview | LaunchRejection> {
  return launchPreview(`${runPath(id)}/launch-preview`, { method: 'POST' })
}

function isMapLaunchResult(value: unknown): value is MapLaunchResult {
  if (!value || typeof value !== 'object') return false
  if ('kind' in value && value.kind === 'native') return 'runId' in value && typeof value.runId === 'string' && value.runId.length > 0
  if (!('kind' in value) || value.kind !== 'durable' || !('chat' in value) || !value.chat || typeof value.chat !== 'object') return false
  const chat = value.chat as Record<string, unknown>
  return ['chatId', 'runId', 'name', 'model', 'thinking'].every(key => typeof chat[key] === 'string') &&
    Number.isSafeInteger(chat.conversationId) && (chat.conversationId as number) > 0 &&
    ['ready', 'aborting', 'releasing', 'release-unconfirmed', 'failed'].includes(String(chat.status))
}

async function mapLaunchReceipt(previewId: string, command?: RequestInit): Promise<MapLaunchReceipt> {
  try {
    const response = await fetch(`/api/workflow/launches/${encodeURIComponent(previewId)}${command ? "/commit" : ""}`, command)
    const value = await response.json()
    if (response.ok && isMapLaunchResult(value)) return { kind: 'accepted', result: value }
    if (!response.ok && typeof value?.code === 'string' && typeof value.message === 'string') {
      return { kind: !command || value.code === 'launch-pending' || value.code === 'launch-unknown' || response.status >= 500 ? 'uncertain' : 'rejected', message: value.message }
    }
  } catch { /* The request may already have been accepted; query its original identity. */ }
  return { kind: 'uncertain', message: '未确认启动结果；不会自动重发。请按原发起身份核实结果。' }
}

export function commitMapLaunch(previewId: string): Promise<MapLaunchReceipt> {
  return mapLaunchReceipt(previewId, jsonRequest('POST', { approved: true }))
}

export function queryMapLaunch(previewId: string): Promise<MapLaunchReceipt> {
  return mapLaunchReceipt(previewId)
}

export type ChatReference = { chatId: string; workspaceId: string; tabId: string; paneId: string; agentName: string }
export type FileAddress = { id: string; path: string }
export type ScriptLifecycle = { status: 'running'; startedAt: number } | { status: 'succeeded'; startedAt: number; endedAt: number } | { status: 'failed'; startedAt: number; endedAt: number; failure: unknown }
type ExecutionFiles = { id: string; zone: string; zoneId?: string; inputRule: InputRule[] | null; outputRule: OutputRule[] | null; inputs: FileAddress[] | null; autoApproved: boolean; approved: boolean; approvalSource: 'auto' | 'manual' | null; autoClose?: boolean; endNode?: boolean }
export type Execution = ExecutionFiles & ({ kind: 'typescript'; script: string; lifecycle: ScriptLifecycle; taskId?: never; agent?: never; chat?: never; childRunId?: never } | { kind: 'rust_script'; rustScript: string; lifecycle: ScriptLifecycle; taskId?: never; agent?: never; chat?: never; childRunId?: never } | { kind?: never; taskId: string; agent: 'omp' | 'pi'; chat: ChatReference | null; childRunId?: string })
export type LaunchEffects = {
  recordsInitialized: boolean
  childRunId?: string | null
  childRecordsInitialized: boolean
  workspaceId: string | null
  tabId: string | null
  paneId: string | null
  agentName: string | null
  agentStarted: boolean
  agentStartOutcome?: AgentStartOutcome
  sessionId: string | null
  chatId?: string | null
  associationSaved: boolean
  inputAttempted: boolean
  inputSubmitted: boolean
  inputOutcome?: 'submitted' | 'rejected' | 'unknown'
}
export type Failure = { stage: string; message: string; effects?: LaunchEffects }
export type NodeState = {
  status: string
  execution: Execution | null
  failure: Failure | null
  autoCloseFailure?: { code: string; message: string }
  completion: { id: string; at: number; actor: ChatReference; reason: string } | null
  previousExecutions: { execution: Execution | null; failure: Failure | null }[]
}
export type Run = { id: string; name?: string; map: string; createdAt: number; managerTaskId: string; zone: string; managerZoneId?: string; zoneBindings?: Record<string, string>; workspaceName: string; mapInput: { runInput: string; files: FileAddress[] }; mapOutput: { files: FileAddress[] }; inputsReady?: boolean; finished?: { reason?: 'handed-to-user' }; status: string; manager: ChatReference | null; nodes: Record<string, NodeState> }
export type Report = { id: string; at: number; nodeId: string; executionId: string; body: string; from: ChatReference | null; source?: { kind: 'typescript'; script: string } | { kind: 'rust_script'; rustScript: string }; to: ChatReference; canComplete?: boolean; outputs: FileAddress[] }
type PreparationOrigin = { kind: 'scheduler' } | { kind: 'trigger'; triggerId: string } | { kind: 'chief'; delegationId: string } | { kind: 'child'; parent: { runId: string; nodeId: string; executionId: string } }
export type Preparation = { id: string; map: string; createdAt: number; mapPath: string; mode: 'manual' | 'automatic'; origin: PreparationOrigin; launchOptions: RunPreflightInput }
export type PreparedRunDetail = { id: string; kind: 'prepared'; managed: false; preparation: Preparation }
type ExecutionEntry<R> = { id: string; kind: 'execution'; managed: boolean; readError: string | null; run: R | null }
export type ExecutionRunDetail = ExecutionEntry<Run> & { startupError: Failure | null; reports: Report[]; pendingReports: Record<string, string> }
export type RunDetail = ExecutionRunDetail | PreparedRunDetail
export type ExecutionRunEntry = ExecutionEntry<{ name?: string; map: string; createdAt: number; status: string; nodes: Record<string, { status: string }> }>
export type RunEntry = ExecutionRunEntry | PreparedRunDetail

export function prepareRun(file: string, input: RunPreflightInput): Promise<PreparedRunDetail> {
  return readJSON(`${schedulerMapPath(file)}/prepare`, jsonRequest('POST', input))
}

export function savePreparedLaunchOptions(id: string, input: RunPreflightInput): Promise<PreparedRunDetail> {
  return readJSON(`${runPath(id)}/launch-options`, jsonRequest('PUT', input))
}

async function readJSON<T>(url: string, init?: RequestInit): Promise<T> {
  const response = await fetch(url, init)
  const value = await response.json()
  if (!response.ok) throw new Error(value.message ?? `查询失败：HTTP ${response.status}`)
  return value
}

export async function listRuns(): Promise<{ runs: RunEntry[]; pollIntervalSeconds: number }> {
  return await readJSON('/api/workflow/runs')
}

export async function loadRun(id: string): Promise<RunDetail> {
  return await readJSON(`/api/workflow/runs/${encodeURIComponent(id)}`)
}

export async function loadRunMap(id: string): Promise<WorkflowMap> {
  return await readJSON(`/api/workflow/runs/${encodeURIComponent(id)}/map`)
}

export async function locateRunChat(id: string, executionId?: string): Promise<string> {
  const response = await fetch(`/api/workflow/runs/${encodeURIComponent(id)}/locate`, {
    method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ executionId }),
  })
  const value = await response.json()
  if (!response.ok || value?.outcome !== 'located' || typeof value.message !== 'string') {
    throw new Error(typeof value?.message === 'string' ? value.message : '无法确认所选 Run Chat 已聚焦。')
  }
  return value.message
}

export async function renameRun(id: string, name: string): Promise<ExecutionRunDetail> {
  const response = await fetch(`/api/workflow/runs/${encodeURIComponent(id)}`, {
    method: 'PATCH', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ name }),
  })
  const value = await response.json()
  if (!response.ok) throw new Error(value.message ?? `重命名失败：HTTP ${response.status}`)
  return value
}
