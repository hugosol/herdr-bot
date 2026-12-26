import { useEffect, useId, useMemo, useState, type ReactNode } from 'react'
import { botTaskUse, type Bot, type BotCatalog } from '../../controllers/botController'
import { parseDefinitionJson, type WorkflowMap } from '../../controllers/schedulerController'
import { GroupOptions, useGroupRefresh } from '../../app/entityGroups'
import { fetchTasks, type Task, type TaskResult } from '../../controllers/taskController'
import { NodeSettings, type NodeSettingsValue, type QuickPolicy } from './NodeSettings'
import './map-node-details.css'

type NodeEdit = {
  content: string
  settings: NodeSettingsValue
  create: boolean
  disabled: boolean
  onContentChange: (content: string) => void
  onSettingsChange: (patch: Partial<NodeSettingsValue>) => void
  onIdChange: (id: string) => void
}

function parseContent(content: string): { definition: Record<string, unknown> | null; error: string | null } {
  try {
    const value: unknown = parseDefinitionJson(content, 'node')
    if (typeof value !== 'object' || value === null || Array.isArray(value)) {
      return { definition: null, error: 'node 内容必须是 JSON 对象，不能是数组、null 或其他值。请在 JSON 编辑中修正。' }
    }
    return { definition: value as Record<string, unknown>, error: null }
  } catch (error) {
    const detail = error instanceof Error ? error.message : 'JSON 格式无效'
    return { definition: null, error: `${detail}。原始草稿已保留，修正为有效对象后可切换表单。` }
  }
}

function TaskPrompt({ bot, botProblem, result, task }: { bot?: Bot; botProblem?: string; result: TaskResult | null; task?: Task }) {
  const taskProblem = botProblem ? 'Bot 无效，无法读取绑定 Task 的 prompt。'
    : !bot ? '尚未取得关联 Bot。'
      : bot.task_id == null ? '尚未绑定 Task。'
        : result == null ? '正在读取 Task prompt…'
          : result.kind !== 'ok' ? `Task prompt 读取失败${result.kind === 'rejected' ? `：${result.message}` : '，请刷新重试。'}`
            : !task ? `绑定的 Task 不存在（${bot.task_id}）` : null
  return <section aria-label="Task.prompt"><h4>Task 固定指示 <small>Task.prompt</small></h4>
    {taskProblem ? <p>{taskProblem}</p> : <>
      <p className="scheduler-text scheduler-reference">Task：{task!.name || '（Task 未命名）'}</p>
      {task!.prompt === '' ? <p>固定 prompt 为空。</p> : <pre className="scheduler-text scheduler-prose">{task!.prompt}</pre>}
    </>}
  </section>
}

