import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { NierButton } from '../app/NierButton'
import { GroupOptions } from '../app/entityGroups'
import { ChatInitialMessageField, ChatInputField, ChatNameRuleField, ChatPrompt, ChatWorkspaceField, ChatZoneField, chatTaskSelection, type ChatLaunchOptions } from '../chats/ChatLaunchFields'
import { loadMap, type WorkflowMap } from '../controllers/schedulerController'
import type { Task } from '../controllers/taskController'
import { validateTriggerAction } from '../controllers/triggerController'
import { fetchZones, type ZoneRegistration } from '../controllers/zoneController'
import { changeTaskModel, TaskModelControls } from '../tasks/TaskModelControls'
import { TaskSelectionControls, TaskSuiteControl } from '../tasks/TaskSelectionControls'
import { RunFileFields, RunLaunchFields } from '../workflow/launch/RunLaunchFields'
import { BOT_KIND_NAMES, botKind, eligibleBot, type BotAction, type BotKind, type CallBot, type TaskLaunchSnapshot, type TriggerFile, type TriggerMetadata } from './triggerModel'

const KINDS: BotKind[] = ['task', 'map', 'script']
type CommonDraft = { botId: string; zone: string; input: string; files: TriggerFile[] }
type Draft = CommonDraft & (
  | { kind: '' } | { kind: 'task'; launch?: TaskLaunchSnapshot }
  | { kind: 'map'; manager: string; parameters?: Record<string, Record<string, unknown>> } | { kind: 'script' }
)

function taskDefaults(task: Task, legacy = false): TaskLaunchSnapshot {
  const { agent, suite, skill, model, thinking } = chatTaskSelection(task)
  const fields = { model, thinking, prompt: task.prompt, chatNameRule: task.chatName }
  return agent === 'pi-durable' ? { ...fields, agent }
    : { ...fields, agent, suite, skill, workspaceTarget: legacy ? 'default' : 'current' }
}

function initialDraft(action: BotAction, metadata: TriggerMetadata): Draft {
  const common = { botId: action.botId ?? '', zone: action.zone ?? '', input: action.input ?? '', files: action.files }
  const bot = metadata.bots.get(common.botId)
  const kind = action.launch ? 'task' : action.managerId !== undefined || action.parameters ? 'map' : botKind(bot)
  if (kind === 'task') {
    const task = bot?.task_id ? metadata.tasks.get(bot.task_id) : undefined
    return { ...common, kind, launch: action.launch ?? (task && taskDefaults(task, true)) }
  }
  if (kind === 'map') return { ...common, kind, manager: action.managerId ?? '', parameters: action.parameters }
  return { ...common, kind: kind ?? '' }
}

function emptyDraft(kind: Draft['kind']): Draft {
  const common = { botId: '', zone: '', input: '', files: [] }
  return kind === 'map' ? { ...common, kind, manager: '', parameters: {} } : { ...common, kind }
}

