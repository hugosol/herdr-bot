import { listBots, type Bot } from '../controllers/botController'
import { listMaps, type MapCatalog } from '../controllers/schedulerController'
import { fetchTasks, type Task } from '../controllers/taskController'
import type { TriggerItem } from '../controllers/triggerController'

type Condition = { name: string; fields: [label: string, value: string][] }
type FileInput = { id: string; zone: string; path: string }
export type TriggerAction =
  | { kind: 'bot'; botId?: string; managerId?: string; zone?: string; input?: string; files: FileInput[] }
  | { kind: 'message'; destination: string; input?: string }

export type Trigger = {
  index: number
  title: string
  status: 'enabled' | 'disabled' | 'invalid'
  condition: Condition
  action: TriggerAction | null
  fallbacks: { on: string; action: TriggerAction | null }[]
  invalid: { message: string; raw: unknown } | null
}

const string = (value: unknown) => typeof value === 'string' ? value : undefined
const object = (value: unknown) => typeof value === 'object' && value !== null && !Array.isArray(value) ? value as Record<string, unknown> : undefined

function readCondition(value: unknown): Condition {
  const condition = object(value)
  switch (condition?.type) {
    case 'startup': return { name: '后端启动', fields: [] }
    case 'once': return { name: '指定时间', fields: [['时间', string(condition.at) ?? '不可用']] }
    case 'cron': return { name: 'Cron 定时', fields: [['表达式', string(condition.expression) ?? '不可用'], ['时区', string(condition.time_zone) ?? '不可用']] }
    default: return { name: '条件不可用', fields: [] }
  }
}

function readAction(value: unknown): TriggerAction | null {
  const action = object(value)
  if (action?.type === 'call_bot') {
    const files: FileInput[] = []
    if (Array.isArray(action.file_inputs)) {
      for (const raw of action.file_inputs) {
        const file = object(raw)
        if (typeof file?.id === 'string' && typeof file.zone_id === 'string' && typeof file.path === 'string') {
          files.push({ id: file.id, zone: file.zone_id, path: file.path })
        }
      }
    }
    return { kind: 'bot', botId: string(action.bot_id), managerId: string(action.manager_task_id), zone: string(action.zone_id), input: string(action.input), files }
  }
  if (action?.type === 'send_message') {
    const target = object(action.target)
    const chatId = string(target?.chat_id)
    const destination = target?.type === 'current_chief' ? '当前 chief' : target?.type === 'chat' && chatId ? `Chat：${chatId}` : '消息目标不可用'
    return { kind: 'message', destination, input: string(action.input) }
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
  for (const { action, fallbacks } of triggers) {
    include(action)
    for (const fallback of fallbacks) include(fallback.action)
  }
  if (ids.size === 0 && !needsTask) return null
  const errors: string[] = []
  const bots = new Map<string, Bot>()
  const tasks = new Map<string, Task>()
  let maps: MapCatalog | null = null
  if (ids.size > 0) {
    try {
      for (const bot of (await listBots(signal)).bots) {
        if (!ids.has(bot.id)) continue
        bots.set(bot.id, bot)
        if (bot.task_id) needsTask = true
        if (bot.map_file) needsMap = true
      }
    } catch (error) {
      errors.push(error instanceof Error ? error.message : '共享 Bot 目录读取失败。')
    }
    if (signal.aborted) return null
  }
  const [taskResult, mapResult] = await Promise.allSettled([needsTask ? fetchTasks() : null, needsMap ? listMaps(signal) : null])
  if (taskResult.status === 'fulfilled') {
    const value = taskResult.value
    if (value?.kind === 'ok') for (const task of value.tasks) tasks.set(task.id, task)
    else if (value !== null) errors.push(value.kind === 'rejected' ? value.message : 'Task 列表读取失败。')
  }
  if (mapResult.status === 'fulfilled') maps = mapResult.value
  else errors.push(mapResult.reason instanceof Error ? mapResult.reason.message : 'Map 目录读取失败。')
  return { bots, tasks, maps, errors }
}

function unavailable(id: string, metadata: TriggerMetadata | null) {
  return `${id}（${metadata ? '不可用' : '正在读取'}）`
}

export function taskName(id: string, metadata: TriggerMetadata | null): string {
  return metadata?.tasks.get(id)?.name ?? unavailable(id, metadata)
}

export function actionLabels(action: TriggerAction | null, metadata: TriggerMetadata | null): string[] {
  if (action?.kind === 'message') return [`发送消息 · ${action.destination}`]
  if (action?.kind !== 'bot') return ['动作不可用']
  const id = action.botId
  const bot = id ? metadata?.bots.get(id) : undefined
  const name = bot?.name || (id ? unavailable(id, metadata) : '未指定（不可用）')
  let target = '目标：不可用'
  if (bot?.task_id) target = `Task：${taskName(bot.task_id, metadata)}`
  else if (bot?.map_file) {
    const file = bot.map_file
    target = `Map：${metadata?.maps?.files.includes(file) ? metadata.maps.titles?.[file] || file : unavailable(file, metadata)}`
  } else if (bot?.script) target = `Script：${bot.script}`
  else if (bot) target = '目标：未绑定（不可用）'
  return [`Bot：${name}`, target]
}
