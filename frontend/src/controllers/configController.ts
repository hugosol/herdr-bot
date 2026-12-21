import { configLabel, configTree, pathSegments, type ConfigEntry, type ConfigNodes } from '../config/configTree'
import { isTaskIssue, type TaskIssue } from './taskController'

type ConfigDocument = { path: string; entries: ConfigEntry[]; error: string | null }
type ConfigFile = { path: string; nodes: ConfigNodes; error: string | null }
type SourceComparison = {
  localFile: string
  local: string | null
  overridden: boolean
  conflict: boolean
  required: boolean
} & (
  | { state: 'effective'; effective: string }
  | { state: 'unset' | 'dependency' | 'invalid' | 'inactive' | 'missing'; effective: null }
)
type Diagnostic = {
  kind: string
  key: string
  message: string
  sources: [source: string, value: string][]
}
type SourceDiagnostic = Diagnostic & { kind: 'source'; comparison: SourceComparison }
export type ConfigDiagnostic = SourceDiagnostic | (Diagnostic & { comparison?: never })
export type SourceTree = Map<string, { item?: SourceDiagnostic; children?: SourceTree }>
export type ConfigSnapshot = {
  files: ConfigFile[]
  blockers: ConfigDiagnostic[]
  diagnostics: ConfigDiagnostic[]
  sources: SourceTree
  sourceCount: number
  taskIssues: TaskIssue[]
}

// A conflicting declaration can be both a value and the parent of other keys.
function addSource(tree: SourceTree, item: SourceDiagnostic) {
  const path = pathSegments(item.key)
  for (const [index, key] of path.entries()) {
    const label = configLabel(key)
    const node = tree.get(label) ?? {}
    tree.set(label, node)
    if (index === path.length - 1) node.item = item
    else tree = node.children ??= new Map()
  }
}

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

function isComparison(value: unknown): value is SourceComparison {
  return value !== null && typeof value === 'object' &&
    'localFile' in value && typeof value.localFile === 'string' &&
    'local' in value && (value.local === null || typeof value.local === 'string') &&
    'overridden' in value && typeof value.overridden === 'boolean' &&
    'conflict' in value && typeof value.conflict === 'boolean' &&
    'required' in value && typeof value.required === 'boolean' &&
    'state' in value && 'effective' in value && (value.state === 'effective'
      ? typeof value.effective === 'string'
      : value.effective === null && (value.state === 'unset' || value.state === 'dependency' ||
        value.state === 'invalid' || value.state === 'inactive' || value.state === 'missing'))
}

function isDiagnostic(value: unknown): value is ConfigDiagnostic {
  return value !== null && typeof value === 'object' &&
    'kind' in value && typeof value.kind === 'string' &&
    'key' in value && typeof value.key === 'string' &&
    'message' in value && typeof value.message === 'string' &&
    (value.kind === 'source' ? 'comparison' in value && isComparison(value.comparison) : !('comparison' in value)) &&
    'sources' in value && Array.isArray(value.sources) && value.sources.every(pair =>
      Array.isArray(pair) && pair.length === 2 && typeof pair[0] === 'string' && typeof pair[1] === 'string')
}

async function requestConfig(endpoint: 'mode' | 'source', signal?: AbortSignal): Promise<unknown> {
  let response: Response
  try {
    response = await fetch(`/api/config/${endpoint}`, { signal, cache: 'no-store', redirect: 'error' })
  } catch {
    throw new Error('无法读取配置。')
  }
  if (!response.ok) throw new Error(`配置读取失败：HTTP ${response.status}`)
  return response.json().catch(() => null)
}

export async function loadConfigMode(): Promise<'normal' | 'config-only'> {
  const value = await requestConfig('mode')
  if (value === null || typeof value !== 'object' || !('mode' in value) ||
    (value.mode !== 'normal' && value.mode !== 'config-only')) {
    throw new Error('启动模式无效。')
  }
  return value.mode
}

export async function loadConfig(signal: AbortSignal): Promise<ConfigSnapshot> {
  const value = await requestConfig('source', signal)
  if (value === null || typeof value !== 'object' || !('files' in value) ||
    !Array.isArray(value.files) || !value.files.every(isFile) || !('diagnostics' in value) ||
    !Array.isArray(value.diagnostics) || !value.diagnostics.every(isDiagnostic) || !('taskIssues' in value) ||
    !Array.isArray(value.taskIssues) || !value.taskIssues.every(isTaskIssue)) {
    throw new Error('配置响应无效。')
  }
  const blockers: ConfigDiagnostic[] = []
  const diagnostics: ConfigDiagnostic[] = []
  const sources: SourceTree = new Map()
  let sourceCount = 0
  for (const item of value.diagnostics) {
    if (item.kind === 'required') blockers.push(item)
    else if (item.comparison) {
      addSource(sources, item)
      sourceCount++
    } else diagnostics.push(item)
  }
  return {
    files: value.files.map(file => ({ path: file.path, nodes: configTree(file.entries), error: file.error })),
    blockers, diagnostics, sources, sourceCount,
    taskIssues: value.taskIssues,
  }
}
