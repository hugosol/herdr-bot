import type { BotRevision } from './botController'

type MapVariable = {
  id: string
  description?: string
  default?: { path: string; dock_id?: string } | { text: string }
}
type MapInput = { variable: string; mode: 'file' | 'text'; required: boolean }
export type MapFileInput = MapInput & { id: string; description?: string }
type MapLaunchDefaults = { default_manager_task_id?: string; default_dock?: string }
type MapRules = MapLaunchDefaults & {
  variables: MapVariable[]
  inputs?: Record<string, MapInput>
  outputs?: Record<string, string>
}
type MapRulesDraft = MapRules & { revision: BotRevision }
export type NodeDock = string | { type: 'dynamic'; input_id?: string }
export type MapNode = {
  title: string
  bot_id: string
  manager_task_id?: string
  input_message: string
  skill_args?: string
  inputs?: Record<string, string>
  outputs?: Record<string, string>
  dock: NodeDock
  blocked_by: string[]
  auto_approved?: boolean
  auto_close?: boolean
  end_node?: boolean
}
export type WorkflowMap = MapRules & {
  group?: string | null
  title: string
  description: string
  nodes: Record<string, MapNode>
}

export function mapFileInputs(map: WorkflowMap): MapFileInput[] {
  const inputs = Object.entries(map.inputs ?? {})
  if (!inputs.length) return []
  const descriptions = new Map(map.variables.map(variable => [variable.id, variable.description]))
  return inputs.map(([id, input]) => ({ id, ...input, description: descriptions.get(input.variable) }))
}

/** Only a membership-only write may advance an open draft's optimistic revision. */
export function groupOnlyRevision(previous: BotRevision | null, next: BotRevision): boolean {
  if (!previous || previous.file !== next.file) return false
  try {
    const withoutGroup = (source: string) => {
      const value: unknown = JSON.parse(source)
      if (typeof value !== 'object' || value === null || Array.isArray(value)) return null
      const { group: _group, ...definition } = value as Record<string, unknown>
      return JSON.stringify(definition)
    }
    const before = withoutGroup(previous.original)
    return before !== null && before === withoutGroup(next.original)
  } catch { return false }
}

// JSON.parse silently keeps the last binding. Check keys in the validated source
// before switching to form mode or serializing a draft with its separate settings.
export function parseDefinitionJson(source: string, label: string): unknown {
  let value: unknown
  try { value = JSON.parse(source) }
  catch (error) { throw new Error(`${label} JSON 解析失败：${error instanceof Error ? error.message : '格式无效'}`) }
  const objects: Set<string>[] = []
  for (const [token, literal, colon] of source.matchAll(/("(?:[^"\\]|\\.)*")\s*(:?)|[{}]/g)) {
    if (token === '{') objects.push(new Set())
    else if (token === '}') objects.pop()
    else if (colon) {
      const keys = objects[objects.length - 1]
      const name: string = JSON.parse(literal)
      if (keys.has(name)) throw new Error(`${label} JSON 键重复：${name}`)
      keys.add(name)
    }
  }
  return value
}

async function writeDefinition<T>(url: string, payload: unknown, valid: (value: unknown) => value is T, label: string): Promise<T> {
  let response: Response
  let value: unknown
  try {
    response = await fetch(url, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(payload) })
    value = await response.json()
  } catch {
    throw new Error(`无法确认${label}结果：未取得有效响应。请先核实当前定义，不要盲目重复提交；不会自动重试。`)
  }
  if (!response.ok) {
    throw new Error(typeof value === 'object' && value !== null && 'message' in value && typeof value.message === 'string'
      ? value.message : `${label}失败：HTTP ${response.status}`)
  }
  if (!valid(value)) throw new Error(`无法确认${label}结果：响应无效。请先核实当前定义，不要盲目重复提交；不会自动重试。`)
  return value
}

function onlyFields<K extends string>(value: unknown, fields: readonly K[]): value is Partial<Record<K, unknown>> {
  return typeof value === 'object' && value !== null && !Array.isArray(value) && Object.keys(value).every(key => fields.includes(key as K))
}

function isName(value: unknown): value is string {
  return typeof value === 'string' && value.length > 0 && value.trim() === value
}

function stringList(value: unknown): value is string[] {
  return Array.isArray(value) && value.every(id => typeof id === 'string')
}

function bindings(value: unknown): boolean {
  return typeof value === 'object' && value !== null && !Array.isArray(value) && Object.entries(value).every(([name, variable]) => isName(name) && isName(variable))
}

function isVariable(value: unknown): boolean {
  if (!onlyFields(value, ['id', 'description', 'default']) || !isName(value.id) || ('description' in value && typeof value.description !== 'string')) return false
  if (!('default' in value)) return true
  const initial = value.default
  if (onlyFields(initial, ['text'])) return typeof initial.text === 'string'
  return onlyFields(initial, ['path', 'dock_id']) && typeof initial.path === 'string' && (!('dock_id' in initial) || typeof initial.dock_id === 'string')
}

