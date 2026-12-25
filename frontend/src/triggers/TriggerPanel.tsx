import { useEffect, useId, useLayoutEffect, useRef, useState } from 'react'
import { NierButton } from '../app/NierButton'
import { NierTitleText } from '../app/NierTitleText'
import { deleteTrigger, loadTriggerDocument, reloadTriggers, saveTrigger, TriggerRejection, type TriggerDocument } from '../controllers/triggerController'
import { ActionEditor } from './ActionEditor'
import { ConditionEditor } from './ConditionEditor'
import { TriggerCatalog } from './TriggerCatalog'
import { RuleId, TriggerDetails } from './TriggerDetails'
import { emptyAction, readTrigger, readTriggerMetadata, type DraftAction, type Trigger, type TriggerCondition, type TriggerMetadata } from './triggerModel'
import './triggers.css'
import './triggerDetail.css'

const SUCCESS = { save: '规则已保存并生效。', delete: '规则已删除。', reload: '规则已重新加载。' }
type DocumentAction = keyof typeof SUCCESS | { toggle: Trigger }
type LoadState =
  | { kind: 'loading' }
  | { kind: 'error'; message: string }
  | { kind: 'ready'; revision: string; triggers: Trigger[] }
type Draft = {
  source: Trigger | null; revision: string; id: string; index: number; name: string; enabled: boolean
  condition: TriggerCondition; action: DraftAction; dirty: boolean
}

function ready({ revision, items }: TriggerDocument): LoadState {
  return { kind: 'ready', revision, triggers: items.map(readTrigger) }
}