export function TriggerLaunchDialog({ action, metadata, onConfirm, onClose }: {
  action: BotAction; metadata: TriggerMetadata; onConfirm: (action: CallBot) => void; onClose: () => void
}) {
  const [draft, setDraft] = useState(() => initialDraft(action, metadata))
  const [zones, setZones] = useState<ZoneRegistration[] | null>(metadata.zones)
  const [zoneError, setZoneError] = useState<string | null>(null)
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
  const declarations = (loadedMap && 'definition' in loadedMap ? loadedMap.definition.map_input_rule?.files : undefined) ?? []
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
    if (metadata.zones !== null) return
    let cancelled = false
    void fetchZones().then(result => {
      if (cancelled) return
      if (result.kind === 'ok') setZones(result.zones)
      else setZoneError(result.kind === 'rejected' ? result.message : '无法读取已登记 zone。')
    })
    return () => { cancelled = true }
  }, [metadata.zones])

  useEffect(() => {
    if (!mapFile) return
    const abort = new AbortController()
    void loadMap(mapFile, abort.signal).then(definition => {
      if (abort.signal.aborted) return
      setMap({ file: mapFile, definition })
      const manager = definition.default_manager_task_id?.trim()
      const zone = definition.default_zone?.trim()
      if (manager || zone) setDraft(value => {
        if (value.kind !== 'map' || metadata.bots.get(value.botId)?.map_file !== mapFile) return value
        return { ...value, manager: value.manager || manager || '', zone: value.zone || zone || '' }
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
        if (!value.launch || (value.launch.agent === 'pi-durable') !== (task.agent === 'pi-durable')) {
          const launch = taskDefaults(task)
          if (value.launch?.sendInitialMessage === false) launch.sendInitialMessage = false
          return { ...value, botId, launch, zone: value.zone || task.defaultZone || '' }
        }
      }
      return { ...value, botId }
    })
  }

  function changeTask(patch: Partial<ChatLaunchOptions>) {
    setDraft(value => {
      if (value.kind !== 'task' || !value.launch) return value
      const { agent, model, thinking, prompt, chatNameRule, sendInitialMessage, ...herdr } = patch
      const common = { model: model ?? value.launch.model, thinking: thinking ?? value.launch.thinking,
        prompt: prompt ?? value.launch.prompt, chatNameRule: chatNameRule ?? value.launch.chatNameRule,
        ...(sendInitialMessage !== undefined && { sendInitialMessage: sendInitialMessage ? undefined : false }) }
      const launch = value.launch.agent === 'pi-durable' ? { ...value.launch, ...common }
        : { ...value.launch, ...herdr, ...common, agent: agent === 'pi' || agent === 'omp' ? agent : value.launch.agent }
      return { ...value, launch }
    })
    setError(null)
  }

  function setMapFile(id: string, patch: Partial<Pick<TriggerFile, 'path' | 'zone_id'>>) {
    const binding = draft.files.find(file => file.id === id)
    const next = { id, zone_id: draft.zone, path: '', ...binding, ...patch }
    common({ files: binding ? draft.files.map(file => file === binding ? next : file) : [...draft.files, next] })
  }

  const canConfirm = !!available && zones !== null && !!kind &&
    (kind !== 'task' || !!draft.launch) && (kind !== 'map' || (loadedMap !== null && 'definition' in loadedMap))

  async function confirm() {
    if (busy || !canConfirm) return
    const next: CallBot = { type: 'call_bot', bot_id: draft.botId, zone_id: draft.zone, input: draft.input,
      file_inputs: kind === 'map' ? draft.files.filter(file => file.path !== '') : draft.files }
    if (draft.kind === 'task' && draft.launch) next.task_launch = draft.launch
    if (draft.kind === 'map') {
      if (draft.manager) next.manager_task_id = draft.manager
      if (draft.parameters) next.parameters = draft.parameters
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
  const legacyFiles = kind === 'task' && sendInitialMessage ? draft.files : kind === 'map' && loadedMap && 'definition' in loadedMap
    ? draft.files.filter(file => !declarations.some(decl => decl.id === file.id)) : []
  return <dialog ref={dialog} className="zone-dialog zone-modal--native nier-sheet trigger-launch-dialog" aria-labelledby="trigger-launch-title"
    onCancel={event => { event.preventDefault(); if (!busy) onClose() }}>
    <form className="trigger-launch-form" noValidate onSubmit={event => { event.preventDefault(); void confirm() }}>
      <h2 id="trigger-launch-title" className="zone-dialog__title">发起配置</h2>
      <p className="zone-dialog__hint">确认后只更新当前草稿。已填写的发起选项优先；Map 未填写的管理者 Task 和 zone 使用 Map 默认值。</p>
      <label className="zone-form__label" htmlFor="trigger-bot-kind">发起类型</label>
      <select id="trigger-bot-kind" ref={typeField} className="zone-form__input zone-form__select" value={kind} disabled={busy}
        onChange={event => {
          const next = KINDS.find(value => value === event.target.value) ?? ''
          setDraft(emptyDraft(next))
          setError(null)
          setNotice(null)
        }}>
        <option value="">请选择发起类型</option>
        {KINDS.map(value => <option key={value} value={value}>{BOT_KIND_NAMES[value]}</option>)}
      </select>
      <label className="zone-form__label" htmlFor="trigger-bot">Bot</label>
      <select id="trigger-bot" className="zone-form__input zone-form__select" value={draft.botId} disabled={!kind || busy} onChange={event => changeBot(event.target.value)}>
        <option value="">请选择 Bot</option>
        {draft.botId && !available && <option value={draft.botId} disabled>{draft.botId}（不可用）</option>}
        {kind && <GroupOptions items={[...metadata.bots.values()].filter(bot => eligibleBot(bot, metadata, kind))} groupOf={bot => bot.group}>
          {bot => <option key={bot.id} value={bot.id}>{bot.name || bot.id}</option>}
        </GroupOptions>}
      </select>
      {kind === 'task' && launch && taskOptions && <>
        <ChatZoneField id="trigger-zone" value={draft.zone} zones={zones} disabled={busy} onChange={zone => common({ zone })} />
        <ChatInitialMessageField value={sendInitialMessage} disabled={busy} onChange={sendInitialMessage => changeTask({ sendInitialMessage })} />
        {launch.agent === 'pi-durable' ? <>
          <p>agent：pi-durable</p>
          <TaskModelControls value={launch} options={taskOptions} prefix="trigger" disabled={busy} onModel={model => {
            const { notice, ...patch } = changeTaskModel(launch, model, taskOptions)
            changeTask(patch)
            setNotice(notice)
          }} onThinking={thinking => changeTask({ thinking })} />
          {notice && <p className="zone-feedback" role="status">{notice}</p>}
        </> : <>
          <TaskSelectionControls value={launch} options={{ ...taskOptions, agents: taskOptions.agents.filter(agent => agent !== 'pi-durable') }}
            prefix="trigger" disabled={busy} showSkill={sendInitialMessage} notice={notice} onNotice={setNotice} onChange={changeTask} />
          <TaskSuiteControl value={launch} options={taskOptions} prefix="trigger" disabled={busy} onChange={suite => changeTask({ suite })} />
          <ChatWorkspaceField id="trigger-workspace" value={launch.workspaceTarget} disabled={busy} onChange={workspaceTarget => changeTask({ workspaceTarget })} />
        </>}
        {sendInitialMessage && <>
          <ChatPrompt id="trigger-task-prompt" value={launch.prompt} disabled={busy} onChange={prompt => changeTask({ prompt })} />
          <ChatInputField id="trigger-initial-input" value={draft.input} disabled={busy} onChange={input => common({ input })} />
        </>}
        <ChatNameRuleField id="trigger-chat-name" value={launch.chatNameRule} disabled={busy} onChange={chatNameRule => changeTask({ chatNameRule })}
          hint="可修改固定文字；占位符会在每次发起时转换。" />
      </>}
      {kind === 'map' && mapFile && <div className="trigger-run-fields">
        <RunLaunchFields input={{ zone: draft.zone, managerTaskId: draft.manager, userInput: draft.input, parameters: draft.parameters }}
          onChange={patch => {
            setDraft(value => value.kind === 'map' ? { ...value, zone: patch.zone ?? value.zone, manager: patch.managerTaskId ?? value.manager,
              input: patch.userInput ?? value.input, parameters: patch.parameters ?? value.parameters } : value)
            setError(null)
          }} declarations={declarations} tasks={[...metadata.tasks.values()].filter(task => task.taskType === 'manager' && task.agent === 'pi-durable')} zones={zones ?? []} loading={zones === null}
          busy={busy} prefix="trigger" requirements={loadedMap && 'definition' in loadedMap ? loadedMap.definition.map_input_rule?.description ?? '' : ''} />
        {loadedMap === null && <p role="status">正在读取 Map 输入要求……</p>}
        {loadedMap && 'error' in loadedMap && <p role="alert">{loadedMap.error}</p>}
        {loadedMap && 'definition' in loadedMap && <RunFileFields declarations={declarations} disabled={busy} prefix="trigger"
          pathFor={id => draft.files.find(file => file.id === id)?.path ?? ''} onPath={(id, path) => setMapFile(id, { path })}
          renderZone={id => <ZoneSelect label={`文件 ${id} 的 zone`} value={draft.files.find(file => file.id === id)?.zone_id ?? draft.zone}
            zones={zones ?? []} onChange={zone_id => setMapFile(id, { zone_id })} />} />}
      </div>}
      {kind === 'script' && available && <>
        <ChatZoneField id="trigger-zone" value={draft.zone} zones={zones} disabled={busy} onChange={zone => common({ zone })} />
        <ChatInputField id="trigger-initial-input" value={draft.input} disabled={busy} onChange={input => common({ input })} />
        <fieldset className="trigger-script-files" disabled={busy}>
          <legend>文件输入</legend>
          {draft.files.map((file, index) => {
            const edit = (patch: Partial<TriggerFile>) => common({ files: draft.files.map((value, i) => i === index ? { ...value, ...patch } : value) })
            return <div key={index} className="trigger-script-file">
              <label>名称<input value={file.id} onChange={event => edit({ id: event.target.value })} /></label>
              <ZoneSelect label="文件 zone" value={file.zone_id} zones={zones ?? []} onChange={zone_id => edit({ zone_id })} />
              <label>相对路径<input value={file.path} onChange={event => edit({ path: event.target.value })} /></label>
              <NierButton onClick={() => common({ files: draft.files.filter((_, i) => i !== index) })}>移除此文件</NierButton>
            </div>
          })}
          <NierButton onClick={() => common({ files: [...draft.files, { id: '', zone_id: draft.zone, path: '' }] })}>添加文件</NierButton>
        </fieldset>
      </>}
      {legacyFiles.length > 0 && <fieldset className="trigger-script-files" disabled={busy}>
        <legend>{kind === 'task' ? '已有文件输入' : '当前 Map 未使用的文件输入'}</legend>
        <ul>{legacyFiles.map(file => <li key={file.id}><strong>{file.id}</strong> · Zone：{file.zone_id} · <code>{file.path}</code>{' '}
          <NierButton onClick={() => common({ files: draft.files.filter(value => value !== file) })}>移除 {file.id}</NierButton>
        </li>)}</ul>
      </fieldset>}
      {zoneError && <p className="zone-error" role="alert">{zoneError}</p>}
      {error && <p className="zone-error" role="alert">{error}</p>}
      <div className="zone-dialog__actions">
        <NierButton disabled={busy} onClick={onClose}>取消</NierButton>
        <NierButton type="submit" variant="primary" disabled={!canConfirm || busy}>{busy ? '正在校验……' : '确认发起配置'}</NierButton>
      </div>
    </form>
  </dialog>
}

function ZoneSelect({ label, value, zones, onChange }: { label: string; value: string; zones: ZoneRegistration[]; onChange: (value: string) => void }) {
  return <label>{label}<select value={value} onChange={event => onChange(event.target.value)}>
    <option value="">请选择已登记 zone</option>
    {value && !zones.some(zone => zone.id === value) && <option value={value} disabled>{value}（不可用）</option>}
    {zones.map(zone => <option key={zone.id} value={zone.id}>{zone.id}</option>)}
  </select></label>
}
