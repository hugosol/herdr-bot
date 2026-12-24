import { useEffect, useId, useLayoutEffect, useRef, useState } from 'react'
import { NierButton } from '../app/NierButton'
import { LaunchStages } from '../agents/LaunchStages'
import { NierTitleText } from '../app/NierTitleText'
import { deleteTrigger, loadTriggerDocument, reloadTriggers, saveTrigger, type TriggerDocument } from '../controllers/triggerController'
import { TriggerLaunchDialog } from './TriggerLaunchDialog'
import { botKind } from '../controllers/botController'
import { actionLabels, CONDITION_NAMES, conditionDetails, readAction, readTrigger, readTriggerMetadata, taskName, type SendMessage, type Trigger, type TriggerAction, type TriggerCondition, type TriggerMetadata } from './triggerModel'
import './triggers.css'

const STATUS = { enabled: '已启用', disabled: '已停用', invalid: '无效' } as const
const SUCCESS = { save: '规则已保存并生效。', delete: '规则已删除。', reload: '规则已重新加载。' }
type DocumentAction = keyof typeof SUCCESS
const EMPTY_BOT: TriggerAction = { kind: 'bot', files: [] }

type LoadState =
  | { kind: 'loading' }
  | { kind: 'error'; message: string }
  | { kind: 'ready'; revision: string; triggers: Trigger[] }
type DraftAction = { type: 'call_bot'; configuration: unknown } | SendMessage
type Draft = { kind: 'create' | 'edit'; revision: string; trigger: Trigger; name: string; enabled: boolean; condition: TriggerCondition; action: DraftAction }

function ready({ revision, items }: TriggerDocument): LoadState {
  return { kind: 'ready', revision, triggers: items.map(readTrigger) }
}