export function TriggerPanel({ active }: { active: boolean }) {
  const [state, setState] = useState<LoadState>({ kind: 'loading' })
  const [metadata, setMetadata] = useState<TriggerMetadata | null>(null)
  const [selection, setSelection] = useState<Pick<Trigger, 'index' | 'id'> | null>(null)
  const [draft, setDraft] = useState<Draft | null>(null)
  const [busy, setBusy] = useState<DocumentAction | null>(null)
  const [feedback, setFeedback] = useState<{ kind: 'error' | 'success'; text: string; index?: number } | null>(null)
  const documentRequest = useRef(0)
  const heading = useRef<HTMLHeadingElement>(null)
  const form = useRef<HTMLFormElement>(null)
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

  const selected = draft ? draft.source : selection && state.kind === 'ready'
    ? state.triggers.find(trigger => trigger.index === selection.index && trigger.id === selection.id) : null
  const editing = !!draft
  const needBots = draft ? draft.action.type === 'call_bot' : !selected?.invalid && selected?.action?.type === 'call_bot'
  useEffect(() => {
    if (!active || !needBots) return
    const abort = new AbortController()
    const snapshot = selected?.action?.type === 'call_bot' ? selected.action.snapshot : null
    void readTriggerMetadata(snapshot, editing, abort.signal).then(value => {
      if (!abort.signal.aborted) setMetadata(value)
    })
    return () => { abort.abort(); setMetadata(null) }
  }, [active, selected, editing, needBots])

  useLayoutEffect(() => {
    if (selection || editing) heading.current?.focus()
    else if (previousButtonId.current) document.getElementById(previousButtonId.current)?.focus()
  }, [selection, editing])

  useEffect(() => {
    if (!draft?.dirty) return
    function protect(event: BeforeUnloadEvent) { event.preventDefault(); event.returnValue = true }
    window.addEventListener('beforeunload', protect)
    return () => window.removeEventListener('beforeunload', protect)
  }, [draft?.dirty])

  function begin(source: Trigger | null) {
    if (state.kind !== 'ready') return
    if (!source) previousButtonId.current = `${id}-create`
    setFeedback(null)
    setDraft({ source, revision: state.revision, index: source?.index ?? state.triggers.length,
      id: source?.id ?? `trigger-${crypto.getRandomValues(new Uint32Array(4)).join('-')}`,
      name: source?.name ?? '', enabled: source?.status === 'enabled', condition: source?.condition ?? { type: 'startup' },
      action: source?.action ?? emptyAction, dirty: false })
  }

  function leave(toList: boolean) {
    if (draft?.dirty && !window.confirm('放弃未保存的修改？')) return
    setFeedback(null)
    if (toList || !draft?.source) setSelection(null)
    setDraft(null)
  }

  function change(patch: Partial<Pick<Draft, 'name' | 'enabled' | 'condition' | 'action'>>) {
    setFeedback(null)
    setDraft(value => value && { ...value, ...patch, dirty: true })
  }

  function changeCondition(condition: TriggerCondition) {
    if (!draft) return
    const previous = draft.condition
    const clearMessage = condition.type === 'startup' && draft.action.type === 'send_message'
    const losesTime = previous.type !== condition.type && (previous.type === 'cron' ? previous.expression : previous.type === 'once' && previous.at)
    if ((losesTime || clearMessage) && !window.confirm(clearMessage
      ? '服务启动时只能调用 Bot。切换将清除当前时间和消息，确认继续？' : '切换触发条件将清除当前时间设置，确认继续？')) return
    change(clearMessage ? { condition, action: emptyAction } : { condition })
  }

  async function updateDocument(action: DocumentAction) {
    if (busy) return
    setBusy(action)
    setFeedback(null)
    try {
      let document: TriggerDocument
      if (typeof action === 'object') {
        const { index, definition, status } = action.toggle
        if (!definition || state.kind !== 'ready') return
        document = await saveTrigger({ revision: state.revision, index, definition: { ...definition, enabled: status !== 'enabled' } })
      } else if (action === 'save') {
        if (!draft) return
        let saved = draft.action
        if (saved.type === 'call_bot') {
          if (!saved.snapshot) return
          const snapshot = saved.snapshot
          if (snapshot.type === 'map' && snapshot.file_inputs.some(file => !file.path)) {
            saved = { ...saved, snapshot: { ...snapshot, file_inputs: snapshot.file_inputs.filter(file => file.path) } }
          }
        }
        document = await saveTrigger({ revision: draft.revision, index: draft.source?.index, definition: {
          id: draft.id, name: draft.name.trim() || undefined, enabled: draft.enabled, condition: draft.condition, action: saved,
        } })
        setSelection({ index: draft.index, id: draft.id })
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
      if (typeof action === 'string') setFeedback({ kind: 'success', text: SUCCESS[action] })
    } catch (error) {
      const text = error instanceof Error ? error.message : '未取得 Trigger 操作结果。'
      setFeedback({ kind: 'error', index: typeof action === 'object' ? action.toggle.index : undefined, text })
      if (action === 'save') {
        const advanced = form.current?.querySelector('details.trigger-disclosure')
        const code = error instanceof TriggerRejection ? error.code : ''
        const field = /^task-(model|thinking|skill|suite|harness)-/.exec(code)?.[1]
        if (advanced instanceof HTMLDetailsElement && (field || /manager|管理者|模型|model|thinking|思考|skill|suite|harness|宿主/i.test(code || text))) {
          advanced.open = true
          requestAnimationFrame(() => (advanced.querySelector<HTMLElement>(field ? `#trigger-${field}` : 'summary') ?? advanced.querySelector('summary'))?.focus())
        }
      }
    } finally { setBusy(null) }
  }

  const back = <NierButton className="trigger-back" variant="quiet" disabled={!!busy} onClick={() => leave(true)}>← 返回 Trigger 列表</NierButton>
  const notice = feedback && (feedback.index === undefined || feedback.index === selected?.index) &&
    (feedback.kind === 'error' ? <p className="dock-error" role="alert">{feedback.text}</p> : <p className="trigger-notice" data-success role="status">{feedback.text}</p>)
  const catalogError = metadata && metadata.errors.length > 0 && <div className="trigger-metadata-error" role="alert">
    <p>部分目标名称不可用。Trigger 配置仍可查看。</p>
    <ul>{metadata.errors.map((message, index) => <li key={index}>{message}</li>)}</ul>
  </div>

  if (draft) {
    const bot = draft.action.type === 'call_bot' ? draft.action : null
    const snapshot = bot?.snapshot
    const missing = snapshot && (!snapshot.dock_id || snapshot.type === 'map' && !snapshot.manager_task_id)
    return <div className="triggers nier-form">{back}
      <form className="nier-sheet trigger-detail" ref={form} aria-labelledby={`${id}-detail`} onSubmit={event => {
        event.preventDefault()
        if (missing) {
          const manager = form.current?.querySelector<HTMLDetailsElement>('.trigger-run-fields details.trigger-disclosure')
          if (manager) manager.open = true
          const controls = form.current?.querySelectorAll<HTMLSelectElement>('#trigger-dock, .trigger-run-fields details select')
          if (controls) Array.from(controls).find(control => !control.value)?.focus()
          setFeedback({ kind: 'error', text: manager ? '请选择管理者 Task 和管理者 Dock。' : '请选择 Dock。' })
          return
        }
        void updateDocument('save')
      }}>
        <div className="trigger-detail-heading">
          <h2 id={`${id}-detail`} tabIndex={-1} ref={heading}>{draft.source ? '编辑 Trigger' : '新增 Trigger'}</h2>
          {draft.dirty && <span className="trigger-draft-status">未保存</span>}
          <RuleId id={draft.id} showText />
        </div>
        <fieldset className="trigger-form-body" disabled={!!busy}>
          <div className="trigger-fields-row trigger-basic">
            <label className="trigger-editor-field">规则名称<input className="dock-form__input" value={draft.name} placeholder="留空时显示规则 ID"
              onChange={event => change({ name: event.target.value })} /></label>
            <label className="trigger-enabled"><input type="checkbox" checked={draft.enabled} onChange={event => change({ enabled: event.target.checked })} />启用规则</label>
          </div>
          <section className="trigger-section" aria-label="触发条件">
            <h3>触发条件</h3>
            <ConditionEditor value={draft.condition} onChange={changeCondition} />
          </section>
          {catalogError}
          <ActionEditor action={draft.action} metadata={metadata} startup={draft.condition.type === 'startup'} busy={!!busy} onChange={action => change({ action })} />
        </fieldset>
        <div className="trigger-actions trigger-save-actions">
          {notice}
          <p>保存后生效，不会立即执行动作。</p>
          <NierButton disabled={!!busy} onClick={() => leave(false)}>取消编辑</NierButton>
          <NierButton type="submit" variant="primary" disabled={!!busy || !!bot && (!snapshot || !metadata)}>
            {busy === 'save' ? '正在保存……' : '保存规则'}
          </NierButton>
        </div>
      </form>
    </div>
  }

  if (selected) {
    const enabled = selected.status === 'enabled'
    return <div className="triggers nier-form">{back}
      <section className="nier-sheet trigger-detail" aria-labelledby={`${id}-detail`}>
        <div className="trigger-detail-heading">
          <div className="trigger-identity">
            <h2 id={`${id}-detail`} tabIndex={-1} ref={heading}>{selected.title}</h2>
            {selected.id && <RuleId id={selected.id} showText={!!selected.name} />}
          </div>
          {!selected.invalid && <div className="trigger-toggle" data-enabled={enabled}>
            {enabled ? '已启用' : '已停用'}
            <button type="button" role="switch" className="trigger-switch" aria-label={enabled ? '停用规则' : '启用规则'} aria-checked={enabled}
              aria-busy={typeof busy === 'object' && !!busy} disabled={!!busy} onClick={() => void updateDocument({ toggle: selected })} />
          </div>}
          <div className="trigger-actions">
            {!selected.invalid && <NierButton variant="primary" disabled={!!busy} onClick={() => begin(selected)}>编辑规则</NierButton>}
            <NierButton variant="danger" disabled={!!busy} onClick={() => {
              const target = selected.name ? `${selected.name}（${selected.id ?? `配置项 ${selected.index + 1}`}）` : selected.title
              if (window.confirm(`确认删除规则 ${target}？此操作无法撤销。`)) void updateDocument('delete')
            }}>{busy === 'delete' ? '正在删除……' : '删除规则'}</NierButton>
          </div>
        </div>
        {notice}{catalogError}
        <TriggerDetails trigger={selected} metadata={metadata} />
      </section>
    </div>
  }

  return <div className="triggers nier-form">
    <header className="nier-toolbar trigger-toolbar">
      <div className="trigger-title">
        <h1><NierTitleText>Trigger</NierTitleText></h1>
        {state.kind === 'ready' && <span>{state.triggers.length}</span>}
      </div>
      <div className="nier-toolbar-actions">
        <NierButton variant="quiet" title="修改配置文件后，请重新加载规则。" disabled={!!busy} onClick={() => void updateDocument('reload')}>
          <svg aria-hidden="true" viewBox="0 0 24 24"><path d="M20 11a8 8 0 1 0-2 6M20 5v6h-6" /></svg>
          {busy === 'reload' ? '正在加载规则……' : '重新加载规则'}
        </NierButton>
        <NierButton id={`${id}-create`} variant="primary" disabled={state.kind !== 'ready' || !!busy} onClick={() => begin(null)}>
          <svg aria-hidden="true" viewBox="0 0 24 24"><path d="M5 12h14M12 5v14" /></svg>新增 Trigger
        </NierButton>
      </div>
    </header>
    {notice}
    {state.kind === 'loading' && <p className="trigger-notice" role="status">正在读取 Trigger 配置……</p>}
    {state.kind === 'error' && <p className="dock-error" role="alert">{state.message}</p>}
    {state.kind === 'ready' && (state.triggers.length === 0 ? <div className="nier-sheet nier-empty">
      <h2>没有配置 Trigger。</h2>
      <p>设置触发时间，自动调用 Bot 或向当前 chief 发送消息。</p>
    </div> : <TriggerCatalog id={id} triggers={state.triggers} busy={!!busy}
      toggling={busy && typeof busy === 'object' ? busy.toggle.index : undefined}
      error={feedback?.index !== undefined ? feedback : null}
      onOpen={trigger => {
        previousButtonId.current = `${id}-${trigger.index}`
        setFeedback(null)
        setSelection({ index: trigger.index, id: trigger.id })
      }}
      onToggle={toggle => void updateDocument({ toggle })} />)}
  </div>
}
