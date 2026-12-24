import { useEffect, useState } from 'react'
import { GroupOptions, useGroupRefresh } from '../../app/entityGroups'
import { botTaskUse } from '../../controllers/botController'
import { fetchTasks, type Task } from '../../controllers/taskController'
import { listMaps, type MapCatalog } from '../../controllers/schedulerController'

type Props = { content: string; disabled: boolean; onChange: (content: string) => void }

export function BotTargetSelect({ content, disabled, onChange }: Props) {
  const groupRevision = useGroupRefresh()
  const [tasks, setTasks] = useState<Task[]>([])
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState<string | null>(null)
  const [maps, setMaps] = useState<MapCatalog | null>(null)
  const [mapError, setMapError] = useState<string | null>(null)

  useEffect(() => {
    let cancelled = false
    void fetchTasks().then(result => {
      if (cancelled) return
      setLoading(false)
      if (result.kind === 'ok') setTasks(result.tasks)
      else setError(result.kind === 'rejected' ? result.message : 'Task 列表读取失败；请保留草稿，重新打开编辑器后再选择。')
    })
    void listMaps().then(catalog => { if (!cancelled) setMaps(catalog) }).catch(error => {
      if (!cancelled) setMapError(error instanceof Error ? error.message : 'Map 列表读取失败。')
    })
    return () => { cancelled = true }
  }, [groupRevision])

  let definition: Record<string, unknown> | null = null
  let jsonError: string | null = null
  try {
    const value: unknown = JSON.parse(content)
    if (typeof value !== 'object' || value === null || Array.isArray(value)) {
      jsonError = '请先将 Bot 内容修正为 JSON 对象，再选择执行目标。'
    } else {
      definition = value as Record<string, unknown>
      if (['task_id', 'map_file', 'script'].some(key => definition![key] != null && typeof definition![key] !== 'string')) {
        jsonError = '请先修正 JSON 中的 task_id / map_file / script：必须是字符串、null 或省略。'
      }
    }
  } catch {
    jsonError = '请先修正 Bot 内容 JSON，再选择执行目标；原始草稿保持不变。'
  }

  const binding = typeof definition?.task_id === 'string' ? definition.task_id : null
  const selectedTask = tasks.find(task => task.id === binding)
  const invalidBinding = binding !== null && !botTaskUse(selectedTask)
  const invalidLabel = selectedTask ? `${selectedTask.name} · ${binding}（不能绑定此类型的 Task）` : `${binding || '空 task_id'}（Task 不存在或不可用）`

  function changeTarget(field: 'task_id' | 'map_file', value: string) {
    if (!definition || jsonError) return
    const updated = { ...definition }
    if (value === '') delete updated[field]
    else {
      delete updated.task_id
      delete updated.map_file
      delete updated.script
      updated[field] = value
    }
    onChange(JSON.stringify(updated, null, 2))
  }
  const mapBinding = typeof definition?.map_file === 'string' ? definition.map_file : ''
  const scriptBinding = typeof definition?.script === 'string' ? definition.script : ''

  const visibility = definition?.visible

  return <div>
    <label className="scheduler-setting-choice">
      <input type="checkbox" checked={visibility === undefined || visibility === true}
        disabled={disabled || definition === null || (visibility !== undefined && typeof visibility !== 'boolean')}
        aria-describedby="bot-visibility-help"
        onChange={event => onChange(JSON.stringify({ ...definition, visible: event.target.checked }, null, 2))} />
      对 chief 可见（visible）
    </label>
    <p id="bot-visibility-help">关闭后，chief 无法发现或直接委派此 Bot。此设置不影响 Trigger，也不能让 chief 委派仅供 Trigger 使用的 Bot。</p>
    <label htmlFor="bot-task-binding">Task
      <select id="bot-task-binding" ref={field => { field?.setCustomValidity(selectedTask && invalidBinding ? invalidLabel : '') }} value={binding === null ? '' : `task:${binding}`} disabled={disabled || loading || error !== null || jsonError !== null} onChange={event => changeTarget('task_id', event.target.value.slice('task:'.length))} aria-describedby="bot-task-binding-help">
        <option value="">未绑定</option>
        {invalidBinding && <option value={`task:${binding}`} disabled>{loading || error ? `${binding || '空 task_id'}（尚未核实）` : invalidLabel}</option>}
        <GroupOptions items={tasks.filter(task => botTaskUse(task))} groupOf={task => task.group}>{task =>
          <option key={task.id} value={`task:${task.id}`}>{task.name} · {task.id}{botTaskUse(task) === 'trigger-only' ? '（仅 Trigger）' : ''}</option>
        }</GroupOptions>
      </select>
    </label>
    <label htmlFor="bot-map-binding">Map
      <select id="bot-map-binding" value={mapBinding} disabled={disabled || maps === null || jsonError !== null} onChange={event => changeTarget('map_file', event.target.value)}>
        <option value="">未绑定</option>
        {mapBinding && !maps?.files.includes(mapBinding) && <option value={mapBinding} disabled>{mapBinding}（Map 不存在或尚未核实）</option>}
        <GroupOptions items={maps?.files ?? []} groupOf={file => maps?.groups?.[file]}>{file => <option key={file} value={file}>{maps?.titles?.[file] || file} · {file}</option>}</GroupOptions>
      </select>
    </label>
    {scriptBinding && <p>TypeScript 脚本：<code>{scriptBinding}</code></p>}
    <p>脚本绑定请在下方 JSON 中编辑 script，填写 scripts 目录内的相对 .ts 路径。</p>
    <p id="bot-task-binding-help">可绑定普通 Task 或 pi-durable chief。绑定 pi-durable Task 的 Bot 仅供 Trigger 发起，不能用于 Map 节点或 chief 委派。manager 由 Map 指定。Task、Map 与脚本三选一，也可暂不绑定。选择会同步到下方 JSON。</p>
    {scriptBinding && <p>脚本仅在 Map 节点执行；接收 input 与命名文件材料，不发起 Agent，固定自动批准且无需关闭会话。</p>}
    {['task_id', 'map_file', 'script'].filter(key => definition?.[key] != null).length > 1 && <p>task_id、map_file 与 script 互斥；冲突绑定不会保存或按优先级执行。</p>}
    {mapError && <p role="status">{mapError} 当前引用和 JSON 草稿未改变。</p>}
    {loading && <p role="status">正在读取 Task 列表…</p>}
    {error && <p role="status">{error} 当前引用和 JSON 草稿未改变。</p>}
    {jsonError && <p>{jsonError}</p>}
    {!loading && !error && invalidBinding && <p>当前引用无效：{invalidLabel}。{selectedTask ? '请选择其他 Task 或取消绑定后再保存。' : '不会自动替换；可保留保存，或主动选择其他 Task／未绑定。'}</p>}
  </div>
}