export function TriggerPanel({ active }: { active: boolean }) {
  const [state, setState] = useState<LoadState>({ kind: 'loading' })
  const [metadata, setMetadata] = useState<TriggerMetadata | null>(null)
  const [selection, setSelection] = useState<Pick<Trigger, 'index' | 'id'> | null>(null)
  const [draft, setDraft] = useState<Draft | null>(null)
  const [launchOpen, setLaunchOpen] = useState(false)
  const [busy, setBusy] = useState<DocumentAction | null>(null)
  const [feedback, setFeedback] = useState<{ kind: 'error' | 'success'; text: string } | null>(null)
  const documentRequest = useRef(0)
  const heading = useRef<HTMLHeadingElement>(null)
  const previousButtonId = useRef<string | null>(null)
  const id = useId()

  useEffect(() => {
    if (!active) return
    const abort = new AbortController()
    const request = ++documentRequest.current
    void loadTriggerDocument(abort.signal).then(document => {
      if (!abort.signal.aborted && documentRequest.current === request) setState(ready(document))
    }, (error: Error) => {
      if (!abort.signal.aborted && documentRequest.current === request) setState({ kind: 'error', message: error.message })
    })
    return () => abort.abort()
  }, [active])

  // The first draft needs the full Bot catalog even when there are no saved rules.
  const editableBots = !!draft || (state.kind === 'ready' && state.triggers.some(rule => rule.definition && rule.action))
  useEffect(() => {
    if (!active || state.kind !== 'ready') return
    const abort = new AbortController()
    void readTriggerMetadata(state.triggers, editableBots, abort.signal).then(value => {
      if (!abort.signal.aborted) setMetadata(value)
    })
    return () => abort.abort()
  }, [active, state, editableBots])

  useLayoutEffect(() => {
    if (selection) heading.current?.focus()
    else if (previousButtonId.current) document.getElementById(previousButtonId.current)?.focus()
  }, [selection])

  const selected = draft?.trigger ?? (selection && state.kind === 'ready'
    ? state.triggers.find(trigger => trigger.index === selection.index && trigger.id === selection.id)
    : undefined)

  const botConfiguration = draft?.action.type === 'call_bot' ? draft.action.configuration : undefined
  const currentAction = draft?.action.type === 'call_bot' ? readAction(botConfiguration) ?? EMPTY_BOT : selected?.action
  const [conditionName, conditionFields] = conditionDetails(selected?.condition ?? null)

  async function updateDocument(action: DocumentAction) {
    if (busy) return
    setBusy(action)
    setFeedback(null)
    try {
      let document: TriggerDocument
      if (action === 'save') {
        if (!draft || !selected?.definition) return
        document = await saveTrigger({ revision: draft.revision, index: draft.kind === 'edit' ? selected.index : undefined, definition: {
          id: selected.id, name: draft.name.trim() || undefined, enabled: draft.enabled, condition: draft.condition,
          action: draft.action.type === 'call_bot' ? draft.action.configuration : draft.action,
        } })
        setSelection({ index: selected.index, id: selected.id })
        setDraft(null)
      } else if (action === 'delete') {
        if (!selected || draft || state.kind !== 'ready') return
        document = await deleteTrigger({ revision: state.revision, index: selected.index })
        const next = document.items[selected.index] ?? document.items.at(-1)
        previousButtonId.current = next ? `${id}-${next.index}` : `${id}-create`
        setSelection(null)
      } else {
        document = await reloadTriggers()
      }
      documentRequest.current++
      setState(ready(document))
      setFeedback({ kind: 'success', text: SUCCESS[action] })
    } catch (error) {
      setFeedback({ kind: 'error', text: error instanceof Error ? error.message : '未取得 Trigger 操作结果。' })
    } finally { setBusy(null) }
  }

  function createTrigger() {
    if (state.kind !== 'ready' || busy || draft) return
    const definition = { id: `trigger-${crypto.getRandomValues(new Uint32Array(4)).join('-')}`, enabled: false,
      condition: { type: 'startup' } as const, action: null }
    const trigger = readTrigger({ index: state.triggers.length, definition, error: null })
    previousButtonId.current = `${id}-create`
    setFeedback(null)
    setSelection({ index: trigger.index, id: trigger.id })
    setDraft({ kind: 'create', revision: state.revision, trigger, name: '', enabled: false,
      condition: definition.condition, action: { type: 'call_bot', configuration: null } })
  }

  function cancelEdit() {
    if (draft?.kind === 'create') setSelection(null)
    setDraft(null)
    setLaunchOpen(false)
    setFeedback(null)
  }

  return <div className="triggers nier-form">
    <header className="nier-toolbar trigger-toolbar">
      <h1><NierTitleText>Trigger</NierTitleText></h1>
      <div className="nier-toolbar-actions">
        <NierButton variant="quiet" disabled={busy !== null || draft !== null} onClick={() => void updateDocument('reload')}>
          <svg aria-hidden="true" viewBox="0 0 24 24"><path d="M20 11a8 8 0 1 0-2 6M20 5v6h-6" /></svg>
          {busy === 'reload' ? '正在加载规则……' : '重新加载规则'}
        </NierButton>
        <NierButton id={`${id}-create`} variant={selected ? 'secondary' : 'primary'} disabled={state.kind !== 'ready' || busy !== null || draft !== null} onClick={createTrigger}>
          <svg aria-hidden="true" viewBox="0 0 24 24"><path d="M5 12h14M12 5v14" /></svg>
          新增 Trigger
        </NierButton>
      </div>
    </header>
    {feedback && !draft && <p data-success={feedback.kind === 'success' || undefined} className={feedback.kind === 'error' ? 'dock-error' : 'trigger-notice'} role={feedback.kind === 'error' ? 'alert' : 'status'}>{feedback.text}</p>}
    {state.kind === 'loading' && <p className="trigger-notice" role="status">正在读取 Trigger 配置……</p>}
    {state.kind === 'error' && <p className="dock-error" role="alert">{state.message}</p>}
    {metadata && metadata.errors.length > 0 && <div className="trigger-metadata-error" role="alert">
      <p>部分目标名称不可用。Trigger 配置仍可查看。</p>
      <ul>{metadata.errors.map((message, index) => <li key={index}>{message}</li>)}</ul>
    </div>}
    {state.kind === 'ready' && (state.triggers.length === 0 ? !selected && <div className="nier-sheet nier-empty">
        <h2>没有配置 Trigger。</h2>
        <p>设置触发时间，自动调用 Bot 或向 Agent 发送消息。</p>
      </div> :
      <div className="nier-sheet trigger-catalog" hidden={!!selected}>
      <div className="trigger-columns" aria-hidden="true"><span>规则</span><span>状态</span><span>动作与目标</span><span>触发条件</span></div>
      <ul className="trigger-list" aria-label="Trigger 列表">
        {state.triggers.map(trigger => {
          const key = `${id}-${trigger.index}`
          const [name, fields] = conditionDetails(trigger.condition)
          return <li key={trigger.index}>
            <button type="button" id={key} className="trigger-row" aria-labelledby={`${key}-id`} aria-describedby={`${key}-summary`} disabled={busy !== null}
              onClick={() => { previousButtonId.current = key; cancelEdit(); setSelection({ index: trigger.index, id: trigger.id }) }}>
              <strong id={`${key}-id`}>{trigger.title}</strong>
              <span id={`${key}-summary`} className="trigger-summary">
                <TriggerStatus status={trigger.status} />
                <span className="trigger-target-summary">
                  <ActionKind action={trigger.action} />
                  {actionLabels(trigger.action, metadata).map(label => <span key={label}>{label}</span>)}
                </span>
                <span className="trigger-condition-summary">{name}{fields.map(([, value]) => ` · ${value}`).join('')}</span>
              </span>
            </button>
          </li>
        })}
      </ul>
      </div>)}
    {!selected && <p className="trigger-hint">修改配置文件后，请重新加载规则。</p>}
    {selected && <section className="nier-sheet trigger-detail" aria-labelledby={`${id}-detail`}>
      <NierButton variant="quiet" disabled={busy !== null} onClick={() => { cancelEdit(); setSelection(null) }}>← 返回 Trigger 列表</NierButton>
      <div className="trigger-detail-heading" data-creating={draft?.kind === 'create' || undefined}>
        <div className="trigger-identity">
          <h2 id={`${id}-detail`} tabIndex={-1} ref={heading}>{selected.title}</h2>
          {selected.name && selected.id && <p>ID：<code>{selected.id}</code></p>}
        </div>
        {draft ? <span className="trigger-draft-status">未保存</span> : <TriggerStatus status={selected.status} />}
        {!draft && state.kind === 'ready' && <div className="trigger-actions">
          {selected.definition && selected.condition && <NierButton variant="primary" disabled={busy !== null} onClick={() => {
            if (!selected.definition || !selected.condition) return
            setFeedback(null)
            const action: DraftAction = selected.action?.kind === 'message' && selected.action.target
              ? { type: 'send_message', target: selected.action.target, input: selected.action.input ?? '' }
              : { type: 'call_bot', configuration: selected.definition.action }
            setDraft({ kind: 'edit', revision: state.revision, trigger: selected, name: selected.name, enabled: selected.status === 'enabled', condition: selected.condition, action })
          }}>编辑规则</NierButton>}
          <NierButton variant="danger" disabled={busy !== null} onClick={() => {
            const target = selected.name ? `${selected.name}（${selected.id ?? `配置项 ${selected.index + 1}`}）` : selected.title
            if (window.confirm(`确认删除规则 ${target}？此操作无法撤销。`)) void updateDocument('delete')
          }}>{busy === 'delete' ? '正在删除……' : '删除规则'}</NierButton>
        </div>}
      </div>
      {draft && <label className="trigger-name">规则名称<input className="dock-form__input" value={draft.name} placeholder="留空时显示规则 ID"
        disabled={busy !== null} onChange={event => setDraft({ ...draft, name: event.target.value })} /></label>}
      {selected.invalid && <p className="dock-error" role="alert">配置无效：{selected.invalid.message}</p>}
      {!draft && selected.latestAgentLaunches && <section className="trigger-section" aria-labelledby={id + '-results'}>
        <h3 id={id + '-results'}>最近一次触发的 Agent 发起结果</h3>
        {selected.latestAgentLaunches.map(launch => <div key={launch.launchId}>
          <h4>{launch.name}</h4>
          <dl className="agent-result"><LaunchStages launch={launch} /></dl>
          {launch.failure && <p className="dock-error">{launch.failure.message}</p>}
        </div>)}
      </section>}
      <div className="trigger-detail-grid">
      <section className="trigger-section trigger-condition-section" aria-labelledby={`${id}-condition`}>
        <h3 id={`${id}-condition`}>触发条件</h3>
        {draft ? <fieldset className="trigger-condition-editor" disabled={busy !== null}>
          <label><input type="checkbox" checked={draft.enabled} onChange={event => setDraft({ ...draft, enabled: event.target.checked })} /> 启用规则</label>
          <ConditionControls value={draft.condition} onChange={condition => setDraft({ ...draft, condition })} />
        </fieldset> : <>
          <p>{conditionName}</p>
          {conditionFields.length > 0 && <dl className="trigger-fields">
            {conditionFields.map(([label, value]) => <div key={label}><dt>{label}</dt><dd>{value}</dd></div>)}
          </dl>}
        </>}
      </section>
      <section className="trigger-section" aria-labelledby={`${id}-action`}>
        <h3 id={`${id}-action`}>动作</h3>
        {draft && <fieldset className="trigger-condition-editor" disabled={busy !== null}>
          <label>动作类型<select className="dock-form__input dock-form__select" value={draft.action.type} onChange={event => {
            setLaunchOpen(false)
            setDraft({ ...draft, action: event.target.value === 'call_bot' ? { type: 'call_bot', configuration: null }
              : { type: 'send_message', target: { type: 'current_chief' }, input: '' } })
          }}>
            <option value="call_bot">调用 Bot</option>
            <option value="send_message">发送消息</option>
          </select></label>
          {draft.action.type === 'send_message' && <MessageControls action={draft.action} onChange={action => setDraft({ ...draft, action })} />}
        </fieldset>}
        {draft?.action.type === 'call_bot' && !botConfiguration
          ? <p className="trigger-prompt">选择 Bot 并配置发起参数后，即可保存规则。</p>
          : draft?.action.type !== 'send_message' && <ActionDetails action={currentAction ?? null} metadata={metadata} />}
        {draft?.action.type === 'call_bot' && <div className="trigger-actions">
          <NierButton variant={botConfiguration ? 'secondary' : 'primary'} disabled={!metadata || busy !== null} onClick={() => setLaunchOpen(true)}>编辑发起配置</NierButton>
          {!metadata && <p role="status">正在读取 Bot 与发起选项……</p>}
        </div>}
      </section>
      </div>
      {selected.invalid && <section className="trigger-section">
        <h3 id={`${id}-raw`}>原始定义</h3>
        <pre aria-labelledby={`${id}-raw`}>{JSON.stringify(selected.invalid.raw, null, 2)}</pre>
      </section>}
      {draft && <div className="trigger-actions trigger-save-actions">
        {feedback?.kind === 'error' && <p className="dock-error" role="alert">{feedback.text}</p>}
        <p>保存后生效，不会立即执行动作。</p>
        <NierButton disabled={busy !== null} onClick={cancelEdit}>取消编辑</NierButton>
        <NierButton variant="primary" disabled={busy !== null || (draft.action.type === 'call_bot' ? !botConfiguration
          : draft.action.target.type === 'agent' && !draft.action.target.agent_id.trim())} onClick={() => void updateDocument('save')}>
          {busy === 'save' ? '正在保存……' : '保存规则'}
        </NierButton>
      </div>}
    </section>}
    {active && launchOpen && draft && metadata && currentAction?.kind === 'bot' && <TriggerLaunchDialog action={currentAction} metadata={metadata}
      onClose={() => setLaunchOpen(false)} onConfirm={configuration => { setDraft({ ...draft, action: { type: 'call_bot', configuration } }); setLaunchOpen(false) }} />}
  </div>
}

