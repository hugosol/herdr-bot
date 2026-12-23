import type { ConsoleAgent } from './agentController'

export type MapTextInputs = Record<string, string>

export function isMapTextInputs(value: unknown): value is MapTextInputs {
  return typeof value === 'object' && value !== null && !Array.isArray(value) && Object.values(value).every(text => typeof text === 'string')
}

export type RunFileInput = { id: string; path: string }
export type RunPreflightInput = {
  managerTaskId: string
  dock: string
  userInput: string
  fileInputs?: RunFileInput[]
  parameters?: MapTextInputs
}
export type PreflightIssue = { code: string; target: 'map' | 'node' | 'bot' | 'task' | 'manager' | 'dock' | 'file' | 'run-input'; message: string; nodeId?: string; botId?: string; taskId?: string; inputId?: string; variableId?: string; callChain?: string[] }
type LaunchRejection = { kind: 'rejected'; message: string; issues: PreflightIssue[]; runId?: string }
export type RunPreflightResult = { kind: 'valid' } | LaunchRejection

type LaunchReply = { id?: string; code?: string; message?: string; issues?: PreflightIssue[]; valid?: boolean; runId?: string }
const schedulerMapPath = (file: string) => `/api/scheduler/maps/${encodeURIComponent(file)}`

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
  if (response.ok && value?.valid === true) return { kind: 'valid' }
  const rejection = launchRejection(value)
  if (!response.ok && rejection) return rejection
  throw new Error(value?.message ?? `启动预检未取得有效响应：HTTP ${response.status}`)
}

export function preflightRun(file: string, input: RunPreflightInput): Promise<RunPreflightResult> {
  return validateLaunch(`${schedulerMapPath(file)}/preflight`, jsonRequest('POST', input))
}

export type MapLaunchPreview = { previewId: string; title: string; message: string; expiresAt: number }
export type MapLaunchResult = { kind: 'native'; runId: string } | { kind: 'console'; agent: ConsoleAgent }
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

function isMapLaunchResult(value: unknown): value is MapLaunchResult {
  if (!value || typeof value !== 'object') return false
  if ('kind' in value && value.kind === 'native') return 'runId' in value && typeof value.runId === 'string' && value.runId.length > 0
  if (!('kind' in value) || value.kind !== 'console' || !('agent' in value) || !value.agent || typeof value.agent !== 'object') return false
  const agent = value.agent as Record<string, unknown>
  return ['agentId', 'runId', 'name', 'model', 'thinking'].every(key => typeof agent[key] === 'string') &&
    Number.isSafeInteger(agent.conversationId) && (agent.conversationId as number) > 0 &&
    ['ready', 'aborting', 'releasing', 'release-unconfirmed', 'failed'].includes(String(agent.status))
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
