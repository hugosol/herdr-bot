import { useEffect, useEffectEvent, useState } from 'react'
import { NierButton } from '../app/NierButton'
import { GroupOptions } from '../app/entityGroups'
import { AgentInputField, AgentDockField } from '../agents/AgentLaunchFields'
import { BOT_TARGETS, type BotKind } from '../controllers/botController'
import { loadMap, mapFileInputs, type WorkflowMap } from '../controllers/schedulerController'
import type { RunPreflightInput } from '../controllers/workflowController'
import { changeTaskModel, TaskModelControls } from '../tasks/TaskModelControls'
import { TaskSelectionControls, TaskSuiteControl, suiteCompatibility } from '../tasks/TaskSelectionControls'
import { LaunchEnvironment, RunFileFields, RunLaunchFields } from '../workflow/launch/RunLaunchFields'
import { Segments } from './Segments'
import { eligibleBot, emptyAction, mapName, selectBot, taskName, type DraftAction, type MapSnapshot,
  type Snapshot, type TaskSnapshot, type TriggerFile, type TriggerMetadata } from './triggerModel'

const botTypes = BOT_TARGETS.map(({ kind, name }) => ({ value: kind, label: name }))

type Fields<T> = { value: T; metadata: TriggerMetadata; onChange: (value: T) => void; busy: boolean }

function FileDock({ label, value, metadata, onChange }: Omit<Fields<string>, 'busy'> & { label: string }) {
  const docks = metadata.docks ?? []
  return <label>{label}<select value={value} required onChange={event => onChange(event.target.value)}>
    <option value="">请选择已登记 Dock</option>
    {value && !docks.some(dock => dock.id === value) && <option value={value} disabled>{value}（不可用）</option>}
    {docks.map(dock => <option key={dock.id} value={dock.id}>{dock.id}</option>)}
  </select></label>
}

function TaskFields({ value, metadata, onChange, busy }: Fields<TaskSnapshot>) {
  const [notice, setNotice] = useState<string | null>(null)
  const { launch } = value
  const options = metadata.taskOptions
  const sending = launch.sendInitialMessage !== false
  const incompatible = launch.harness !== 'pi-durable' && options && suiteCompatibility(launch, options).issue !== null
  return <>
    <div className="trigger-fields-row">
      <div className="trigger-editor-field"><AgentDockField id="trigger-dock" docks={metadata.docks} value={value.dock_id}
        disabled={busy} onChange={dock_id => onChange({ ...value, dock_id })} /></div>
      <div className="trigger-editor-field"><span>发起模式</span>
        <Segments label="发起模式" value={sending ? 'send' : 'start'} options={[{ value: 'send', label: '启动并发送' }, { value: 'start', label: '仅启动' }]}
          onChange={mode => onChange({ ...value, launch: { ...launch, sendInitialMessage: mode === 'start' ? false : undefined } })} />
      </div>
    </div>
    {sending ? <div className="trigger-editor-field"><AgentInputField id="trigger-initial-input" label="初始输入" disabled={busy}
      value={value.input} onChange={input => onChange({ ...value, input })} /></div>
      : <p className="trigger-prompt">仅启动会话并加载环境。已填写的指示、输入和文件会保留，但不会发送。</p>}
    {sending && value.file_inputs.length > 0 && <fieldset className="trigger-file-list"><legend>已有文件输入</legend>
      {value.file_inputs.map(file => <div key={file.id}>{file.id} · {file.dock_id} · <code>{file.path}</code>
        <NierButton variant="danger" onClick={() => onChange({ ...value, file_inputs: value.file_inputs.filter(f => f !== file) })}>移除 {file.id}</NierButton>
      </div>)}
    </fieldset>}
    {options && <details className="trigger-disclosure" open={!!incompatible}>
      <summary>高级配置<small>{launch.model} · {launch.thinking}</small></summary>
      <div className="trigger-task-fields">
        {launch.harness === 'pi-durable' ? <>
          <TaskModelControls value={launch} options={options} prefix="trigger" disabled={busy} onModel={model => {
            const { notice, ...patch } = changeTaskModel(launch, model, options)
            setNotice(notice)
            onChange({ ...value, launch: { ...launch, ...patch } })
          }} onThinking={thinking => onChange({ ...value, launch: { ...launch, thinking } })} />
          {notice && <p className="dock-feedback" role="status">{notice}</p>}
        </> : <>
          <TaskSelectionControls value={launch} options={{ ...options, harnesses: options.harnesses.filter(h => h !== 'pi-durable') }}
            prefix="trigger" disabled={busy} showSkill={sending} notice={notice} onNotice={setNotice} onChange={patch => {
              if (patch.harness !== 'pi-durable') onChange({ ...value, launch: { ...launch, ...patch, harness: patch.harness ?? launch.harness } })
            }} />
          <TaskSuiteControl value={launch} options={options} prefix="trigger" disabled={busy}
            onChange={suite => onChange({ ...value, launch: { ...launch, suite } })} />
        </>}
        {sending && <AgentInputField id="trigger-task-prompt" label="Task 固定指示" disabled={busy} value={launch.prompt}
          onChange={prompt => onChange({ ...value, launch: { ...launch, prompt } })} />}
      </div>
    </details>}
  </>
}