function ConditionControls({ value, onChange }: { value: TriggerCondition; onChange: (condition: TriggerCondition) => void }) {
  return <>
    <label>条件类型<select className="dock-form__input dock-form__select" value={value.type} onChange={event => {
      switch (event.target.value) {
        case 'startup': onChange({ type: 'startup' }); break
        case 'once': onChange({ type: 'once', at: '' }); break
        case 'cron': onChange({ type: 'cron', expression: '', time_zone: 'UTC' }); break
      }
    }}>
      {Object.entries(CONDITION_NAMES).map(([type, name]) => <option key={type} value={type}>{name}</option>)}
    </select></label>
    {value.type === 'once' && <label>时间（RFC3339）<input className="dock-form__input" placeholder="2099-01-01T09:00:00+08:00" value={value.at}
      onChange={event => onChange({ ...value, at: event.target.value })} /></label>}
    {value.type === 'cron' && <>
      <label>Cron 表达式<input className="dock-form__input" placeholder="0 9 * * 1" value={value.expression}
        onChange={event => onChange({ ...value, expression: event.target.value })} /></label>
      <label>IANA 时区<input className="dock-form__input" placeholder="Asia/Shanghai" value={value.time_zone}
        onChange={event => onChange({ ...value, time_zone: event.target.value })} /></label>
    </>}
  </>
}

