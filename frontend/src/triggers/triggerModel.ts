import { botKind, botTaskUse, listBots, type Bot, type BotKind } from '../controllers/botController'
import { listMaps, type MapCatalog } from '../controllers/schedulerController'
import { fetchTasks, type Task, type TaskOptions } from '../controllers/taskController'
import type { TriggerItem } from '../controllers/triggerController'
import { isMapTextInputs, type MapTextInputs } from '../controllers/workflowController'
import { agentTaskSelection, type AgentLaunchOptions } from '../agents/AgentLaunchFields'
import { fetchDocks, type DockRegistration } from '../controllers/dockController'

export type TriggerCondition = { type: 'startup' } | { type: 'once'; at: string } | { type: 'cron'; expression: string; time_zone: string }
export type TriggerFile = { id: string; dock_id: string; path: string }
export type TaskLaunchSnapshot = Pick<AgentLaunchOptions, 'model' | 'thinking' | 'prompt' | 'sendInitialMessage'> & (
  | (Pick<AgentLaunchOptions, 'suite' | 'skill'> & { harness: 'omp' | 'pi' })
  | { harness: 'pi-durable' }
)

type Inputs = { dock_id: string; input: string; file_inputs: TriggerFile[] }
export type TaskSnapshot = Inputs & { type: 'task'; task_id: string; launch: TaskLaunchSnapshot }
export type MapSnapshot = Inputs & { type: 'map'; map_file: string; manager_task_id: string; parameters?: MapTextInputs }
export type Snapshot = TaskSnapshot | MapSnapshot | (Inputs & { type: 'script'; script: string })
export type CallBot = { type: 'call_bot'; bot_id: string; snapshot: Snapshot }
export type TriggerAction = CallBot | { type: 'send_message'; input: string }
export type DraftAction = TriggerAction | { type: 'call_bot'; kind: BotKind | ''; bot_id: ''; snapshot: null }
export const emptyAction: DraftAction = { type: 'call_bot', kind: '', bot_id: '', snapshot: null }

export type Trigger = {
  index: number
  id: string | undefined
  name: string
  title: string
  status: 'enabled' | 'disabled' | 'invalid'
  condition: TriggerCondition | null
  definition: Record<string, unknown> | null
  action: TriggerAction | null
  invalid: boolean
}

function object(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
}

function isCondition(value: unknown): value is TriggerCondition {
  return object(value) && (value.type === 'startup' || (value.type === 'once' && typeof value.at === 'string') ||
    (value.type === 'cron' && typeof value.expression === 'string' && typeof value.time_zone === 'string'))
}

function isLaunch(value: unknown): value is TaskLaunchSnapshot {
  if (!object(value)) return false
  const { harness, suite, model, thinking, skill, prompt, sendInitialMessage } = value
  return typeof model === 'string' && typeof thinking === 'string' && typeof prompt === 'string' &&
    (sendInitialMessage === undefined || typeof sendInitialMessage === 'boolean') &&
    (harness === 'pi-durable' || ((harness === 'omp' || harness === 'pi') && (suite === null || typeof suite === 'string') &&
      (skill === null || typeof skill === 'string')))
}

function isAction(value: unknown): value is TriggerAction {
  if (!object(value)) return false
  if (value.type === 'send_message') return !('target' in value) && typeof value.input === 'string'
  const s = value.snapshot
  if (value.type !== 'call_bot' || typeof value.bot_id !== 'string' || !object(s) ||
    typeof s.dock_id !== 'string' || typeof s.input !== 'string' || !Array.isArray(s.file_inputs) ||
    !s.file_inputs.every(f => object(f) && typeof f.id === 'string' && typeof f.dock_id === 'string' && typeof f.path === 'string')) return false
  switch (s.type) {
    case 'task': return typeof s.task_id === 'string' && isLaunch(s.launch)
    case 'script': return typeof s.script === 'string'
    case 'map': return typeof s.map_file === 'string' && typeof s.manager_task_id === 'string' &&
      (s.parameters === undefined || isMapTextInputs(s.parameters))
    default: return false
  }
}

