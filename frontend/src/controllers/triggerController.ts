export type TriggerItem = { index: number; definition: unknown; error: string | null }

function isItem(value: unknown): value is TriggerItem {
  return typeof value === 'object' && value !== null &&
    'index' in value && typeof value.index === 'number' && Number.isInteger(value.index) && value.index >= 0 &&
    'definition' in value && 'error' in value && (value.error === null || typeof value.error === 'string')
}

export async function listTriggers(signal: AbortSignal): Promise<TriggerItem[]> {
  let response: Response
  try {
    response = await fetch('/api/triggers', { signal })
  } catch {
    throw new Error('无法读取 Trigger 配置。')
  }
  const value: unknown = await response.json().catch(() => null)
  if (!response.ok) {
    throw new Error(typeof value === 'object' && value !== null && 'message' in value && typeof value.message === 'string'
      ? value.message : `Trigger 配置读取失败：HTTP ${response.status}`)
  }
  if (typeof value !== 'object' || value === null || !('items' in value) || !Array.isArray(value.items) || !value.items.every(isItem)) {
    throw new Error('Trigger 配置响应无效。')
  }
  return value.items
}