function MessageControls({ action, onChange }: { action: SendMessage; onChange: (action: SendMessage) => void }) {
  return <>
    <label>消息目标<select className="dock-form__input dock-form__select" value={action.target.type} onChange={event => {
      onChange({ ...action, target: event.target.value === 'agent' ? { type: 'agent', agent_id: '' } : { type: 'current_chief' } })
    }}>
      <option value="current_chief">当前 chief</option>
      <option value="agent">指定 Agent</option>
    </select></label>
    {action.target.type === 'agent' && <label>Agent ID<input className="dock-form__input" value={action.target.agent_id}
      onChange={event => onChange({ ...action, target: { type: 'agent', agent_id: event.target.value } })} /></label>}
    <label>消息正文<textarea className="dock-form__input trigger-message-input" rows={8} value={action.input}
      onChange={event => onChange({ ...action, input: event.target.value })} /></label>
  </>
}

function TriggerStatus({ status }: { status: Trigger['status'] }) {
  return <span className="trigger-status" data-status={status}>{STATUS[status]}</span>
}

function ActionKind({ action }: { action: TriggerAction | null }) {
  if (!action) return null
  return <span className="trigger-action-kind" data-kind={action.kind}>{action.kind === 'bot' ? '调用 Bot' : '发送消息'}</span>
}

