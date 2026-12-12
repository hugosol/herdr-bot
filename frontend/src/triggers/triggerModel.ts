import { listBots, type Bot } from '../controllers/botController'
import { listMaps, type MapCatalog } from '../controllers/schedulerController'
import { fetchTasks, type Task, type TaskOptions } from '../controllers/taskController'
import type { TriggerItem } from '../controllers/triggerController'
import type { ChatLaunchOptions } from '../chats/ChatLaunchFields'
import { fetchZones, type ZoneRegistration } from '../controllers/zoneController'

export type TriggerCondition = { type: 'startup' } | { type: 'once'; at: string } | { type: 'cron'; expression: string; time_zone: string }
export const CONDITION_NAMES = { startup: '后端启动', once: '指定时间', cron: 'Cron 定时' }
export type TriggerFile = { id: string; zone_id: string; path: string }
export type TaskLaunchSnapshot = (ChatLaunchOptions & { agent: 'omp' | 'pi' }) |
  (Pick<ChatLaunchOptions, 'model' | 'thinking' | 'prompt' | 'chatNameRule' | 'sendInitialMessage'> & { agent: 'pi-durable' })
export type MessageTarget = { type: 'current_chief' } | { type: 'chat'; chat_id: string }
export type SendMessage = { type: 'send_message'; target: MessageTarget; input: string }
export type BotAction = { kind: 'bot'; botId?: string; managerId?: string; zone?: string; input?: string; files: TriggerFile[]; launch?: TaskLaunchSnapshot; parameters?: Record<string, Record<string, unknown>> }
export type TriggerAction = BotAction | { kind: 'message'; target?: MessageTarget; input?: string }
export type BotKind = 'task' | 'map' | 'script'
export const BOT_KIND_NAMES = { task: 'Task', map: 'Map', script: 'Script' }

export type CallBot = {
  type: 'call_bot'; bot_id: string; zone_id: string; input: string; file_inputs: TriggerFile[];
  manager_task_id?: string; task_launch?: TaskLaunchSnapshot; parameters?: Record<string, Record<string, unknown>>;
}

export type Trigger = {
  index: number
  title: string
  status: 'enabled' | 'disabled' | 'invalid'
  condition: TriggerCondition | null
  definition: Record<string, unknown> | null
  action: TriggerAction | null
  fallbacks: { on: string; action: TriggerAction | null }[]
  invalid: { message: string; raw: unknown } | null
}

const string = (value: unknown) => typeof value === 'string' ? value : undefined
const object = (value: unknown) => typeof value === 'object' && value !== null && !Array.isArray(value) ? value as Record<string, unknown> : undefined

function readCondition(value: unknown): TriggerCondition | null {
  const condition = object(value)
  switch (condition?.type) {
    case 'startup': return { type: 'startup' }
    case 'once': return { type: 'once', at: string(condition.at) ?? '' }
    case 'cron': return { type: 'cron', expression: string(condition.expression) ?? '', time_zone: string(condition.time_zone) ?? '' }
    default: return null
  }
}

export function conditionDetails(condition: TriggerCondition | null): [name: string, fields: [string, string][]] {
  if (condition === null) return ['条件不可用', []]
  const name = CONDITION_NAMES[condition.type]
  switch (condition.type) {
    case 'startup': return [name, []]
    case 'once': return [name, [['时间', condition.at || '不可用']]]
    case 'cron': return [name, [['表达式', condition.expression || '不可用'], ['时区', condition.time_zone || '不可用']]]
  }
}

function readLaunch(value: unknown): TaskLaunchSnapshot | undefined {
  const launch = object(value)
  if (!launch) return
  const { agent, suite, model, thinking, skill, prompt, chatNameRule, workspaceTarget, sendInitialMessage } = launch
  if (typeof model !== 'string' || typeof thinking !== 'string' || typeof prompt !== 'string' || typeof chatNameRule !== 'string' ||
    (sendInitialMessage !== undefined && typeof sendInitialMessage !== 'boolean')) return
  const fields = { model, thinking, prompt, chatNameRule, ...(sendInitialMessage === false && { sendInitialMessage }) }
  if (agent === 'pi-durable') return { ...fields, agent }
  if ((agent === 'omp' || agent === 'pi') && (suite === null || typeof suite === 'string') &&
    (skill === null || typeof skill === 'string') && (workspaceTarget === 'default' || workspaceTarget === 'current')) {
    return { ...fields, agent, suite, skill, workspaceTarget }
  }
}

function readParameters(value: unknown): Record<string, Record<string, unknown>> | undefined {
  const parameters = object(value)
  if (!parameters || !Object.values(parameters).every(item => object(item))) return
  return parameters as Record<string, Record<string, unknown>>
}

export function readAction(value: unknown): TriggerAction | null {
  const action = object(value)
  if (action?.type === 'call_bot') {
    const files: TriggerFile[] = []
    if (Array.isArray(action.file_inputs)) {
      for (const raw of action.file_inputs) {
        const file = object(raw)
        if (typeof file?.id === 'string' && typeof file.zone_id === 'string' && typeof file.path === 'string') {
          files.push({ id: file.id, zone_id: file.zone_id, path: file.path })
        }
      }
    }
    return { kind: 'bot', botId: string(action.bot_id), managerId: string(action.manager_task_id), zone: string(action.zone_id), input: string(action.input), files,
      launch: readLaunch(action.task_launch), parameters: readParameters(action.parameters) }
  }
  if (action?.type === 'send_message') {
    const raw = object(action.target)
    const chatId = string(raw?.chat_id)
    const target: MessageTarget | undefined = raw?.type === 'current_chief' ? { type: 'current_chief' }
      : raw?.type === 'chat' && chatId !== undefined ? { type: 'chat', chat_id: chatId } : undefined
    return { kind: 'message', target, input: string(action.input) }
  }
  return null
}

