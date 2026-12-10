import type { OrchestrateChat } from './chatController'

export type RunFileInput = { id: string; path: string }
export type RunPreflightInput = {
  managerTaskId: string
  zone: string
  userInput: string
  fileInputs?: RunFileInput[]
  parameters?: Record<string, Record<string, unknown>>
}
export type PreflightIssue = { code: string; target: 'map' | 'node' | 'bot' | 'task' | 'manager' | 'zone' | 'run-input'; message: string; nodeId?: string; botId?: string; taskId?: string; inputId?: string; callChain?: string[] }
type LaunchRejection = { kind: 'rejected'; message: string; issues: PreflightIssue[]; runId?: string }
export type RunPreflightResult = { kind: 'valid'; workspaceName: string } | LaunchRejection

type LaunchReply = { id?: string; code?: string; message?: string; issues?: PreflightIssue[]; workspaceName?: string; runId?: string }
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
  if (response.ok && typeof value?.workspaceName === 'string') return { kind: 'valid', workspaceName: value.workspaceName }
  const rejection = launchRejection(value)
  if (!response.ok && rejection) return rejection
  throw new Error(value?.message ?? `启动预检未取得有效响应：HTTP ${response.status}`)
}

export function preflightRun(file: string, input: RunPreflightInput): Promise<RunPreflightResult> {
  return validateLaunch(`${schedulerMapPath(file)}/preflight`, jsonRequest('POST', input))
}

export type MapLaunchPreview = { previewId: string; title: string; message: string; expiresAt: number }
export type MapLaunchResult = { kind: 'native'; runId: string } | { kind: 'orchestrate'; chat: OrchestrateChat }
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
  if (!('kind' in value) || value.kind !== 'orchestrate' || !('chat' in value) || !value.chat || typeof value.chat !== 'object') return false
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