function ActionDetails({ action, metadata }: { action: TriggerAction | null; metadata: TriggerMetadata | null }) {
  const id = useId()
  const [label, target] = actionLabels(action, metadata)
  if (!action) return <p>{label}</p>
  const bot = action.kind === 'bot' && action.botId ? metadata?.bots.get(action.botId) : undefined
  const map = botKind(bot) === 'map' || (action.kind === 'bot' && action.managerId !== undefined)
  const launch = action.kind === 'bot' ? action.launch : undefined
  return <div className="trigger-action">
    <p><ActionKind action={action} /><span>{label}</span>{target && <span>{target}</span>}</p>
    {action.kind === 'bot' && <dl className="trigger-fields">
      <div><dt>{map ? '管理者 Dock' : 'Dock'}</dt><dd>{action.dock ?? '未指定'}</dd></div>
      {map &&
        <div><dt>管理者 Task</dt><dd>{action.managerId === undefined ? '未指定' : taskName(action.managerId, metadata)}</dd></div>
      }
      {launch && <>
        <div><dt>harness</dt><dd>{launch.harness}</dd></div>
        {launch.harness !== 'pi-durable' && <div><dt>Suite</dt><dd>{launch.suite ?? '不选 Suite'}</dd></div>}
        <div><dt>model</dt><dd>{launch.model}</dd></div>
        <div><dt>thinking</dt><dd>{launch.thinking}</dd></div>
        {launch.harness !== 'pi-durable' &&
          <div><dt>初始 Skill</dt><dd>{launch.skill ?? '无'}</dd></div>
        }
        {launch.sendInitialMessage === false && <div><dt>初始指示</dt><dd>仅启动</dd></div>}
      </>}
      {map && action.files.map(file => <div key={file.id}><dt>文件输入 {file.id}</dt><dd>Dock：{file.dock_id} · <code>{file.path}</code></dd></div>)}
      {action.parameters && Object.entries(action.parameters).map(([id, text]) =>
        <div key={id}><dt>文本输入 {id}</dt><dd>{text === '' ? '（空文本）' : <pre>{text}</pre>}</dd></div>)}
    </dl>}
    {launch && <><p id={`${id}-prompt`}>Task prompt</p><pre aria-labelledby={`${id}-prompt`}>{launch.prompt}</pre></>}
    <p id={`${id}-input`}>{action.kind === 'bot' ? map ? '本次要求' : '初始输入' : '消息正文'}</p>
    {action.input === undefined ? <p>未指定</p> : <pre className="trigger-input-text" aria-labelledby={`${id}-input`}>{action.input}</pre>}
  </div>
}