const ruleKeys = ['variables', 'inputs', 'outputs', 'default_manager_task_id', 'default_dock']
function hasMapRules(value: Record<string, unknown>): boolean {
  return Array.isArray(value.variables) && value.variables.every(isVariable) &&
    (!('default_manager_task_id' in value) || isName(value.default_manager_task_id)) &&
    (!('default_dock' in value) || isName(value.default_dock)) &&
    (!('inputs' in value) || (typeof value.inputs === 'object' && value.inputs !== null && !Array.isArray(value.inputs) && Object.entries(value.inputs).every(([id, input]) =>
      isName(id) && onlyFields(input, ['variable', 'mode', 'required']) && isName(input.variable) && (input.mode === 'file' || input.mode === 'text') &&
      typeof input.required === 'boolean'))) &&
    (!('outputs' in value) || bindings(value.outputs))
}

export function nodeDockProblem(dock: unknown): string | null {
  if (typeof dock === 'string') return null
  if (!onlyFields(dock, ['type', 'input_id']) || dock.type !== 'dynamic') {
    return 'Dock 必须是固定 ID、手动动态 Dock 或输入驱动的动态 Dock。'
  }
  return 'input_id' in dock && !isName(dock.input_id) ? '请填写动态 Dock 的节点输入 ID。' : null
}

const nodeKeys = ['title', 'bot_id', 'manager_task_id', 'input_message', 'skill_args', 'inputs', 'outputs', 'dock', 'blocked_by', 'auto_approved', 'auto_close', 'end_node']
function isNode(node: unknown): boolean {
  return onlyFields(node, nodeKeys) &&
    typeof node.title === 'string' && typeof node.bot_id === 'string' && typeof node.input_message === 'string' &&
    (!('manager_task_id' in node) || typeof node.manager_task_id === 'string') && (!('skill_args' in node) || typeof node.skill_args === 'string') &&
    (!('inputs' in node) || bindings(node.inputs)) && (!('outputs' in node) || bindings(node.outputs)) &&
    !nodeDockProblem(node.dock) && stringList(node.blocked_by) &&
    ['auto_approved', 'auto_close', 'end_node'].every(key => !(key in node) || typeof node[key] === 'boolean')
}

const mapKeys = [...ruleKeys, 'title', 'group', 'description', 'nodes']
function isMap(value: unknown): value is WorkflowMap {
  return onlyFields(value, mapKeys) && hasMapRules(value) &&
    (!('group' in value) || isName(value.group)) && typeof value.title === 'string' && typeof value.description === 'string' &&
    typeof value.nodes === 'object' && value.nodes !== null && !Array.isArray(value.nodes) &&
    Object.entries(value.nodes).every(([name, node]) => isName(name) && isNode(node))
}

export type MapIssue = {
  code: string
  severity: 'error' | 'warning'
  target: string
  callChain?: string[]
  message: string
  suggestion?: string
  file?: string
  nodeId?: string
  botId?: string
  taskId?: string
  inputId?: string
  outputId?: string
  variableId?: string
  sources?: string[]
}
export type MapCheckResult = { valid: boolean; issues: MapIssue[] }

function isMapIssue(issue: unknown): issue is MapIssue {
  if (typeof issue !== 'object' || issue === null || Array.isArray(issue)) return false
  const item = issue as Partial<MapIssue>
  return (item.severity === 'error' || item.severity === 'warning') &&
    typeof item.code === 'string' && typeof item.target === 'string' && (!('callChain' in item) || stringList(item.callChain)) &&
    typeof item.message === 'string' && (!('suggestion' in item) || typeof item.suggestion === 'string') &&
    (['file', 'nodeId', 'botId', 'taskId', 'inputId', 'outputId', 'variableId'] as const).every(key => !(key in item) || typeof item[key] === 'string') &&
    (!('sources' in item) || stringList(item.sources))
}

export async function checkMap(file: string): Promise<MapCheckResult> {
  const response = await fetch(`/api/scheduler/maps/${encodeURIComponent(file)}/check`, { method: 'POST' })
  const value = await response.json()
  if (!response.ok) throw new Error(value?.message ?? `Map 检查失败：HTTP ${response.status}`)
  if (typeof value?.valid !== 'boolean' || !Array.isArray(value.issues) || !value.issues.every(isMapIssue)) throw new Error('Map 检查响应无效。')
  return value
}

function isCatalog(value: unknown): value is MapCatalog {
  return onlyFields(value, ['files', 'groups', 'titles']) && stringList(value.files) &&
    (!('groups' in value) || (typeof value.groups === 'object' && value.groups !== null && !Array.isArray(value.groups) && Object.values(value.groups).every(isName))) &&
    (!('titles' in value) || (typeof value.titles === 'object' && value.titles !== null && !Array.isArray(value.titles) && Object.values(value.titles).every(title => typeof title === 'string')))
}

export async function deleteMap(file: string): Promise<MapCatalog> {
  return writeDefinition(`/api/scheduler/maps/${encodeURIComponent(file)}/delete`, {}, isCatalog, 'Map 删除')
}