export function readTrigger({ index, definition, error }: TriggerItem): Trigger {
  const raw = object(definition) ? definition : null
  const id = typeof raw?.id === 'string' && raw.id.trim() ? raw.id : undefined
  const name = typeof raw?.name === 'string' ? raw.name.trim() : ''
  const condition = isCondition(raw?.condition) ? raw.condition : null
  const action = isAction(raw?.action) ? raw.action : null
  const invalid = error !== null || !id || !condition || !action || (condition.type === 'startup' && action.type === 'send_message')
  return {
    index, id, name, title: name || id || `配置项 ${index + 1}`, invalid,
    status: invalid ? 'invalid' : raw?.enabled === true ? 'enabled' : 'disabled',
    definition: invalid ? null : raw, condition, action,
  }
}

export type TriggerMetadata = {
  bots: ReadonlyMap<string, Bot>
  tasks: ReadonlyMap<string, Task>
  maps: MapCatalog | null
  taskOptions: TaskOptions | null
  docks: DockRegistration[] | null
  errors: string[]
}

export async function readTriggerMetadata(snapshot: Snapshot | null, editing: boolean, signal: AbortSignal): Promise<TriggerMetadata | null> {
  const errors: string[] = []
  const bots = new Map<string, Bot>()
  const tasks = new Map<string, Task>()
  try {
    for (const bot of (await listBots(signal)).bots) bots.set(bot.id, bot)
  } catch (error) {
    errors.push(error instanceof Error ? error.message : '共享 Bot 目录读取失败。')
  }
  if (signal.aborted) return null
  // A Bot can have been rebound since the snapshot was saved.
  const kinds = new Set(editing ? Array.from(bots.values(), botKind) : [])
  if (snapshot) kinds.add(snapshot.type)
  const [taskResult, maps, docks] = await Promise.all([
    kinds.has('task') || kinds.has('map') ? fetchTasks() : null,
    kinds.has('map') ? listMaps(signal).catch(error => {
      errors.push(error instanceof Error ? error.message : 'Map 目录读取失败。')
      return null
    }) : null,
    editing ? fetchDocks() : null,
  ])
  if (taskResult?.kind === 'ok') {
    for (const task of taskResult.tasks) tasks.set(task.id, task)
  } else if (taskResult) errors.push(taskResult.kind === 'rejected' ? taskResult.message : 'Task 列表读取失败。')
  if (docks && docks.kind !== 'ok') errors.push(docks.kind === 'rejected' ? docks.message : '无法读取已登记 Dock。')
  return { bots, tasks, maps, taskOptions: taskResult?.kind === 'ok' ? taskResult.options : null,
    docks: docks?.kind === 'ok' ? docks.docks : null, errors }
}

export function eligibleBot(bot: Bot, metadata: TriggerMetadata, kind: BotKind): boolean {
  if (botKind(bot) !== kind) return false
  switch (kind) {
    case 'task': return botTaskUse(metadata.tasks.get(bot.task_id ?? '')) !== null
    case 'map': return metadata.maps?.files.includes(bot.map_file ?? '') ?? false
    case 'script': return true
  }
}

// Only a deliberate selection initializes defaults. Reading a rule never rebuilds its snapshot.
export function selectBot(bot: Bot, metadata: TriggerMetadata): CallBot {
  const common: Inputs = { dock_id: '', input: '', file_inputs: [] }
  let snapshot: Snapshot
  if (bot.task_id) {
    const task = metadata.tasks.get(bot.task_id)!
    const { harness, suite, skill, model, thinking } = agentTaskSelection(task)
    const fields = { model, thinking, prompt: task.prompt }
    snapshot = { ...common, type: 'task', task_id: task.id, dock_id: task.defaultDock ?? '',
      launch: harness === 'pi-durable' ? { ...fields, harness } : { ...fields, harness, suite, skill } }
  } else if (bot.map_file) {
    snapshot = { ...common, type: 'map', map_file: bot.map_file, manager_task_id: '' }
  } else {
    snapshot = { ...common, type: 'script', script: bot.script! }
  }
  return { type: 'call_bot', bot_id: bot.id, snapshot }
}

export function taskName(id: string, metadata: TriggerMetadata | null) {
  return metadata?.tasks.get(id)?.name || (metadata ? `${id}（不可用）` : id)
}

export function mapName(file: string, metadata: TriggerMetadata | null) {
  if (metadata && !metadata.maps?.files.includes(file)) return `${file}（不可用）`
  return metadata?.maps?.titles?.[file] || file
}
