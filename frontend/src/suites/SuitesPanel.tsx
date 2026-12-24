import { useEffect, useRef, useState, type FormEvent } from 'react'
import { NierButton } from '../app/NierButton'
import {
  checkSuite, harnessLabels, readSuite, suiteRequest, SuiteRequestError, type Suite, type SuiteList,
} from '../controllers/suiteController'
import { byHost, SuiteCapabilities, type Capability } from './SuiteCapabilities'
import { createEditor, editPackage, hasChanges, packageChanges, type Editor } from './suiteDraft'
import { SuiteGuide } from './SuiteDialog'
import { RepairFields, SuiteIdentity } from './SuiteFields'
import { SuiteNavigation } from './SuiteNavigation'
import { SuiteRemoval } from './SuiteRemoval'
import './suites.css'

type Feedback = { kind: 'error' | 'notice'; message: string } | { kind: 'check'; warnings: string[] }

function FeedbackMessage({ feedback }: { feedback: Feedback }) {
  if (feedback.kind === 'check') return <div className="suite-notice" role="status">
    {feedback.warnings.length ? <><strong>本次检查发现以下问题</strong><ul>{feedback.warnings.map((warning, index) => <li key={index}>{warning}</li>)}</ul></> : '本次检查未发现入口问题。'}
    <div>仅检查已保存的配置和声明的路径，不检查 skill 目录内容，不代表宿主已加载或依赖可用。</div>
  </div>
  return feedback.kind === 'error' ? <p className="suites-alert" role="alert">{feedback.message}</p> : <p className="suite-notice" role="status">{feedback.message}</p>
}

