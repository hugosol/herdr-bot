import { configTree, type ConfigEntry, type ConfigNodes } from '../config/configTree'

type ConfigDocument = { path: string; entries: ConfigEntry[]; error: string | null }
export type ConfigFile = { path: string; nodes: ConfigNodes; error: string | null }

function isEntry(value: unknown): value is ConfigEntry {
  return value !== null && typeof value === 'object' &&
    'key' in value && typeof value.key === 'string' && 'value' in value
}

function isFile(value: unknown): value is ConfigDocument {
  return value !== null && typeof value === 'object' &&
    'path' in value && typeof value.path === 'string' &&
    'entries' in value && Array.isArray(value.entries) && value.entries.every(isEntry) &&
    'error' in value && (value.error === null || typeof value.error === 'string')
}

export async function loadConfig(signal: AbortSignal): Promise<ConfigFile[]> {
  let response: Response
  try {
    response = await fetch('/api/config/source', { signal })
  } catch {
    throw new Error('无法读取配置。')
  }
  if (!response.ok) throw new Error(`配置读取失败：HTTP ${response.status}`)
  const value: unknown = await response.json().catch(() => null)
  if (value === null || typeof value !== 'object' || !('files' in value) ||
    !Array.isArray(value.files) || !value.files.every(isFile)) {
    throw new Error('配置响应无效。')
  }
  return value.files.map(file => ({ path: file.path, nodes: configTree(file.entries), error: file.error }))
}