function MapFields({ value, metadata, onChange, busy }: Fields<MapSnapshot>) {
  const [map, setMap] = useState<WorkflowMap | Error | null>(null)
  const { map_file } = value
  const initialize = useEffectEvent((definition: WorkflowMap) => {
    // New selections have neither field. Existing snapshots never inherit later defaults.
    if (!value.manager_task_id && !value.dock_id) onChange({ ...value,
      manager_task_id: definition.default_manager_task_id?.trim() ?? '', dock_id: definition.default_dock?.trim() ?? '' })
    setMap(definition)
  })
  useEffect(() => {
    const abort = new AbortController()
    void loadMap(map_file, abort.signal).then(definition => {
      if (!abort.signal.aborted) initialize(definition)
    }, (error: Error) => { if (!abort.signal.aborted) setMap(error) })
    return () => abort.abort()
  }, [map_file])
  if (!map) return <p role="status">正在读取 Map 输入要求……</p>
  if (map instanceof Error) return <p className="dock-error" role="alert">{map.message}</p>

  const tasks = [...metadata.tasks.values()].filter(task => task.taskType === 'manager' && task.harness === 'pi-durable')
  const docks = metadata.docks ?? []
  const input = { dock: value.dock_id, managerTaskId: value.manager_task_id, userInput: value.input, parameters: value.parameters }
  function change(patch: Partial<RunPreflightInput>) {
    onChange({ ...value, dock_id: patch.dock ?? input.dock, manager_task_id: patch.managerTaskId ?? input.managerTaskId,
      input: patch.userInput ?? input.userInput, parameters: patch.parameters ?? input.parameters })
  }
  const declarations = mapFileInputs(map)
  function setFile(id: string, patch: Partial<Pick<TriggerFile, 'path' | 'dock_id'>>) {
    const file = value.file_inputs.find(file => file.id === id)
    const next = { id, dock_id: value.dock_id, path: '', ...file, ...patch }
    onChange({ ...value, file_inputs: file ? value.file_inputs.map(f => f === file ? next : f) : [...value.file_inputs, next] })
  }
  const incomplete = !tasks.some(task => task.id === input.managerTaskId) || !docks.some(d => d.id === input.dock)
  return <div className="trigger-run-fields">
    <RunLaunchFields declarations={declarations} input={input} onChange={change} busy={busy} prefix="trigger" requirements={map.description ?? ''} />
    {declarations.some(d => d.mode === 'file') && <RunFileFields declarations={declarations} disabled={busy} prefix="trigger" docks={docks}
      dockFor={id => value.file_inputs.find(f => f.id === id)?.dock_id ?? value.dock_id}
      pathFor={id => value.file_inputs.find(f => f.id === id)?.path ?? ''} onPath={(id, path) => setFile(id, { path })}
      renderDock={id => <FileDock label={`文件 ${id} 的 Dock`} value={value.file_inputs.find(f => f.id === id)?.dock_id ?? value.dock_id}
        metadata={metadata} onChange={dock_id => setFile(id, { dock_id })} />} />}
    {Object.entries(value.parameters ?? {}).map(([id, text]) => !declarations.some(d => d.mode === 'text' && d.id === id) &&
      <div key={id}>当前 Map 未使用的文本输入 {id}：{text || '（空文本）'}
        <NierButton variant="danger" onClick={() => {
          const parameters = { ...value.parameters }
          delete parameters[id]
          onChange({ ...value, parameters })
        }}>移除文本 {id}</NierButton>
      </div>)}
    {value.file_inputs.map(file => !declarations.some(d => d.mode === 'file' && d.id === file.id) &&
      <div key={file.id}>当前 Map 未使用的文件输入 {file.id} · {file.dock_id} · <code>{file.path}</code>
        <NierButton variant="danger" onClick={() => onChange({ ...value, file_inputs: value.file_inputs.filter(f => f !== file) })}>移除 {file.id}</NierButton>
      </div>)}
    <details className="trigger-disclosure" open={incomplete}>
      <summary>高级配置<small>管理者 Task 与 Dock</small></summary>
      <div className="trigger-fields-row"><LaunchEnvironment input={input} tasks={tasks} docks={docks} busy={busy} onChange={change} /></div>
    </details>
  </div>
}