export function readTrigger({ index, definition, error }: TriggerItem): Trigger {
  const raw = object(definition)
  const id = string(raw?.id)
  return {
    index,
    title: id?.trim() ? id : `配置项 ${index + 1}`,
    status: error !== null ? 'invalid' : raw?.enabled === true ? 'enabled' : 'disabled',
    condition: readCondition(raw?.condition),
    definition: error === null ? raw ?? null : null,
    action: readAction(raw?.action),
    fallbacks: Array.isArray(raw?.fallbacks) ? raw.fallbacks.map(value => {
      const fallback = object(value)
      const on = object(fallback?.on)
      return { on: `${string(on?.domain) ?? '未知范围'} / ${string(on?.error) ?? '未知错误'}`, action: readAction(fallback?.action) }
    }) : [],
    invalid: error === null ? null : { message: error, raw: definition },
  }
}

export type TriggerMetadata = {
  bots: ReadonlyMap<string, Bot>
  tasks: ReadonlyMap<string, Task>
  maps: MapCatalog | null
  taskOptions: TaskOptions | null
  zones: ZoneRegistration[] | null
  errors: string[]
}

export async function readTriggerMetadata(triggers: Trigger[], signal: AbortSignal): Promise<TriggerMetadata | null> {
  const ids = new Set<string>()
  let needsTask = false
  let needsMap = false
  function include(action: TriggerAction | null) {
    if (action?.kind !== 'bot') return
    if (action.botId) ids.add(action.botId)
    if (action.managerId) needsTask = true
  }
  let editableBots = false
  for (const { action, fallbacks, definition } of triggers) {
    if (definition && action) editableBots = true
    include(action)
    for (const fallback of fallbacks) include(fallback.action)
  }
  if (!editableBots && ids.size === 0 && !needsTask) return null
  const errors: string[] = []
  const bots = new Map<string, Bot>()
  const tasks = new Map<string, Task>()
  let taskOptions: TaskOptions | null = null
  if (editableBots || ids.size > 0) {
    try {
      for (const bot of (await listBots(signal)).bots) {
        if (!editableBots && !ids.has(bot.id)) continue
        bots.set(bot.id, bot)
        const kind = botKind(bot)
        if (kind === 'task' || kind === 'map') needsTask = true
        if (kind === 'map') needsMap = true
      }
    } catch (error) {
      errors.push(error instanceof Error ? error.message : '共享 Bot 目录读取失败。')
    }
    if (signal.aborted) return null
  }
  const [taskResult, maps, zones] = await Promise.all([needsTask ? fetchTasks() : null, (needsMap ? listMaps(signal) : Promise.resolve(null)).catch(error => {
    errors.push(error instanceof Error ? error.message : 'Map 目录读取失败。')
    return null
  }), needsMap ? fetchZones() : null])
  if (taskResult?.kind === 'ok') {
    taskOptions = taskResult.options
    for (const task of taskResult.tasks) tasks.set(task.id, task)
  } else if (taskResult !== null) errors.push(taskResult.kind === 'rejected' ? taskResult.message : 'Task 列表读取失败。')
  return { bots, tasks, maps, taskOptions, zones: zones?.kind === 'ok' ? zones.zones : null, errors }
}

export function botKind(bot: Bot | undefined): BotKind | undefined {
  if (!bot) return
  const fields = [bot.task_id, bot.map_file, bot.script]
  const bindings = fields.filter(value => value != null)
  if (bindings.length !== 1 || typeof bindings[0] !== 'string' || !bindings[0].trim()) return
  return bot.task_id != null ? 'task' : bot.map_file != null ? 'map' : 'script'
}

export function eligibleBot(bot: Bot, metadata: TriggerMetadata, kind: BotKind): boolean {
  if (botKind(bot) !== kind) return false
  switch (kind) {
    case 'task': {
      const task = metadata.tasks.get(bot.task_id ?? '')
      return task?.agent === 'pi-durable' ? task.taskType === 'chief' : task?.taskType === 'normal'
    }
    case 'map': return metadata.maps?.files.includes(bot.map_file ?? '') ?? false
    case 'script': return true
  }
}

function unavailable(id: string, metadata: TriggerMetadata | null) {
  return `${id}（${metadata ? '不可用' : '正在读取'}）`
}

export function taskName(id: string, metadata: TriggerMetadata | null): string {
  return metadata?.tasks.get(id)?.name ?? unavailable(id, metadata)
}

export function messageDestination(target?: MessageTarget): string {
  if (target?.type === 'current_chief') return '当前 chief'
  return target?.chat_id ? `Chat：${target.chat_id}` : '消息目标不可用'
}

export function actionLabels(action: TriggerAction | null, metadata: TriggerMetadata | null): string[] {
  if (action?.kind === 'message') return [messageDestination(action.target)]
  if (action?.kind !== 'bot') return ['动作不可用']
  const id = action.botId
  const bot = id ? metadata?.bots.get(id) : undefined
  const name = bot?.name || (id ? unavailable(id, metadata) : '未指定（不可用）')
  let target = '目标：不可用'
  const kind = botKind(bot)
  if (kind === 'task' && bot?.task_id) target = `Task：${taskName(bot.task_id, metadata)}`
  else if (kind === 'map' && bot?.map_file) {
    const file = bot.map_file
    target = `Map：${metadata?.maps?.files.includes(file) ? metadata.maps.titles?.[file] || file : unavailable(file, metadata)}`
  } else if (kind === 'script') target = `Script：${bot?.script}`
  else if (bot) target = '目标：未绑定或无效（不可用）'
  return [`Bot：${name}`, target]
}
