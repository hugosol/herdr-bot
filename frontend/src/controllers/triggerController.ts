export type TriggerItem = { index: number; definition: unknown; error: string | null }

function isItem(value: unknown): value is TriggerItem {
  return typeof value === 'object' && value !== null &&
    'index' in value && typeof value.index === 'number' && Number.isInteger(value.index) && value.index >= 0 &&
    'definition' in value && 'error' in value && (value.error === null || typeof value.error === 'string')
}

export type TriggerDocument = { revision: string; items: TriggerItem[] }

export class TriggerRejection extends Error {
  constructor(readonly code: string, message: string) { super(message) }
}

async function request(action: string, label: string, init?: RequestInit): Promise<unknown> {
  let response: Response
  try {
    response = await fetch(`/api/triggers${action}`, init)
  } catch {
    throw new Error(action === '' ? '无法读取 Trigger 配置。' : `无法确认 Trigger ${label}结果；请先核实当前配置。`)
  }
  const value: unknown = await response.json().catch(() => null)
  if (!response.ok) {
    if (typeof value === 'object' && value !== null && 'message' in value && typeof value.message === 'string') {
      throw new TriggerRejection('code' in value && typeof value.code === 'string' ? value.code : '', value.message)
    }
    throw new Error(`Trigger ${label}失败：HTTP ${response.status}`)
  }
  return value
}

function readDocument(value: unknown): TriggerDocument {
  if (value === null || typeof value !== 'object' || !('revision' in value) || typeof value.revision !== 'string' ||
    !('items' in value) || !Array.isArray(value.items) || !value.items.every(isItem)) {
    throw new Error('Trigger 配置响应无效。')
  }
  return { revision: value.revision, items: value.items }
}

function jsonPost(body: unknown): RequestInit {
  return { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) }
}

export async function loadTriggerDocument(signal: AbortSignal): Promise<TriggerDocument> {
  return readDocument(await request('', '配置读取', { signal }))
}

export async function saveTrigger(input: { revision: string; index?: number; definition: object }): Promise<TriggerDocument> {
  return readDocument(await request('/save', '规则保存', jsonPost(input)))
}

export async function deleteTrigger(input: { revision: string; index: number }): Promise<TriggerDocument> {
  return readDocument(await request('/delete', '规则删除', jsonPost(input)))
}

export async function reloadTriggers(): Promise<TriggerDocument> {
  return readDocument(await request('/reload', '规则重载', jsonPost({})))
}