export function MapNodeDetails({ map, nodeId, catalog, onSelect, edit, quick, onFlow, actions }: {
  map: WorkflowMap; nodeId: string; catalog?: BotCatalog
  onSelect: (id: string) => void
  edit?: NodeEdit
  quick?: QuickPolicy
  onFlow?: () => void
  actions?: ReactNode
}) {
  const id = useId()
  const groupRevision = useGroupRefresh()
  const [jsonMode, setJsonMode] = useState(false)
  const parsed = edit ? parseContent(edit.content) : { definition: map.nodes[nodeId], error: null }
  const { definition, error } = parsed
  const showJson = !!edit && (jsonMode || definition === null)
  const title = typeof definition?.title === 'string' ? definition.title : ''
  const botId = typeof definition?.bot_id === 'string' ? definition.bot_id : ''
  const input = typeof definition?.input_message === 'string' ? definition.input_message : ''
  const dependencies: unknown[] = Array.isArray(definition?.blocked_by) ? definition.blocked_by : []
  const prerequisites = dependencies.filter((value): value is string => typeof value === 'string')
  const dependents = Object.keys(map.nodes).filter(key => map.nodes[key].blocked_by.includes(nodeId))
  const bot = catalog?.bots.find(item => item.id === botId)
  const problem = catalog?.problems?.find(item => item.bot_id === botId)
  const [taskLookup, setTaskLookup] = useState<TaskResult | null>(null)
  const editing = !!edit
  const needsTasks = editing || (bot?.task_id != null && !problem)
  useEffect(() => {
    if (!needsTasks) return
    let cancelled = false
    void fetchTasks().then(result => { if (!cancelled) setTaskLookup(result) })
    return () => { cancelled = true }
  }, [needsTasks, groupRevision, catalog])
  const nodeBots = useMemo(() => {
    if (!editing || !catalog) return []
    const workers = new Set<string>()
    if (taskLookup?.kind === 'ok') {
      for (const task of taskLookup.tasks) if (botTaskUse(task) === 'worker') workers.add(task.id)
    }
    return catalog.bots.filter(item => item.task_id == null || workers.has(item.task_id))
  }, [catalog, editing, taskLookup])
  const task = bot?.task_id && taskLookup?.kind === 'ok' ? taskLookup.tasks.find(task => task.id === bot.task_id) : undefined
  const incompatible = task && botTaskUse(task) !== 'worker' ? `Bot ${botId} 绑定的 Task ${task.id} 不能用于 Map 节点。请选择 Pi 或 OMP 的普通 Task。` : undefined
  const botProblem = problem ? `共享 Bot ${botId}：${problem.message}` : catalog && botId && !bot ? `缺失共享 Bot：${botId}` : incompatible
  const validateBot = (field: HTMLInputElement | HTMLTextAreaElement | null) => { field?.setCustomValidity(incompatible ?? '') }
  const target = bot?.script != null ? <section aria-label="TypeScript 脚本">
    <h4>TypeScript 脚本</h4><p className="scheduler-path">{bot.script}</p>
  </section> : bot?.map_file == null ? <TaskPrompt bot={bot} botProblem={botProblem} result={taskLookup} task={task} /> : null

  function changeField(field: string, value: unknown) {
    if (!edit || edit.disabled || !definition) return
    edit.onContentChange(JSON.stringify({ ...definition, [field]: value }, null, 2))
  }
  function nodeName(key: string) {
    return Object.hasOwn(map.nodes, key) ? `${map.nodes[key].title} · ${key}` : `${key}（当前节点列表中不存在）`
  }
  function relatedNodes(keys: string[], direction: '前置' | '后继') {
    return keys.length === 0 ? <p className="scheduler-relation-empty">{direction === '前置' ? '无前置依赖。' : '无后继节点。'}</p> : <ul>
      {keys.map((key, index) => {
        const identity = <><strong>{map.nodes[key]?.title ?? '当前节点列表中不存在'}</strong><span className="scheduler-identifier">{key}</span></>
        return <li key={index}>{edit || !Object.hasOwn(map.nodes, key) ? <span className="scheduler-relation-node">{identity}</span> : <button type="button" aria-label={`查看${direction}节点 ${map.nodes[key]?.title ?? ''} ${key}`} onClick={() => onSelect(key)}>{identity}</button>}</li>
      })}
    </ul>
  }

  if (!edit) {
    const node = map.nodes[nodeId]
    const settings = quick?.settings ?? { dock: node.dock, auto_approved: node.auto_approved ?? true, auto_close: node.auto_close ?? false, end_node: node.end_node }
    return <section aria-label="node 详情" className="scheduler-details scheduler-node-reader">
      <div className="scheduler-node-head">
        <div className="scheduler-node-title"><h3>{title || '未命名节点'}</h3><span className="scheduler-identifier">{nodeId}</span></div>
        {actions}
      </div>
      <NodeSettings readOnly value={settings} botName={bot?.name || botId || '尚未填写 Bot ID'} script={bot?.script != null} quick={quick} />
      {botProblem && <p role="alert">{botProblem}</p>}
      <section aria-label="input_message">
        <h4>节点输入消息 <small>input_message</small></h4>
        {input === '' && <p>未填写输入内容。</p>}
        <pre className="scheduler-text scheduler-prose" data-testid="node-input">{input}</pre>
      </section>
      {bot?.map_file != null ? <section aria-label="Map 调用配置">
        <h4>子 Map</h4><p className="scheduler-path">{bot.map_file}</p>
        <p>manager Task：{node.manager_task_id || '未指定 manager Task'}</p>
      </section> : target}
      {bot?.map_file == null && node.manager_task_id != null && <p role="status">
        {bot?.script != null ? '脚本节点不能指定 manager_task_id' : catalog ? '当前 Bot 不是 Map 型；请修正 manager_task_id' : '未查询共享 Bot 的 Map 引用'}：{node.manager_task_id}
      </p>}
      <div className="scheduler-node-more">
        <details>
          <summary>更多配置</summary>
          <div className="scheduler-node-fields">
            <span>Bot ID：<code>{botId || '未填写'}</code></span>
            {node.skill_args != null && <span>skill_args：<code>{node.skill_args}</code></span>}
          </div>
          <div className="scheduler-node-relations">
            <section aria-label="blocked_by"><h4>前置依赖 <small>blocked_by</small></h4>{relatedNodes(prerequisites, '前置')}</section>
            <section aria-label="依赖此节点"><h4>后继节点</h4>{relatedNodes(dependents, '后继')}</section>
          </div>
        </details>
        {onFlow && <button type="button" onClick={onFlow}>查看文件流转 <span aria-hidden="true">↗</span></button>}
      </div>
    </section>
  }

  const candidates = [...new Set([...Object.keys(map.nodes), ...prerequisites])].filter(key => key !== nodeId || prerequisites.includes(key))
  return <section aria-label="node 详情" className="scheduler-details scheduler-node-content">
    <div className="scheduler-node-identity">
      <div><label htmlFor={`${id}-node-id`}>node_id</label><input id={`${id}-node-id`} value={nodeId} readOnly={!edit.create} disabled={edit.disabled} onChange={event => edit.onIdChange(event.target.value)} /></div>
      <div><label htmlFor={`${id}-title`}>节点标题</label>{!showJson ? <input id={`${id}-title`} value={title} disabled={edit.disabled} onChange={event => changeField('title', event.target.value)} /> : <h3 className="scheduler-node-value">{title || '由下方 JSON 编辑'}</h3>}</div>
    </div>
    <NodeSettings value={edit.settings} script={bot?.script != null} disabled={edit.disabled} onChange={edit.onSettingsChange} />
    <div className="scheduler-node-bot"><label htmlFor={`${id}-bot`}>Bot ID</label>
      {!showJson ? <><input id={`${id}-bot`} ref={validateBot} value={botId} disabled={edit.disabled} onChange={event => changeField('bot_id', event.target.value)} /><select aria-label="选择已有 Bot" value={nodeBots.some(item => item.id === botId) ? botId : ''} disabled={edit.disabled} onChange={event => { if (event.target.value) changeField('bot_id', event.target.value) }}><option value="">选择已有 Bot</option><GroupOptions items={nodeBots} groupOf={item => item.group}>{item => <option key={item.id} value={item.id}>{item.name} · {item.id}</option>}</GroupOptions></select></> : <p className="scheduler-node-value scheduler-identifier">{botId || '尚未填写 Bot ID'}</p>}
      {botProblem && <p role="alert">{botProblem}</p>}
    </div>
    {(bot?.map_file != null || definition?.manager_task_id != null) && <section aria-label="Map 调用配置">
      <p className="scheduler-path">Map：{bot?.map_file ?? (catalog ? '当前 Bot 不是 Map 型；请修正 manager_task_id' : '未查询共享 Bot 的 Map 引用')}</p>
      <label htmlFor={`${id}-manager`}>manager Task</label>
      {bot?.script != null ? <><p className="scheduler-identifier">脚本节点不能指定 manager_task_id：{String(definition?.manager_task_id)}</p>
        <button type="button" disabled={edit.disabled} onClick={() => changeField('manager_task_id', undefined)}>移除 manager_task_id</button>
      </> : !showJson ? <select id={`${id}-manager`} value={typeof definition?.manager_task_id === 'string' ? definition.manager_task_id : ''} disabled={edit.disabled || taskLookup?.kind !== 'ok'} onChange={event => changeField('manager_task_id', event.target.value || undefined)}>
        <option value="">未指定</option>
        {typeof definition?.manager_task_id === 'string' && !(taskLookup?.kind === 'ok' && taskLookup.tasks.some(task => task.id === definition.manager_task_id && task.taskType === 'manager' && task.harness === 'pi-durable')) && <option value={definition.manager_task_id} disabled>{definition.manager_task_id}（不存在、类型或 harness 无效，或尚未核实）</option>}
        {taskLookup?.kind === 'ok' && <GroupOptions items={taskLookup.tasks.filter(task => task.taskType === 'manager' && task.harness === 'pi-durable')} groupOf={task => task.group}>{task => <option key={task.id} value={task.id}>{task.name} · {task.id}</option>}</GroupOptions>}
      </select> : <p className="scheduler-identifier">{typeof definition?.manager_task_id === 'string' ? definition.manager_task_id : '未指定 manager Task'}</p>}
      {taskLookup && taskLookup.kind !== 'ok' && <p role="status">manager Task 列表读取失败；当前配置未改变。</p>}
      <p className="scheduler-help">manager_task_id 属于本次调用节点，不保存到 Bot；仅 manager 类型 Task 可管理子 Run。</p>
    </section>}
    <div className="scheduler-node-relations">
      <div className="scheduler-relation-column">
      <section aria-label="blocked_by"><h4><span aria-hidden="true">→ </span>前置依赖 <small>blocked_by</small></h4>
        {relatedNodes(prerequisites, '前置')}
        {!showJson && <details className="scheduler-dependency-picker"><summary>选择前置节点</summary>
          <fieldset disabled={edit.disabled} aria-label="前置依赖（blocked_by）">
            {candidates.length === 0 ? <p>没有其他可选节点。</p> : candidates.map(key => <label key={key} className="scheduler-setting-choice"><input type="checkbox" checked={prerequisites.includes(key)} onChange={event => changeField('blocked_by', event.target.checked ? [...dependencies, key] : dependencies.filter(value => value !== key))} /><span>{nodeName(key)}</span></label>)}
          </fieldset>
        </details>}
      </section>
      <section aria-label="inputs"><h4>本地输入 → 变量 · inputs</h4><pre className="scheduler-text">{definition ? JSON.stringify(definition.inputs ?? {}, null, 2) : 'JSON 无效，无法预览。'}</pre></section>
      </div>
      <div className="scheduler-relation-column">
      <section aria-label="依赖此节点"><h4><span aria-hidden="true">→ </span>依赖此节点 <small>后继节点</small></h4>{relatedNodes(dependents, '后继')}</section>
      <section aria-label="outputs"><h4>本地成果 → 变量 · outputs</h4><pre className="scheduler-text">{definition ? JSON.stringify(definition.outputs ?? {}, null, 2) : 'JSON 无效，无法预览。'}</pre></section>
      </div>
    </div>
    <div className="scheduler-node-reference">
      <div className="scheduler-content-mode"><span>参考内容</span><button type="button" disabled={edit.disabled || (showJson && definition === null)} onClick={() => setJsonMode(!showJson)} aria-controls={`${id}-reference`}>{showJson ? '表单编辑' : 'JSON 编辑'}</button></div>
      <div id={`${id}-reference`}>
        {showJson ? <div className="scheduler-node-content-json"><label htmlFor={`${id}-json`}>node 内容 JSON</label>
          <textarea id={`${id}-json`} ref={validateBot} value={edit.content} disabled={edit.disabled} rows={18} spellCheck={false} aria-invalid={error !== null || !!incompatible} aria-describedby={`${id}-json-help${error ? ` ${id}-json-error` : ''}`} onChange={event => { setJsonMode(true); edit.onContentChange(event.target.value) }} />
          <p id={`${id}-json-help`} className="scheduler-field-help">编辑 inputs 和 outputs 时，左侧填本地名，右侧填 Map 变量 ID。无效 JSON 不会被自动修复或覆盖；有效对象可切换回表单。</p>
          {error && <p id={`${id}-json-error`} className="scheduler-node-content-error" role="status">{error}</p>}
        </div> : <section aria-label="input_message"><h4>输入内容 · input_message</h4>
          <textarea id={`${id}-input`} aria-label="输入内容" value={input} disabled={edit.disabled} rows={6} onChange={event => changeField('input_message', event.target.value)} />
        </section>}
        {target}
      </div>
    </div>
  </section>
}
