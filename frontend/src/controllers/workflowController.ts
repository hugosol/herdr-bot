import type { ConsoleAgent } from './agentController'
import type { Task } from './taskController'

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
export type MapLaunchInput = RunPreflightInput & {
  expectedMapSource: string
  expectedManagerTask: Task
}
export type PreflightIssue = { code: string; target: 'map' | 'node' | 'bot' | 'task' | 'manager' | 'dock' | 'file' | 'run-input'; message: string; nodeId?: string; botId?: string; taskId?: string; inputId?: string; variableId?: string; callChain?: string[] }
type LaunchRejection = { kind: 'rejected'; code: string; message: string; issues?: PreflightIssue[]; runId?: string }
export type MapLaunchResult = { kind: 'native'; runId: string } | { kind: 'console'; agent: ConsoleAgent }
type MapLaunchReceipt = { kind: 'accepted'; result: MapLaunchResult } | LaunchRejection | { kind: 'uncertain'; message: string }

function post(input: unknown): RequestInit {
  return { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(input) }
}

export async function previewMapLaunch(file: string, input: MapLaunchInput & { quickTitle?: string }): Promise<{ previewId: string } | LaunchRejection> {
  const response = await fetch(`/api/scheduler/maps/${encodeURIComponent(file)}/launch-preview`, post(input))
  const value = await response.json()
  if (response.ok && typeof value?.previewId === 'string' && value.previewId.length > 0 &&
      typeof value.title === 'string' && typeof value.message === 'string' && value.expiresAt === null) return value
  if (!response.ok && typeof value?.code === 'string' && typeof value.message === 'string') {
    return { kind: 'rejected', code: value.code, message: value.message, issues: value.issues, runId: value.runId }
  }
  throw new Error('未取得有效发起配置，尚未提交发起请求。')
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
    const response = await fetch(`/api/workflow/launches/${encodeURIComponent(previewId)}${command ? '/commit' : ''}`, command)
    const value = await response.json()
    if (response.ok && isMapLaunchResult(value)) return { kind: 'accepted', result: value }
    if (!response.ok && typeof value?.code === 'string' && typeof value.message === 'string') {
      if (response.status >= 500 || value.code === 'launch-pending' || value.code === 'launch-unknown' ||
          (!command && !['launch-preview-stale', 'launch-preview-expired', 'launch-not-approved', 'run-preflight-rejected'].includes(value.code))) {
        return { kind: 'uncertain', message: value.message }
      }
      return { kind: 'rejected', code: value.code, message: value.message, issues: value.issues, runId: value.runId }
    }
  } catch { /* The request may already have been accepted; query its original identity. */ }
  return { kind: 'uncertain', message: '未确认启动结果；不会自动重发。请按原发起身份核实结果。' }
}

export function commitMapLaunch(previewId: string): Promise<MapLaunchReceipt> {
  return mapLaunchReceipt(previewId, post({ approved: true }))
}

export function queryMapLaunch(previewId: string): Promise<MapLaunchReceipt> {
  return mapLaunchReceipt(previewId)
}
