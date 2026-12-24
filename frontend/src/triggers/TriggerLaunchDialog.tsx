import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { NierButton } from '../app/NierButton'
import { GroupOptions } from '../app/entityGroups'
import { AgentInitialMessageField, AgentInputField, AgentPrompt, AgentDockField, agentTaskSelection, type AgentLaunchOptions } from '../agents/AgentLaunchFields'
import { loadMap, mapFileInputs, type WorkflowMap } from '../controllers/schedulerController'
import type { Task } from '../controllers/taskController'
import { validateTriggerAction } from '../controllers/triggerController'
import { fetchDocks, type DockRegistration } from '../controllers/dockController'
import { changeTaskModel, TaskModelControls } from '../tasks/TaskModelControls'
import { TaskSelectionControls, TaskSuiteControl } from '../tasks/TaskSelectionControls'
import { RunFileFields, RunLaunchFields } from '../workflow/launch/RunLaunchFields'
import { BOT_TARGETS, botKind } from '../controllers/botController'
import { eligibleBot, type BotAction, type CallBot, type TaskLaunchSnapshot, type TriggerFile, type TriggerMetadata } from './triggerModel'

type CommonDraft = { botId: string; dock: string; input: string; files: TriggerFile[] }
type Draft = CommonDraft & (
  | { kind: '' } | { kind: 'task'; launch?: TaskLaunchSnapshot }
  | { kind: 'map'; manager: string; parameters?: BotAction['parameters'] } | { kind: 'script' }
)

function taskDefaults(task: Task): TaskLaunchSnapshot {
  const { harness, suite, skill, model, thinking } = agentTaskSelection(task)
  const fields = { model, thinking, prompt: task.prompt }
  return harness === 'pi-durable' ? { ...fields, harness }
    : { ...fields, harness, suite, skill }
}

function initialDraft(action: BotAction, metadata: TriggerMetadata): Draft {
  const common = { botId: action.botId ?? '', dock: action.dock ?? '', input: action.input ?? '', files: action.files }
  const bot = metadata.bots.get(common.botId)
  const kind = action.launch ? 'task' : action.managerId !== undefined || action.parameters ? 'map' : botKind(bot)
  if (kind === 'task') {
    const task = bot?.task_id ? metadata.tasks.get(bot.task_id) : undefined
    return { ...common, kind, launch: action.launch ?? (task && taskDefaults(task)) }
  }
  if (kind === 'map') return { ...common, kind, manager: action.managerId ?? '', parameters: action.parameters }
  return { ...common, kind: kind ?? '' }
}

function emptyDraft(kind: Draft['kind']): Draft {
  const common = { botId: '', dock: '', input: '', files: [] }
  return kind === 'map' ? { ...common, kind, manager: '', parameters: {} } : { ...common, kind }
}