function ScriptFields({ value, metadata, onChange, busy }: Fields<Extract<Snapshot, { type: 'script' }>>) {
  const files = value.file_inputs
  return <>
    <div className="trigger-editor-field"><AgentDockField id="trigger-dock" value={value.dock_id} docks={metadata.docks} disabled={busy}
      onChange={dock_id => onChange({ ...value, dock_id })} /></div>
    <div className="trigger-editor-field"><AgentInputField id="trigger-initial-input" label="初始输入" value={value.input} disabled={busy}
      onChange={input => onChange({ ...value, input })} /></div>
    <fieldset className="trigger-file-list"><legend>文件输入</legend>
      {files.map((file, index) => {
        function edit(patch: Partial<TriggerFile>) {
          onChange({ ...value, file_inputs: files.map(f => f === file ? { ...file, ...patch } : f) })
        }
        return <div className="trigger-fields-row" key={index}>
          <label>名称<input value={file.id} required onChange={event => edit({ id: event.target.value })} /></label>
          <FileDock label="文件 Dock" value={file.dock_id} metadata={metadata} onChange={dock_id => edit({ dock_id })} />
          <label>相对路径<input value={file.path} required onChange={event => edit({ path: event.target.value })} /></label>
          <NierButton variant="danger" onClick={() => onChange({ ...value, file_inputs: files.filter(f => f !== file) })}>移除此文件</NierButton>
        </div>
      })}
      <NierButton onClick={() => onChange({ ...value, file_inputs: [...files, { id: '', dock_id: value.dock_id, path: '' }] })}>添加文件</NierButton>
    </fieldset>
  </>
}

export function ActionEditor({ action, metadata, startup, busy, onChange }: {
  action: DraftAction; metadata: TriggerMetadata | null; startup: boolean; busy: boolean; onChange: (next: DraftAction) => void
}) {
  const bot = action.type === 'call_bot' ? action : null
  const snapshot = bot?.snapshot
  const kind = bot && !bot.snapshot ? bot.kind : snapshot?.type ?? ''
  const selected = bot?.bot_id && metadata?.bots.get(bot.bot_id)
  const eligible = metadata && kind ? [...metadata.bots.values()].filter(b => eligibleBot(b, metadata, kind)) : []
  function replace(next: DraftAction) {
    if ((snapshot || (action.type === 'send_message' && action.input)) &&
      !window.confirm('将清除当前动作的配置和输入内容，确认继续？')) return
    onChange(next)
  }
  function update(snapshot: Snapshot) {
    if (bot?.bot_id) onChange({ type: 'call_bot', bot_id: bot.bot_id, snapshot })
  }
  return <section className="trigger-section" aria-label="动作">
    <div className="trigger-section-title"><h3>动作</h3>
      {bot && kind && <NierButton variant="quiet" className="trigger-reset" onClick={() => replace(emptyAction)}>
        <svg aria-hidden="true" viewBox="0 0 24 24"><path d="M4 11a8 8 0 1 1 2 7M4 5v6h6" /></svg>重置动作
      </NierButton>}
    </div>
    <Segments label="动作类型" value={action.type} options={[{ value: 'call_bot', label: '调用 Bot' },
      { value: 'send_message', label: '向当前 chief 发送消息', disabled: startup, title: startup ? '服务启动时只能调用 Bot' : undefined }]}
      onChange={type => replace(type === 'call_bot' ? emptyAction : { type, input: '' })} />
    {startup && <p className="trigger-prompt">服务启动时只能调用 Bot。要启动 chief 并发送指示，请选择绑定 chief Task 的 Bot。</p>}
    {action.type === 'send_message' ? <>
      <label className="trigger-editor-field">消息正文<textarea rows={6} value={action.input} onChange={event => onChange({ ...action, input: event.target.value })} /></label>
      <p className="trigger-prompt">触发时发送给当前 chief。若不可用，本次消息不会补发。</p>
    </> : <>
      <div className="trigger-fields-row">
        <div className="trigger-editor-field"><span>Bot 类型</span>
          <Segments<BotKind> label="Bot 类型" value={kind} options={botTypes} onChange={kind => replace({ type: 'call_bot', bot_id: '', kind, snapshot: null })} />
        </div>
        {kind && metadata && <div className="trigger-editor-field">
          <label htmlFor="trigger-bot">Bot</label>
          <select className="dock-form__input dock-form__select" id="trigger-bot" value={action.bot_id} required onChange={event => {
            const next = metadata.bots.get(event.target.value)
            if (next) replace(selectBot(next, metadata))
          }}>
            <option disabled value="">{eligible.length ? '请选择 Bot' : '没有可用的 Bot'}</option>
            {action.bot_id && !eligible.some(b => b.id === action.bot_id) && <option disabled value={action.bot_id}>
              {selected ? selected.name || selected.id : `${action.bot_id}（不可用）`}
            </option>}
            <GroupOptions items={eligible} groupOf={bot => bot.group}>{b => <option key={b.id} value={b.id}>{b.name || b.id}</option>}</GroupOptions>
          </select>
        </div>}
      </div>
      {!metadata && <p role="status">正在读取 Bot 与发起选项……</p>}
      {snapshot && metadata && <div className="trigger-launch-form" key={action.bot_id}>
        <h4>发起配置<span>{snapshot.type === 'task' ? `${taskName(snapshot.task_id, metadata)} · ${snapshot.launch.harness}`
          : snapshot.type === 'map' ? mapName(snapshot.map_file, metadata) : snapshot.script}</span></h4>
        {snapshot.type === 'task' ? <TaskFields value={snapshot} metadata={metadata} onChange={update} busy={busy} />
          : snapshot.type === 'map' ? <MapFields value={snapshot} metadata={metadata} onChange={update} busy={busy} />
            : <ScriptFields value={snapshot} metadata={metadata} onChange={update} busy={busy} />}
      </div>}
    </>}
  </section>
}