export async function loadNodeDraft(file: string, id: string | null): Promise<{ id: string; content: string; revision: BotRevision; create: boolean }> {
  const base = `/api/scheduler/maps/${encodeURIComponent(file)}/nodes`
  const response = await fetch(`${base}/${id === null ? 'new' : 'edit'}`, id === null ? undefined : {
    method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ id }),
  })
  const value = await response.json()
  if (!response.ok) throw new Error(value.message ?? `node 读取失败：HTTP ${response.status}`)
  return { ...value, content: JSON.stringify(value.content, null, 2) }
}

export async function saveNode(file: string, draft: { id: string; content: string; revision: BotRevision | null; create: boolean }): Promise<WorkflowMap> {
  return writeDefinition(`/api/scheduler/maps/${encodeURIComponent(file)}/nodes/save`, draft, isMap, 'node 保存')
}

export async function checkNodeDeletion(file: string, id: string): Promise<{ id: string; revision: BotRevision }> {
  const response = await fetch(`/api/scheduler/maps/${encodeURIComponent(file)}/nodes/check-delete`, {
    method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ id }),
  })
  const value = await response.json()
  if (!response.ok) throw new Error(value.message ?? `node 删除检查失败：HTTP ${response.status}`)
  return value
}

export async function deleteNode(file: string, target: { id: string; revision: BotRevision }): Promise<WorkflowMap> {
  return writeDefinition(`/api/scheduler/maps/${encodeURIComponent(file)}/nodes/delete`, target, isMap, 'node 删除')
}

export async function loadMapRules(file: string): Promise<MapRulesDraft> {
  const response = await fetch(`/api/scheduler/maps/${encodeURIComponent(file)}/inputs`)
  const value = await response.json()
  if (!response.ok) throw new Error(value?.message ?? `Map 公开规则读取失败：HTTP ${response.status}`)
  if (!value || !hasMapRules(value) || Object.keys(value).some(key => key !== 'revision' && !ruleKeys.includes(key)) || typeof value.revision?.file !== 'string' || typeof value.revision?.original !== 'string') throw new Error('Map 公开规则响应无效。')
  return value
}

export async function saveMapRules(file: string, draft: MapLaunchDefaults & { variables: unknown; inputs?: unknown; outputs?: unknown; revision: BotRevision }): Promise<WorkflowMap> {
  return writeDefinition(`/api/scheduler/maps/${encodeURIComponent(file)}/inputs`, draft, isMap, 'Map 公开规则保存')
}

export async function loadMapTitle(file: string): Promise<{ title: string; revision: BotRevision }> {
  const response = await fetch(`/api/scheduler/maps/${encodeURIComponent(file)}/title`)
  const value = await response.json()
  if (!response.ok) throw new Error(value.message ?? `Map 名称读取失败：HTTP ${response.status}`)
  if (typeof value.title !== 'string' || typeof value.revision?.file !== 'string' || typeof value.revision?.original !== 'string') throw new Error('Map 名称响应无效。')
  return value
}

export async function saveMapTitle(file: string, draft: { title: string; revision: BotRevision }): Promise<WorkflowMap> {
  return writeDefinition(`/api/scheduler/maps/${encodeURIComponent(file)}/title`, draft, isMap, 'Map 名称保存')
}

export async function loadMap(name: string, signal?: AbortSignal): Promise<WorkflowMap> {
  const response = await fetch(`/api/scheduler/maps/${encodeURIComponent(name)}`, { signal })
  const value = await response.json()
  if (!response.ok) throw Object.assign(new Error(typeof value?.message === 'string' ? value.message : `Map 读取失败：HTTP ${response.status}`), { status: response.status })
  if (!isMap(value)) throw new Error('Map 响应无效；请核实当前定义。')
  return value
}

export type MapCatalog = { files: string[]; titles?: Record<string, string>; groups?: Record<string, string> }

export async function updateMapGroup(id: string, group: string | null): Promise<BotRevision> {
  const response = await fetch(`/api/scheduler/maps/${encodeURIComponent(id)}/group`, { method: 'PATCH', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ group }) })
  const value = await response.json()
  if (!response.ok) throw new Error(value?.message ?? `分组保存失败：HTTP ${response.status}`)
  if (typeof value !== 'object' || value === null || (value.group ?? null) !== group || typeof value.revision?.file !== 'string' || typeof value.revision?.original !== 'string') throw new Error('无法确认分组保存结果：响应无效。请刷新核实。')
  return value.revision
}

export async function listMaps(signal?: AbortSignal): Promise<MapCatalog> {
  const response = await fetch('/api/scheduler/maps', { signal })
  const value: unknown = await response.json()
  if (!response.ok) {
    throw new Error(typeof value === 'object' && value !== null && 'message' in value && typeof value.message === 'string'
      ? value.message : `Map 目录读取失败：HTTP ${response.status}`)
  }
  if (!isCatalog(value)) throw new Error('Map 目录响应无效。')
  return value
}