export function SuitesPanel({ active }: { active: boolean }) {
  const [data, setData] = useState<SuiteList | null>(null)
  const [selected, setSelected] = useState<Suite | null>(null)
  const [snapshot, setSnapshot] = useState<Editor | null>(null)
  const [draft, setDraft] = useState<Editor | null>(null)
  const [identity, setIdentity] = useState(false)
  const [expanded, setExpanded] = useState<Capability | null>(null)
  const [guide, setGuide] = useState(false)
  const [busy, setBusy] = useState(false)
  const [feedback, setFeedback] = useState<Feedback | null>(null)
  const wasActive = useRef(false)
  const panel = useRef<HTMLElement>(null)
  const detail = useRef<HTMLDivElement>(null)
  const origin = useRef({ label: '', scroll: 0 })
  const dirty = draft !== null && hasChanges(draft)
  const editor = draft ?? snapshot
  const workspace = !!(selected || draft)

  useEffect(() => {
    if (!dirty) return
    const leave = (event: BeforeUnloadEvent) => event.preventDefault()
    window.addEventListener('beforeunload', leave)
    return () => window.removeEventListener('beforeunload', leave)
  }, [dirty])

  async function run(action: () => Promise<void>) {
    setBusy(true)
    setFeedback(null)
    try { await action() }
    catch (error) {
      const message = error instanceof Error ? error.message : '无法连接 Suite 服务。'
      const conflict = error instanceof SuiteRequestError && error.code === 'suite-conflict'
      setFeedback({ kind: 'error', message: conflict ? `${message} 文件已被其他人修改。当前草稿已保留，请复制需要的内容后刷新页面。` : message })
    } finally { setBusy(false) }
  }

  function select(next: Suite | null, kind = expanded) {
    setSelected(next)
    setDraft(null)
    setIdentity(false)
    setFeedback(null)
    if (next !== selected) setSnapshot(null)
    setExpanded(next && kind && byHost[next.harness].includes(kind) ? kind : null)
  }

  useEffect(() => {
    const entering = active && !wasActive.current
    wasActive.current = active
    if (!entering || draft || busy) return
    void run(async () => {
      const result = await suiteRequest()
      setData(result)
      select(result.suites.find(item => item.id === selected?.id) ?? null)
    })
  }, [active])

  // The detail view and edits use the very same file versions, not a second read at edit time.
  useEffect(() => {
    if (!selected) return
    let current = true
    readSuite(selected.id).then(source => {
      if (!current) return
      const saved = editPackage(source, false)
      setSnapshot(saved)
      if (!saved.fields) setFeedback({ kind: 'error', message: 'suite.json 已损坏，请刷新页面后修复。' })
    }, error => {
      if (current) setFeedback({ kind: 'error', message: `无法读取 Suite：${error.message}` })
    })
    return () => { current = false }
  }, [selected])

  function canLeave() {
    return !busy && (!dirty || window.confirm('放弃未保存的 Suite 修改？'))
  }

  function showDetail() {
    if (!workspace) origin.current = { label: document.activeElement?.getAttribute('aria-label') ?? '', scroll: window.scrollY }
    requestAnimationFrame(() => {
      detail.current?.focus({ preventScroll: true })
      window.scrollTo(0, 0)
    })
  }

  function open(next: Suite, kind?: Capability) {
    if (!canLeave()) return
    showDetail()
    select(next, kind)
  }

  function create(host: Suite['harness']) {
    showDetail()
    setFeedback(null)
    setIdentity(true)
    setDraft(createEditor(host))
  }

  function repair(id: string) {
    void run(async () => {
      const source = await readSuite(id)
      showDetail()
      setDraft(editPackage(source, true))
    })
  }

  function returnToCatalog(deleted = false) {
    select(null)
    requestAnimationFrame(() => {
      const { label, scroll } = origin.current
      const target = deleted ? panel.current?.querySelector<HTMLButtonElement>('[aria-label="创建 Suite"]')
        : panel.current?.querySelector<HTMLButtonElement>(`button[aria-label="${CSS.escape(label)}"]`)
      const fallback = panel.current?.querySelector<HTMLInputElement>('input[type="search"]')
      ;(target ?? fallback)?.focus({ preventScroll: true })
      window.scrollTo(0, scroll)
    })
  }

  function cancel(backToList: boolean) {
    if (!canLeave()) return
    if (backToList || !selected) returnToCatalog()
    else {
      setDraft(null)
      setFeedback(null)
      requestAnimationFrame(() => detail.current?.focus())
    }
  }

  function save(event: FormEvent) {
    event.preventDefault()
    if (!draft || busy) return
    if (identity) {
      if (data?.suites.some(item => item.id === draft.id) || data?.errors.some(item => item.id === draft.id)) {
        setFeedback({ kind: 'error', message: 'Suite ID 已存在，请使用其他 ID。' })
        return
      }
      setFeedback(null)
      setIdentity(false)
      requestAnimationFrame(() => detail.current?.focus())
      return
    }
    void run(async () => {
      const changes = packageChanges(draft)
      if (!Object.keys(changes.files).length) {
        setFeedback({ kind: 'notice', message: '没有需要保存的修改。' })
        return
      }
      const result = draft.source ? await suiteRequest('PUT', changes.id, changes) : await suiteRequest('POST', undefined, changes)
      const saved = result.suites.find(suite => suite.id === changes.id)
      if (!saved) throw new Error(result.errors.find(error => error.id === changes.id)?.message ?? '未能确认 Suite 已保存，请刷新页面。')
      setData(result)
      select(saved)
      setFeedback({ kind: 'notice', message: 'Suite 已保存。' })
      requestAnimationFrame(() => detail.current?.focus())
    })
  }

  function removed(result: SuiteList) {
    setData(result)
    returnToCatalog(true)
    setFeedback({ kind: 'notice', message: 'Suite 已删除。' })
  }

  const feedbackNode = feedback && <FeedbackMessage feedback={feedback} />
  const fields = editor?.fields
  return <section className="workbench suites-panel" aria-label="Suite 管理" ref={panel}>
    {!data ? feedbackNode || <p role="status">正在读取 Suite…</p> : <>
      <SuiteNavigation data={data} notice={feedbackNode} current={selected?.id} workspace={workspace} busy={busy}
        onCreate={create} onSelect={open} onRepair={repair} onBack={() => cancel(true)} />
      {workspace && <div className="suite-workspace" tabIndex={-1} ref={detail}>
        {!editor || (!draft && !fields) ? feedbackNode || <p role="status">正在读取 Suite…</p> :
          <form aria-label={draft ? 'Suite 编辑' : 'Suite 概览'} onSubmit={save}>
            <fieldset disabled={busy}>
              <header className="suite-heading work-actions">
                <div className="suite-title">
                  {identity ? <h2>创建 Suite</h2> : !fields ? <h2>修复 {editor.id}</h2> : <>
                    <div>{draft ? <input aria-label="Suite 名称" className="suite-input" value={fields.name} required pattern=".*\S.*"
                      onChange={event => setDraft({ ...draft, fields: { ...fields, name: event.target.value } })} /> : <h2>{fields.name}</h2>}
                      <span>{harnessLabels[fields.harness]}</span>
                    </div>
                    <code>{editor.id}</code>
                  </>}
                </div>
                {selected && fields && <NierButton variant="quiet" aria-haspopup="dialog" onClick={() => setGuide(true)}>配置说明</NierButton>}
                {draft ? <>
                  {dirty && !identity && <span className="suite-dirty">未保存</span>}
                  <NierButton onClick={() => cancel(false)}>取消编辑</NierButton>
                  <NierButton variant="primary" type="submit" disabled={!identity && !dirty}>{identity ? '下一步' : '保存 Suite'}</NierButton>
                </> : <>
                  <SuiteRemoval id={editor.id} disabled={busy} onRemoved={removed} />
                  <NierButton onClick={() => void run(async () => {
                    const { warnings } = await checkSuite(editor.id)
                    setFeedback({ kind: 'check', warnings })
                  })}>检查配置</NierButton>
                  <NierButton variant="primary" onClick={() => { setFeedback(null); setDraft(editor) }}>编辑 Suite</NierButton>
                </>}
              </header>
              {feedbackNode}
              {!identity && fields?.harness === 'pi' && <label className="suite-mode">
                <svg aria-hidden="true" viewBox="0 0 24 24" width="22" height="22" fill="none" stroke="currentColor" strokeWidth="2" strokeLinejoin="round">
                  <path d="m7 6-5 6 5 6m10-12 5 6-5 6M14 3l-4 18" />
                </svg>
                <span>Codemode only</span>
                <input type="checkbox" role="switch"
                  checked={fields.codemode === 'only'} onChange={event => {
                    if (!draft) setFeedback(null)
                    setDraft({ ...editor, fields: { ...fields, codemode: event.target.checked ? 'only' : 'on' } })
                  }} />
              </label>}
              {identity ? <SuiteIdentity editor={editor} onChange={setDraft} /> : !fields ? <>
                <p className="suites-alert">{data.errors.find(error => error.id === editor.id)?.message}</p>
                <RepairFields editor={editor} onChange={setDraft} />
              </> : <SuiteCapabilities key={editor.id} editor={editor} onChange={setDraft} editing={!!draft}
                expanded={expanded} onExpand={setExpanded} />}
            </fieldset>
          </form>}
        {guide && selected && <SuiteGuide id={selected.id} onClose={() => setGuide(false)} />}
      </div>}
    </>}
  </section>
}