export function TriggerLaunchDialog({ action, metadata, onConfirm, onClose }: {
  action: BotAction; metadata: TriggerMetadata; onConfirm: (action: CallBot) => void; onClose: () => void
}) {
  const [draft, setDraft] = useState(() => initialDraft(action, metadata))
  const [docks, setDocks] = useState<DockRegistration[] | null>(metadata.docks)
  const [dockError, setDockError] = useState<string | null>(null)
  const [map, setMap] = useState<{ file: string; definition: WorkflowMap } | { file: string; error: string } | null>(null)
  const [notice, setNotice] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const dialog = useRef<HTMLDialogElement>(null)
  const typeField = useRef<HTMLSelectElement>(null)
  const selected = metadata.bots.get(draft.botId)
  const kind = draft.kind
  const available = !!kind && selected !== undefined && eligibleBot(selected, metadata, kind)
  const mapFile = kind === 'map' && available ? selected?.map_file : undefined
  const loadedMap = map?.file === mapFile ? map : null
  const definition = loadedMap && 'definition' in loadedMap ? loadedMap.definition : undefined
  const declarations = definition ? mapFileInputs(definition) : []
  useLayoutEffect(() => {
    const element = dialog.current
    const previous = document.activeElement
    element?.showModal()
    typeField.current?.focus()
    return () => {
      element?.close()
      if (previous instanceof HTMLElement) previous.focus()
    }
  }, [])

  useEffect(() => {
    if (metadata.docks !== null) return
    let cancelled = false
    void fetchDocks().then(result => {
      if (cancelled) return
      if (result.kind === 'ok') setDocks(result.docks)
      else setDockError(result.kind === 'rejected' ? result.message : '无法读取已登记 Dock。')
    })
    return () => { cancelled = true }
  }, [metadata.docks])

  useEffect(() => {
    if (!mapFile) return
    const abort = new AbortController()
    void loadMap(mapFile, abort.signal).then(definition => {
      if (abort.signal.aborted) return
      setMap({ file: mapFile, definition })
      const manager = definition.default_manager_task_id?.trim()
      const dock = definition.default_dock?.trim()
      if (manager || dock) setDraft(value => {
        if (value.kind !== 'map' || metadata.bots.get(value.botId)?.map_file !== mapFile) return value
        return { ...value, manager: value.manager || manager || '', dock: value.dock || dock || '' }
      })
    }, (failure: Error) => {
      if (!abort.signal.aborted) setMap({ file: mapFile, error: failure.message })
    })
    return () => abort.abort()
  }, [mapFile])

  function common(patch: Partial<CommonDraft>) {
    setDraft(value => ({ ...value, ...patch }))
    setError(null)
  }

  function changeBot(botId: string) {
    setError(null)
    setDraft(value => {
      if (value.kind === 'task') {
        const target = metadata.bots.get(botId)?.task_id
        const task = target ? metadata.tasks.get(target) : undefined
        if (!task) return { ...value, botId, launch: undefined }
        if (!value.launch || (value.launch.harness === 'pi-durable') !== (task.harness === 'pi-durable')) {
          const launch = taskDefaults(task)
          if (value.launch?.sendInitialMessage === false) launch.sendInitialMessage = false
          return { ...value, botId, launch, dock: value.dock || task.defaultDock || '' }
        }
      }
      return { ...value, botId }
    })
  }

  function changeTask(patch: Partial<AgentLaunchOptions>) {
    setDraft(value => {
      if (value.kind !== 'task' || !value.launch) return value
      const { harness, model, thinking, prompt, sendInitialMessage, ...herdr } = patch
      const common = { model: model ?? value.launch.model, thinking: thinking ?? value.launch.thinking,
        prompt: prompt ?? value.launch.prompt,
        ...(sendInitialMessage !== undefined && { sendInitialMessage: sendInitialMessage ? undefined : false as const }) }
      const launch = value.launch.harness === 'pi-durable' ? { ...value.launch, ...common }
        : { ...value.launch, ...herdr, ...common, harness: harness === 'pi' || harness === 'omp' ? harness : value.launch.harness }
      return { ...value, launch }
    })
    setError(null)
  }

  function setMapFile(id: string, patch: Partial<Pick<TriggerFile, 'path' | 'dock_id'>>) {
    const binding = draft.files.find(file => file.id === id)
    const next = { id, dock_id: draft.dock, path: '', ...binding, ...patch }
    common({ files: binding ? draft.files.map(file => file === binding ? next : file) : [...draft.files, next] })
  }

  const canConfirm = !!available && docks !== null && !!kind &&
    (kind !== 'task' || !!draft.launch) && (kind !== 'map' || (loadedMap !== null && 'definition' in loadedMap))

  async function confirm() {
    if (busy || !canConfirm) return
    const next: CallBot = { type: 'call_bot', bot_id: draft.botId, dock_id: draft.dock, input: draft.input,
      file_inputs: kind === 'map' ? draft.files.filter(file => file.path !== '') : draft.files }
    if (draft.kind === 'task' && draft.launch) next.task_launch = draft.launch
    if (draft.kind === 'map') {
      if (draft.manager) next.manager_task_id = draft.manager
      if (draft.parameters && Object.keys(draft.parameters).length) next.parameters = draft.parameters
    }
    setBusy(true)
    setError(null)
    try {
      await validateTriggerAction(next)
      onConfirm(next)
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : '无法校验发起配置。')
    } finally { setBusy(false) }
  }

  const launch = kind === 'task' ? draft.launch : undefined
  const sendInitialMessage = launch?.sendInitialMessage !== false
  const { taskOptions } = metadata
  const legacyFiles = kind === 'task' && sendInitialMessage ? draft.files : definition
    ? draft.files.filter(file => !declarations.some(decl => decl.mode === 'file' && decl.id === file.id)) : []
  const unusedTexts = draft.kind === 'map' && definition ? Object.entries(draft.parameters ?? {}).filter(([id]) =>
    !declarations.some(decl => decl.mode === 'text' && decl.id === id)) : []
  return <dialog ref={dialog} className="dock-dialog dock-modal--native nier-sheet trigger-launch-dialog" aria-labelledby="trigger-launch-title" closedby="none"
    onCancel={event => event.preventDefault()}>
    <form className="trigger-launch-form" noValidate onSubmit={event => { event.preventDefault(); void confirm() }}>
      <h2 id="trigger-launch-title" className="dock-dialog__title">发起配置</h2>
      <p className="dock-dialog__hint">确认后只更新当前草稿。已填写的发起选项优先；Map 未填写的管理者 Task 和 Dock 使用 Map 默认值。</p>
      <label className="dock-form__label" htmlFor="trigger-bot-kind">发起类型</label>
      <select id="trigger-bot-kind" ref={typeField} className="dock-form__input dock-form__select" value={kind} disabled={busy}
        onChange={event => {
          const next = BOT_TARGETS.find(target => target.kind === event.target.value)?.kind ?? ''
          setDraft(emptyDraft(next))
          setError(null)
          setNotice(null)
        }}>
        <option value="">请选择发起类型</option>
        {BOT_TARGETS.map(({ kind, name }) => <option key={kind} value={kind}>{name}</option>)}
      </select>
      <label className="dock-form__label" htmlFor="trigger-bot">Bot</label>
      <select id="trigger-bot" className="dock-form__input dock-form__select" value={draft.botId} disabled={!kind || busy} onChange={event => changeBot(event.target.value)}>
        <option value="">请选择 Bot</option>
        {draft.botId && !available && <option value={draft.botId} disabled>{draft.botId}（不可用）</option>}
        {kind && <GroupOptions items={[...metadata.bots.values()].filter(bot => eligibleBot(bot, metadata, kind))} groupOf={bot => bot.group}>
          {bot => <option key={bot.id} value={bot.id}>{bot.name || bot.id}</option>}
        </GroupOptions>}
      </select>
      {kind === 'task' && launch && taskOptions && <>
        <AgentDockField id="trigger-dock" value={draft.dock} docks={docks} disabled={busy} onChange={dock => common({ dock })} />
        <AgentInitialMessageField value={sendInitialMessage} disabled={busy} onChange={sendInitialMessage => changeTask({ sendInitialMessage })} />
        {launch.harness === 'pi-durable' ? <>
          <p>harness：pi-durable</p>
          <TaskModelControls value={launch} options={taskOptions} prefix="trigger" disabled={busy} onModel={model => {
            const { notice, ...patch } = changeTaskModel(launch, model, taskOptions)
            changeTask(patch)
            setNotice(notice)
          }} onThinking={thinking => changeTask({ thinking })} />
          {notice && <p className="dock-feedback" role="status">{notice}</p>}
        </> : <>
          <TaskSelectionControls value={launch} options={{ ...taskOptions, harnesses: taskOptions.harnesses.filter(harness => harness !== 'pi-durable') }}
            prefix="trigger" disabled={busy} showSkill={sendInitialMessage} notice={notice} onNotice={setNotice} onChange={changeTask} />
          <TaskSuiteControl value={launch} options={taskOptions} prefix="trigger" disabled={busy} onChange={suite => changeTask({ suite })} />
        </>}
        {sendInitialMessage && <>
          <AgentPrompt id="trigger-task-prompt" value={launch.prompt} disabled={busy} onChange={prompt => changeTask({ prompt })} />
          <AgentInputField id="trigger-initial-input" value={draft.input} disabled={busy} onChange={input => common({ input })} />
        </>}
      </>}
      {kind === 'map' && mapFile && <div className="trigger-run-fields">
        <RunLaunchFields input={{ dock: draft.dock, managerTaskId: draft.manager, userInput: draft.input, parameters: draft.parameters }}
          onChange={patch => {
            setDraft(value => value.kind === 'map' ? { ...value, dock: patch.dock ?? value.dock, manager: patch.managerTaskId ?? value.manager,
              input: patch.userInput ?? value.input, parameters: patch.parameters ?? value.parameters } : value)
            setError(null)
          }} declarations={declarations} tasks={[...metadata.tasks.values()].filter(task => task.taskType === 'manager' && task.harness === 'pi-durable')} docks={docks ?? []} loading={docks === null}
          busy={busy} prefix="trigger" requirements={definition?.description ?? ''} />
        {loadedMap === null && <p role="status">正在读取 Map 输入要求……</p>}
        {loadedMap && 'error' in loadedMap && <p role="alert">{loadedMap.error}</p>}
        {definition && <RunFileFields declarations={declarations} disabled={busy} prefix="trigger" docks={docks ?? []}
          dockFor={id => draft.files.find(file => file.id === id)?.dock_id ?? draft.dock}
          pathFor={id => draft.files.find(file => file.id === id)?.path ?? ''} onPath={(id, path) => setMapFile(id, { path })}
          renderDock={id => <DockSelect label={`文件 ${id} 的 Dock`} value={draft.files.find(file => file.id === id)?.dock_id ?? draft.dock}
            docks={docks ?? []} onChange={dock_id => setMapFile(id, { dock_id })} />} />}
      </div>}
      {kind === 'script' && available && <>
        <AgentDockField id="trigger-dock" value={draft.dock} docks={docks} disabled={busy} onChange={dock => common({ dock })} />
        <AgentInputField id="trigger-initial-input" value={draft.input} disabled={busy} onChange={input => common({ input })} />
        <fieldset className="trigger-script-files" disabled={busy}>
          <legend>文件输入</legend>
          {draft.files.map((file, index) => {
            const edit = (patch: Partial<TriggerFile>) => common({ files: draft.files.map((value, i) => i === index ? { ...value, ...patch } : value) })
            return <div key={index} className="trigger-script-file">
              <label>名称<input value={file.id} onChange={event => edit({ id: event.target.value })} /></label>
              <DockSelect label="文件 Dock" value={file.dock_id} docks={docks ?? []} onChange={dock_id => edit({ dock_id })} />
              <label>相对路径<input value={file.path} onChange={event => edit({ path: event.target.value })} /></label>
              <NierButton onClick={() => common({ files: draft.files.filter((_, i) => i !== index) })}>移除此文件</NierButton>
            </div>
          })}
          <NierButton onClick={() => common({ files: [...draft.files, { id: '', dock_id: draft.dock, path: '' }] })}>添加文件</NierButton>
        </fieldset>
      </>}
      {unusedTexts.length > 0 && <fieldset className="trigger-script-files" disabled={busy}>
        <legend>当前 Map 未使用的文本输入</legend>
        <ul>{unusedTexts.map(([id, text]) => <li key={id}><strong>{id}</strong><pre>{text || '（空文本）'}</pre>
          <NierButton onClick={() => {
            if (draft.kind !== 'map') return
            const parameters = { ...draft.parameters }
            delete parameters[id]
            setDraft({ ...draft, parameters })
            setError(null)
          }}>移除文本 {id}</NierButton>
        </li>)}</ul>
      </fieldset>}
      {legacyFiles.length > 0 && <fieldset className="trigger-script-files" disabled={busy}>
        <legend>{kind === 'task' ? '已有文件输入' : '当前 Map 未使用的文件输入'}</legend>
        <ul>{legacyFiles.map(file => <li key={file.id}><strong>{file.id}</strong> · Dock：{file.dock_id} · <code>{file.path}</code>{' '}
          <NierButton onClick={() => common({ files: draft.files.filter(value => value !== file) })}>移除 {file.id}</NierButton>
        </li>)}</ul>
      </fieldset>}
      {dockError && <p className="dock-error" role="alert">{dockError}</p>}
      {error && <p className="dock-error" role="alert">{error}</p>}
      <div className="dock-dialog__actions">
        <NierButton disabled={busy} onClick={onClose}>取消</NierButton>
        <NierButton type="submit" variant="primary" disabled={!canConfirm || busy}>{busy ? '正在校验……' : '确认发起配置'}</NierButton>
      </div>
    </form>
  </dialog>
}

function DockSelect({ label, value, docks, onChange }: { label: string; value: string; docks: DockRegistration[]; onChange: (value: string) => void }) {
  return <label>{label}<select value={value} onChange={event => onChange(event.target.value)}>
    <option value="">请选择已登记 Dock</option>
    {value && !docks.some(dock => dock.id === value) && <option value={value} disabled>{value}（不可用）</option>}
    {docks.map(dock => <option key={dock.id} value={dock.id}>{dock.id}</option>)}
  </select></label>
}
