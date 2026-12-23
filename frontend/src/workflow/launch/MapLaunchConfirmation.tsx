import { Fragment, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { commitMapLaunch, isMapTextInputs, queryMapLaunch, type MapLaunchPreview, type MapLaunchResult } from '../../controllers/workflowController'
import type { LaunchField } from './LaunchParameters'
import './map-launch.css'

type State = { kind: 'review' | 'submitting' | 'querying' | 'uncertain' | 'rejected'; message: string | null }
type Preview = MapLaunchPreview & { fields: LaunchField[] }

type Props = {
  title: string
  active: boolean
  working: boolean
  preview: Preview | null
  onStarted: (result: MapLaunchResult) => void
  onClose: () => void
  onBack: () => void
  children?: ReactNode
}

// The approval message is the server's serialized plan, not a copy of the form.
// If its shape changes, show it verbatim rather than guessing at approval facts.
function readPlan({ message, fields }: Preview) {
  let plan
  try { plan = JSON.parse(message) } catch { return null }
  if (typeof plan?.manager !== 'string' || typeof plan.managerTaskId !== 'string' || typeof plan.dockId !== 'string' ||
      typeof plan.mapTitle !== 'string' || typeof plan.map !== 'string' || typeof plan.cwd !== 'string' ||
      typeof plan.businessInput !== 'string' || !isMapTextInputs(plan.parameters) || !Array.isArray(plan.materials)) return null
  const values = new Map(Object.entries<string>(plan.parameters))
  for (const file of plan.materials) {
    if (typeof file?.id !== 'string' || typeof file.path !== 'string' || values.has(file.id)) return null
    values.set(file.id, file.path)
  }
  const parameters = fields.map(({ id, fallback }) => {
    const value = values.get(id)
    values.delete(id)
    return { id, value: value ?? fallback, fromDefault: value === undefined && fallback !== undefined }
  })
  for (const [id, value] of values) parameters.push({ id, value, fromDefault: false })
  return { map: plan.map, title: plan.mapTitle, manager: plan.manager, task: plan.managerTaskId,
    dock: plan.dockId, cwd: plan.cwd, input: plan.businessInput, parameters }
}

function Summary({ preview }: { preview: Preview }) {
  const plan = useMemo(() => readPlan(preview), [preview])
  const raw = <pre tabIndex={0} aria-label="完整操作预览">{preview.message}</pre>
  if (!plan) return raw
  return <>
    <dl>
      <dt>Map</dt><dd>{plan.title} <small>{plan.map}</small></dd>
      <dt>管理者 Task</dt><dd>{plan.manager} <small>{plan.task}</small></dd>
      <dt>管理者 Dock</dt><dd>{plan.dock} <small>{plan.cwd}</small></dd>
    </dl>
    <dl>
      {plan.parameters.map(({ id, value, fromDefault }) => <Fragment key={id}>
        <dt>{id}</dt><dd>{value === undefined ? '未提供' : value === '' ? '空文本' : value}{fromDefault && <small>（Map 默认值）</small>}</dd>
      </Fragment>)}
      <dt>本次要求</dt><dd>{plan.input || '未填写'}</dd>
    </dl>
    <details><summary>查看原始配置</summary>{raw}</details>
  </>
}

export function MapLaunchConfirmation({ title, active, working, preview, children, onStarted, onClose, onBack }: Props) {
  const dialog = useRef<HTMLDialogElement>(null)
  const heading = useRef<HTMLHeadingElement>(null)
  const [state, setState] = useState<State>({ kind: 'review', message: null })
  const [open, setOpen] = useState(true)
  const [expiredAt, setExpiredAt] = useState<number>()
  const inFlight = useRef(false)
  const submitted = useRef(false)
  const busy = working || state.kind === 'submitting' || state.kind === 'querying'
  const deadline = preview?.expiresAt
  const expired = deadline !== undefined && (deadline <= Date.now() || deadline === expiredAt)

  useLayoutEffect(() => {
    if (!open || !active) return
    const element = dialog.current!
    element.showModal()
    return () => element.close()
  }, [active, open])
  useLayoutEffect(() => { if (active && open) heading.current?.focus() }, [active, open, preview])
  useEffect(() => {
    if (deadline === undefined || expired) return
    const timer = window.setTimeout(() => setExpiredAt(deadline), deadline - Date.now())
    return () => window.clearTimeout(timer)
  }, [deadline, expired])

  async function request(query: boolean) {
    if (!preview || inFlight.current || (!query && (submitted.current || Date.now() >= preview.expiresAt))) return
    inFlight.current = true
    if (!query) submitted.current = true
    setState({ kind: query ? 'querying' : 'submitting', message: null })
    try {
      const receipt = await (query ? queryMapLaunch(preview.previewId) : commitMapLaunch(preview.previewId))
      if (receipt.kind === 'accepted') onStarted(receipt.result)
      else setState({ kind: receipt.kind, message: receipt.message })
    } finally {
      inFlight.current = false
    }
  }

  function dismiss() {
    if (busy || inFlight.current) return
    if (state.kind === 'uncertain') setOpen(false)
    else onClose()
  }

  const query = <button type="button" disabled={busy} onClick={() => void request(true)}>核实启动结果</button>
  if (!open && preview) return <section aria-label="待核实的 Map 发起">
    <p role="alert">{state.message ?? '正在核实原发起结果…'} 发起身份：<code>{preview.previewId}</code></p>
    {query}<button type="button" disabled={busy} onClick={() => setOpen(true)}>查看发起预览</button>
  </section>

  return <dialog className="map-launch" ref={dialog} aria-label={`发起 Map · ${title}`} aria-busy={busy}
    onCancel={event => { event.preventDefault(); dismiss() }}>
    <header>
      <h2 ref={heading} tabIndex={-1}>{preview ? '确认发起' : '发起 Map'} · {title}</h2>
      <button type="button" className="launch-quiet" aria-label="关闭" disabled={busy} onClick={dismiss}>×</button>
    </header>
    {!preview ? children : <>
      <div className="launch-body launch-summary">
        <Summary preview={preview} />
        {expired && !submitted.current && <p role="status">发起预览已过期，请返回修改后重新预览。</p>}
        {busy && <p role="status">{state.kind === 'querying' ? '正在核实启动结果…' : '正在提交发起请求…'}</p>}
        {state.message && <p role="alert">{state.message}</p>}
      </div>
      <footer>
        {state.kind === 'uncertain' || state.kind === 'querying' ? query : <button type="button" className="launch-quiet" disabled={busy} onClick={() => {
          submitted.current = false
          setState({ kind: 'review', message: null })
          onBack()
        }}>返回修改</button>}
        <button type="button" className="launch-primary" disabled={busy || expired || submitted.current} onClick={() => void request(false)}>确认发起</button>
      </footer>
    </>}
  </dialog>
}
