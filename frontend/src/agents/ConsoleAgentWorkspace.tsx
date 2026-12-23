import { type ReactNode, useEffect, useLayoutEffect, useRef, useState } from 'react'
import Markdown from 'react-markdown'
import { NierButton } from '../app/NierButton'
import { useIsMobile } from '../app/viewport'
import './console-agent.css'
import { NativeMapApproval } from './NativeMapApproval'
import { isMapTextInputs, type MapTextInputs } from '../controllers/workflowController'
import { listMaps } from '../controllers/schedulerController'
import { OperationConfirmation } from './OperationConfirmation'
import { ConsoleRail, useConsoleRails } from './ConsoleRail'
import { directTasks, type FailureLocation, managerBranches, SessionTree } from './SessionTree'
import { MapDetails } from './MapDetails'
import { ScriptOutput, ScriptPreviews } from './ScriptOutput'
import { confirmConsoleOperation, type ConsoleConfirmation, fetchConsoleTranscript, focusConsoleConversation, observeConsoleAgents, operateConsoleAgent, sendConsoleInput, type ConsoleAgent, type ConsoleSnapshot, type ConsoleTranscript } from '../controllers/agentController'

type ToolSummary = NonNullable<ConsoleSnapshot['tools']>[number]
const markdownComponents = { h1: 'h3', h2: 'h3' } as const

function ToolDetail({ label, text, truncated }: { label: string; text: string; truncated?: boolean }) {
  return <section aria-label={label}>
    <h4>{label}{truncated && <small>（已截断）</small>}</h4>
    <pre>{text}</pre>
  </section>
}

function toolRow(tool: ToolSummary, historical: boolean) {
  const description = (tool.summary ?? tool.command ?? tool.path)?.replace(/[\r\n\u2028\u2029]+[ \t]*/g, ' ')
  const result = tool.status !== 'done' ? null
    : tool.isError === true ? '错误' : tool.isError === undefined ? '结果未确认' : null
  const hasDetails = tool.argumentsText !== undefined || tool.resultText !== undefined || tool.errorText !== undefined
    || tool.offset !== undefined || tool.limit !== undefined || tool.timeout !== undefined || tool.command !== undefined
  return <li className="console-tool" data-error={tool.isError === true} key={`tool:${tool.conversationId}:${tool.entryId}:${tool.callId}`}>
    <details>
      <summary>
        <span className="console-tool-name">{tool.name}</span>
        {description && description !== tool.name && <code>{description}</code>}
        <span className="console-tool-status">{historical ? '历史状态：' + tool.status : tool.status}</span>
        {result && <span className="console-tool-result">{result}</span>}
      </summary>
      {hasDetails && <div className="console-tool-detail" role="region" aria-label="工具详情" tabIndex={0}>
        {tool.argumentsText !== undefined ? <ToolDetail label="参数" text={tool.argumentsText} truncated={tool.argumentsTruncated} />
          : <>
            {tool.command !== undefined && <ToolDetail label="参数" text={tool.command} />}
            {tool.offset !== undefined && <small>offset={tool.offset}</small>}
            {tool.limit !== undefined && <small>limit={tool.limit}</small>}
            {tool.timeout !== undefined && <small>timeout={tool.timeout}s</small>}
          </>}
        {tool.resultText !== undefined && <ToolDetail label="结果" text={tool.resultText} truncated={tool.resultTruncated} />}
        {tool.errorText !== undefined && <ToolDetail label="错误详情" text={tool.errorText} truncated={tool.errorTruncated} />}
      </div>}
    </details>
    {tool.dispatchAttempt && <ScriptOutput known={tool.dispatchAttempt.script === true}
      attemptId={tool.dispatchAttempt.attemptId} />}
  </li>
}

export function ToolToggle({ visible, onChange }: { visible: boolean; onChange: (visible: boolean) => void }) {
  const label = visible ? '隐藏工具详情' : '显示工具详情'
  return <button type="button" className="console-tool-toggle" aria-label={label} aria-expanded={visible}
    title={label} onClick={() => onChange(!visible)}>
    <svg aria-hidden="true" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.7">
      <path strokeLinejoin="round" d="M21.5 6.5a6.5 6.5 0 0 1-8.3 8.2L6.5 21.4a2.8 2.8 0 0 1-4-4l6.8-6.7A6.5 6.5 0 0 1 17.5 2.5l-4.3 4.3 4 4z" />
    </svg>
  </button>
}

const twoDigits = (value: number) => String(value).padStart(2, '0')
function messageTime(timestamp: number, today: Date) {
  const date = new Date(timestamp)
  const year = date.getFullYear()
  const day = `${twoDigits(date.getMonth() + 1)}-${twoDigits(date.getDate())}`
  const time = `${twoDigits(date.getHours())}:${twoDigits(date.getMinutes())}`
  const prefix = year !== today.getFullYear() ? `${year}-${day} `
    : date.getMonth() !== today.getMonth() || date.getDate() !== today.getDate() ? day + ' ' : ''
  return <time dateTime={date.toISOString()} title={`${year}-${day} ${time}:${twoDigits(date.getSeconds())}`}>{prefix}{time}</time>
}

export function ConsoleTranscriptRows({ transcript, showTools, historical = false }: {
  transcript: ConsoleTranscript; showTools: boolean; historical?: boolean
}) {
  const rows = []
  const today = new Date()
  const { messages } = transcript
  const tools = showTools ? transcript.tools : undefined
  let toolIndex = 0
  let tool = tools?.[toolIndex]
  for (const message of messages) {
    while (tool && tool.entryId < message.entryId) {
      rows.push(toolRow(tool, historical))
      tool = tools?.[++toolIndex]
    }
    rows.push(<li key={message.entryId} className="console-message" data-role={message.role}
      aria-label={message.role === 'user' ? '用户' : '助手'}>
      {message.role === 'user' ? <p className="console-user-text">{message.text}</p>
        : <div className="console-markdown"><Markdown skipHtml components={markdownComponents}>{message.text}</Markdown></div>}
      {message.timestamp !== undefined && messageTime(message.timestamp, today)}
    </li>)
  }
  while (tool) {
    rows.push(toolRow(tool, historical))
    tool = tools?.[++toolIndex]
  }
  return rows
}

type TranscriptProps = {
  showTools: boolean
  mobile: boolean
  conversationId: number
  transcript?: ConsoleTranscript
  snapshot?: ConsoleSnapshot
  active: boolean
}

function TranscriptViewport(props: TranscriptProps) {
  const [positions] = useState(() => new Map<number, number>())
  return <ConversationReader key={props.conversationId} positions={positions} {...props} />
}

function ConversationReader({ conversationId, transcript, snapshot, active, mobile, positions, showTools }:
  TranscriptProps & { positions: Map<number, number> }) {
  const viewport = useRef<HTMLDivElement>(null)
  const content = useRef<HTMLOListElement>(null)
  const [readingEarlier, setReadingEarlier] = useState(() => positions.has(conversationId))
  const following = useRef(!readingEarlier)
  const restoring = useRef(readingEarlier)
  const scroller = useRef<HTMLElement | null>(null)
  function followLatest() {
    const element = scroller.current
    if (element) element.scrollTop = element.scrollHeight
  }
  useLayoutEffect(() => {
    if (!active) return
    // Mobile history grows the page. Only the selected reader owns its scroll position.
    const region = viewport.current!
    const element = mobile ? region.closest<HTMLElement>('.app-layout')! : region
    scroller.current = element
    restoring.current = positions.has(conversationId)
    function onScroll() {
      const atEnd = element.scrollHeight - element.scrollTop - element.clientHeight < 64
      if (restoring.current && atEnd) return
      restoring.current = false
      following.current = atEnd
      if (atEnd) positions.delete(conversationId)
      else positions.set(conversationId, element.scrollTop)
      setReadingEarlier(!atEnd)
    }
    function sync() {
      if (following.current) followLatest()
      else if (restoring.current) {
        // A live tail can precede the full history needed to reach this offset.
        const top = positions.get(conversationId)!
        if (element.scrollHeight - element.clientHeight >= top) {
          element.scrollTop = top
          restoring.current = false
        }
      }
    }
    sync()
    element.addEventListener('scroll', onScroll)
    const observer = new ResizeObserver(sync)
    observer.observe(element)
    observer.observe(mobile ? region.closest('.console-conversation')! : content.current!)
    return () => {
      element.removeEventListener('scroll', onScroll)
      observer.disconnect()
      scroller.current = null
    }
  }, [active, mobile, conversationId, positions])
  return <div className="console-timeline">
    <div className="console-transcript-scroll" ref={viewport} tabIndex={0} role="region" aria-label="对话阅读区">
      <ol className="console-transcript" role="list" aria-label="对话正文" ref={content}>
        {transcript && <ConsoleTranscriptRows transcript={transcript} showTools={showTools} />}
        {snapshot?.streamingText && <li className="console-message" data-role="assistant" aria-label="助手（生成中）">
          <div className="console-markdown"><Markdown skipHtml components={markdownComponents}>{snapshot.streamingText}</Markdown></div>
        </li>}
      </ol>
      {!transcript?.messages.length && !(showTools && transcript?.tools?.length) && !snapshot?.streamingText &&
        <p className="console-transcript-empty">{!transcript ? '正在读取对话正文…'
          : transcript.tools?.length ? '暂无对话消息。' : '还没有消息，从下方开始对话。'}</p>}
    </div>
    {readingEarlier && <div className="console-jump"><button type="button" onClick={() => {
      positions.delete(conversationId)
      restoring.current = false
      following.current = true; followLatest(); setReadingEarlier(false)
    }}>回到最新 ↓</button></div>}
  </div>
}

function mergeMessages(left: ConsoleTranscript['messages'], right: ConsoleTranscript['messages']) {
  const [base, extra] = left.length >= right.length ? [left, right] : [right, left]
  // Snapshots normally repeat a bounded tail. Search the shorter list and
  // avoid copying the transcript unless at least one entry is new to it.
  let missing: ConsoleTranscript['messages'] | undefined
  for (const message of extra) {
    let lo = 0
    let hi = base.length
    while (lo < hi) {
      const mid = Math.floor((lo + hi) / 2)
      if (base[mid].entryId < message.entryId) lo = mid + 1
      else hi = mid
    }
    if (base[lo]?.entryId !== message.entryId) (missing ??= []).push(message)
  }
  return missing ? base.concat(missing).sort((a, b) => a.entryId - b.entryId) : base
}

function mergeTranscript(older: ConsoleTranscript | undefined, newer: ConsoleTranscript): ConsoleTranscript {
  if (!older) return { messages: newer.messages, tools: newer.tools }
  const messages = mergeMessages(older.messages, newer.messages)
  if (!older.tools?.length) return { messages, tools: newer.tools }
  if (!newer.tools?.length) return { messages, tools: older.tools }
  const identity = (row: ToolSummary) => `${row.conversationId}:${row.entryId}:${row.callId}`
  const tools = new Map(older.tools.map(row => [identity(row), row]))
  for (const row of newer.tools) {
    const key = identity(row)
    // The SQLite read and the live snapshot travel independently. A stale
    // progress frame cannot undo a terminal result already observed.
    const previous = tools.get(key)
    if (previous?.status === 'done' && (row.status !== 'done' || (previous.isError !== undefined && row.isError === undefined))) continue
    tools.set(key, row)
  }
  return { messages, tools: [...tools.values()].sort((left, right) => left.entryId - right.entryId) }
}

type PendingInput = { requestId: string; text: string }
const pendingPrefix = (agent: Pick<ConsoleAgent, 'agentId' | 'runId'>) => `console:pending:${agent.agentId}:${agent.runId}:`
const pendingKey = (agent: Pick<ConsoleAgent, 'agentId' | 'runId'>, conversationId: number) => pendingPrefix(agent) + conversationId
const UNKNOWN_INPUT = '未确认输入是否提交；不自动重发。'

function storedInput(key: string): PendingInput | undefined {
  const value = JSON.parse(localStorage.getItem(key) ?? 'null')
  if (value && typeof value.requestId === 'string' && typeof value.text === 'string') return value
}

function forgetInput(key: string, requestId?: string) {
  try {
    if (!requestId || storedInput(key)?.requestId === requestId) localStorage.removeItem(key)
  } catch { /* The server's receipt remains authoritative. */ }
}

function forgetAgentInputs(agent: Pick<ConsoleAgent, 'agentId' | 'runId'>) {
  try {
    const prefix = pendingPrefix(agent)
    for (let index = localStorage.length - 1; index >= 0; index -= 1) {
      const key = localStorage.key(index)
      if (key?.startsWith(prefix)) localStorage.removeItem(key)
    }
  } catch { /* The server's receipt remains authoritative. */ }
}

type ComposerState = {
  draft: string
  pending?: PendingInput
  submitting: boolean
  accepted: boolean
  error: string | null
}

const emptyComposer = (): ComposerState => ({ draft: '', submitting: false, accepted: false, error: null })

function Composer({ agent, conversationId, unavailable, mobile, focusPending = false }: {
  mobile: boolean
  agent: ConsoleAgent; conversationId: number; unavailable: boolean; focusPending?: boolean
}) {
  const [states, setStates] = useState<Record<number, ComposerState>>({})
  const current = states[conversationId] ?? emptyComposer()
  const { pending, submitting, accepted, error } = current
  const disabled = submitting || unavailable || focusPending
  const inputId = 'console-input-' + agent.agentId + '-' + conversationId

  // A stored send belongs to the conversation that dispatched it, not to
  // whichever conversation is selected when the page reloads.
  useEffect(() => {
    let previous: PendingInput | undefined
    try { previous = storedInput(pendingKey(agent, conversationId)) } catch { previous = undefined }
    setStates(current => current[conversationId] ? current : {
      ...current, [conversationId]: { ...emptyComposer(), pending: previous },
    })
  }, [agent, conversationId])

  function update(id: number, change: (value: ComposerState) => ComposerState) {
    setStates(current => ({ ...current, [id]: change(current[id] ?? emptyComposer()) }))
  }

  async function submit(retry?: PendingInput) {
    const target = conversationId
    const key = pendingKey(agent, target)
    let input: PendingInput
    if (retry) input = retry
    else {
      try {
        const previous = storedInput(key)
        if (previous) {
          update(target, value => ({ ...value, pending: previous, error: null }))
          return
        }
        const requestId = Array.from(crypto.getRandomValues(new Uint8Array(16)), byte => byte.toString(16).padStart(2, '0')).join('')
        input = { requestId, text: current.draft }
        // Keep only dispatched text, and save it before the network request so
        // a reload or page close cannot turn a lost response into a new send.
        localStorage.setItem(key, JSON.stringify(input))
      } catch {
        update(target, value => ({ ...value, error: '无法保存本次请求标识；未发送消息。' }))
        return
      }
    }
    update(target, value => ({ ...value, submitting: true, accepted: false, error: null }))
    const result = await sendConsoleInput(agent, input.requestId, input.text, target)
    if (result.kind === 'ok') {
      forgetInput(key, input.requestId)
      update(target, value => ({ ...value, submitting: false, pending: undefined, accepted: true,
        ...(retry ? {} : { draft: '' }) }))
    } else if (!retry && result.kind === 'rejected') {
      forgetInput(key, input.requestId)
      update(target, value => ({ ...value, submitting: false, pending: undefined, error: result.message }))
    } else {
      update(target, value => ({ ...value, submitting: false, pending: input,
        ...(retry ? {} : { draft: '' }), error: result.kind === 'rejected' ? result.message : null }))
    }
  }

  const form = useRef<HTMLFormElement>(null)
  useLayoutEffect(() => {
    if (!mobile) return
    const composer = form.current!
    const panel = composer.closest<HTMLElement>('.console-conversation')!
    const alerts = panel.querySelector<HTMLElement>('.console-conversation-alerts')!
    // Keep the jump action above the growing input and any approval or error.
    const observer = new ResizeObserver(entries => {
      for (const entry of entries) {
        const property = entry.target === composer ? '--composer-height' : '--alerts-height'
        panel.style.setProperty(property, entry.borderBoxSize[0].blockSize + 'px')
      }
    })
    observer.observe(composer, { box: 'border-box' })
    observer.observe(alerts, { box: 'border-box' })
    return () => observer.disconnect()
  }, [mobile])

  return <form ref={form} className="console-composer" onSubmit={event => {
    event.preventDefault()
    if (!disabled && !pending && current.draft.trim() !== '') void submit()
  }}>
    <label htmlFor={inputId}>消息</label>
    <textarea className="dock-form__input" id={inputId} rows={mobile ? 1 : 2} value={pending?.text ?? current.draft}
      disabled={disabled || Boolean(pending)} aria-describedby={inputId + '-hint'} placeholder="输入消息…"
      onKeyDown={event => {
        if (event.key === 'Enter' && (event.ctrlKey || event.metaKey) && !event.nativeEvent.isComposing) {
          event.preventDefault()
          event.currentTarget.form?.requestSubmit()
        }
      }} onChange={event => {
        const draft = event.target.value
        update(conversationId, value => ({ ...value, draft, accepted: false }))
      }} />
    <div className="console-composer-footer">
      <span id={inputId + '-hint'}>{focusPending ? '正在切换 conversation；确认后才能输入。'
        : unavailable ? '当前运行不可输入；请查看会话状态。' : 'Enter 换行 · Ctrl / ⌘ + Enter 发送'}</span>
      <NierButton type="submit" variant="primary"
        disabled={disabled || Boolean(pending) || current.draft.trim() === ''}>
        {submitting ? '提交中…' : '发送'}
      </NierButton>
    </div>
    {accepted && <p className="console-input-receipt" role="status">输入已接纳，回复以对话正文为准。</p>}
    {pending && <NierButton disabled={disabled}
      onClick={() => void submit(pending)}>按同一请求重传</NierButton>}
    {(error || pending) && <p className="dock-feedback" role="alert">{pending && UNKNOWN_INPUT}{pending && error && ' '}{error}</p>}
  </form>
}

const UNKNOWN_CONFIRMATION = '未确认审核结果；不自动重发。'

type NativeConfirmation = Extract<ConsoleConfirmation, { replaySafe: true }>

type NativeApprovalIntent = Pick<NativeConfirmation, 'confirmationId' | 'title'> & {
  approved: boolean
  parameters?: MapTextInputs
  feedback?: string
}

function storedApprovalIntents(key: string): NativeApprovalIntent[] {
  const intents: unknown = JSON.parse(localStorage.getItem(key) ?? '[]')
  if (!Array.isArray(intents) || !intents.every(item => item && typeof item.confirmationId === 'string' &&
    typeof item.title === 'string' && typeof item.approved === 'boolean' &&
    (item.parameters === undefined || isMapTextInputs(item.parameters)) &&
    (item.feedback === undefined || typeof item.feedback === 'string'))) throw new Error('Invalid saved approval decisions')
  return intents
}

function NativeConfirmationQueue({ agent, confirmations, active }: {
  agent: ConsoleAgent; confirmations?: NativeConfirmation[]; active: boolean
}) {
  const key = `console:approval-intents:${agent.agentId}`
  const [intents, setIntents] = useState(() => {
    try { return storedApprovalIntents(key) } catch { return [] }
  })
  const [dismissed, setDismissed] = useState(() => new Set<string>())
  const [settled, setSettled] = useState(() => new Set<string>())
  const inFlight = useRef(false)
  const drafts = useRef(new Map<string, MapTextInputs>())
  const [sending, setSending] = useState<string>()
  const [feedback, setFeedback] = useState<{ id: string; message: string; error?: boolean }>()

  useEffect(() => {
    function refresh(event: StorageEvent) {
      if (event.key !== key) return
      try { setIntents(storedApprovalIntents(key)) } catch { /* Keep the last readable intents. */ }
    }
    window.addEventListener('storage', refresh)
    return () => window.removeEventListener('storage', refresh)
  }, [key])

  async function answer(intent: NativeApprovalIntent, retry: boolean) {
    const { confirmationId: id, approved, parameters, feedback: rejection } = intent
    if (!active || inFlight.current || settled.has(id)) return
    try {
      const stored = storedApprovalIntents(key)
      const previous = stored.find(item => item.confirmationId === id)
      if (previous && (!retry || previous.approved !== approved)) {
        setIntents(stored)
        return
      }
      if (!previous) stored.push(intent)
      localStorage.setItem(key, JSON.stringify(stored))
      setIntents(stored)
    } catch {
      setFeedback({ id, error: true, message: '无法保存本次审核决定；未提交审核。' })
      return
    }
    inFlight.current = true
    setSending(id)
    setFeedback(undefined)
    const receipt = await confirmConsoleOperation(agent, id, approved, parameters)
    inFlight.current = false
    setSending(undefined)
    if (receipt.kind === 'rejected') {
      setFeedback({ id, message: receipt.message, error: true })
      if (receipt.code === 'console-parameter-invalid') {
        try {
          const remaining = storedApprovalIntents(key).filter(item => item.confirmationId !== id || item.approved !== approved)
          if (remaining.length) localStorage.setItem(key, JSON.stringify(remaining))
          else localStorage.removeItem(key)
          setIntents(remaining)
        } catch { /* The form remains available for a new attempt. */ }
      }
    }
    if (receipt.kind !== 'ok' && !(receipt.kind === 'rejected' && receipt.code === 'console-approval-unavailable')) return

    setSettled(current => new Set(current).add(id))
    drafts.current.delete(id)
    try {
      const remaining = storedApprovalIntents(key).filter(item => item.confirmationId !== id || item.approved !== approved)
      if (remaining.length) localStorage.setItem(key, JSON.stringify(remaining))
      else localStorage.removeItem(key)
      setIntents(remaining)
    } catch { /* A failed cleanup leaves only the same decision available after reload. */ }
    if (receipt.kind === 'ok' && approved) { setFeedback({ id, message: '批准已提交，不代表业务已完成。' }); return }
    if (receipt.kind !== 'ok') return
    if (rejection?.trim()) {
      const sent = await sendConsoleInput(agent, `approval-feedback:${id}`, rejection)
      if (sent.kind !== 'ok') { setFeedback({ id, error: true, message: sent.kind === 'rejected' ? sent.message : '拒绝已提交；反馈未确认。' }); return }
    }
    setFeedback({ id, message: '已拒绝本次操作。' })
  }

  if (!active) return null
  const pending = confirmations?.filter(item => !settled.has(item.confirmationId) &&
    !intents.some(intent => intent.confirmationId === item.confirmationId))
  const review = sending === undefined ? pending?.find(item => !dismissed.has(item.confirmationId)) : undefined
  return <>
    {review && (review.form === undefined
      ? <OperationConfirmation key={review.confirmationId}
        delegation={review.delegation} title={review.title} message={review.message} expiresAt={review.expiresAt}
        busy={false} error={feedback?.id === review.confirmationId ? feedback.message : null}
        onApprove={() => void answer({ confirmationId: review.confirmationId, title: review.title, approved: true }, false)}
        onReject={() => void answer({ confirmationId: review.confirmationId, title: review.title, approved: false }, false)}
        onDismiss={() => setDismissed(current => new Set(current).add(review.confirmationId))} />
      : <NativeMapApproval key={review.confirmationId}
        delegation={review.delegation} title={review.title} message={review.message} form={review.form}
        initial={drafts.current.get(review.confirmationId)}
        busy={false} error={feedback?.id === review.confirmationId ? feedback.message : null}
        onDraft={values => drafts.current.set(review.confirmationId, values)}
        onApprove={parameters => void answer({ confirmationId: review.confirmationId, title: review.title, approved: true, parameters }, false)}
        onReject={text => void answer({ confirmationId: review.confirmationId, title: review.title, approved: false, feedback: text }, false)}
        onDismiss={() => setDismissed(current => new Set(current).add(review.confirmationId))} />)}
    {pending?.map(item => dismissed.has(item.confirmationId) && <button key={item.confirmationId}
      type="button" className="dock-dialog__cancel" disabled={sending !== undefined} onClick={() => setDismissed(current => {
        const next = new Set(current)
        next.delete(item.confirmationId)
        return next
      })}>查看待审核操作：{item.title}</button>)}
    {intents.map(intent => !settled.has(intent.confirmationId) && <section key={intent.confirmationId} aria-label={intent.title}>
      <p>{intent.title} · {intent.approved ? '批准' : '拒绝'}</p>
      {sending === intent.confirmationId ? <p role="status">正在提交审核…</p> : <p role="alert">{UNKNOWN_CONFIRMATION}</p>}
      <button type="button" className="dock-dialog__cancel" disabled={sending !== undefined}
        onClick={() => void answer(intent, true)}>按原决定重试{intent.approved ? '批准' : '拒绝'}</button>
    </section>)}
    {feedback && feedback.id !== review?.confirmationId && <p role={feedback.error ? 'alert' : 'status'}>{feedback.message}</p>}
  </>
}

type Operation = { pending?: boolean; error?: string }
type Operations = Partial<Record<'abort' | 'release', Operation>>

const icons = {
  agents: 'M3 4h18v16H3z M9 4v16',
  details: 'M3 4h18v16H3z M15 4v16',
  abort: 'M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0 M9 9h6v6H9z',
  release: 'M10 4H4v16h6 M9 12h12 M16 7l5 5-5 5',
}

function ConsoleIcon({ name }: { name: keyof typeof icons }) {
  return <svg aria-hidden="true" width="19" height="19" viewBox="0 0 24 24" fill="none" stroke="currentColor"
    strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round"><path d={icons[name]} /></svg>
}
type DrawerPage = 'tree' | 'details'
const drawerHeightKey = 'console.drawer-height'

function MobileDrawer({ id, page, tree, showTree, details, error, onPage, tall, resize }: {
  id: string; page?: DrawerPage; tree: ReactNode; showTree: boolean; details: ReactNode; error?: string
  onPage: (page?: DrawerPage) => void; tall: boolean; resize: (tall: boolean) => void
}) {
  const dialog = useRef<HTMLDialogElement>(null)
  const swipe = useRef<{ y: number; height: number } | null>(null)
  function cancelSwipe() {
    swipe.current = null
    dialog.current?.style.removeProperty('--drag-height')
  }
  const open = page !== undefined
  useLayoutEffect(() => {
    if (!open) return
    const element = dialog.current!
    element.showModal()
    return () => {
      cancelSwipe()
      element.close()
    }
  }, [open])
  useLayoutEffect(() => {
    if (page === 'tree') {
      const selected = dialog.current?.querySelector<HTMLButtonElement>('.console-tree-edge[aria-current="true"]')
      selected?.focus({ preventScroll: true })
      selected?.scrollIntoView?.({ block: 'nearest' })
    } else if (page) dialog.current?.focus({ preventScroll: true })
  }, [page])

  return <dialog id={id} ref={dialog} className="console-drawer" aria-label={showTree || page === 'details' ? '编排详情' : '切换会话'} data-tall={tall}
    onCancel={event => { event.preventDefault(); onPage() }}>
    <div className="console-drawer-actions">
      {page === 'details' && showTree && <button type="button" onClick={() => onPage('tree')}>
        <span aria-hidden="true">‹ </span>返回会话树
      </button>}
      <button type="button" className="console-drawer-grip" aria-label={tall ? '切换至半屏' : '展开至全屏'}
        onPointerDown={event => {
          if (!event.isPrimary || event.button !== 0) return
          event.currentTarget.setPointerCapture(event.pointerId)
          swipe.current = { y: event.clientY, height: dialog.current!.clientHeight }
        }}
        onPointerMove={event => {
          const start = swipe.current
          if (event.isPrimary && start) dialog.current!.style.setProperty('--drag-height', (start.height + start.y - event.clientY) + 'px')
        }}
        onPointerCancel={cancelSwipe}
        onPointerUp={event => {
          if (!event.isPrimary || swipe.current === null) return
          const distance = event.clientY - swipe.current.y
          dialog.current!.style.removeProperty('--drag-height')
          if (Math.abs(distance) < 40) return
          swipe.current = null
          if (distance > 0) onPage()
          else resize(true)
        }}
        onClick={event => {
          if (!event.detail || swipe.current !== null) resize(!tall)
          swipe.current = null
        }}><span aria-hidden="true">{tall ? '半屏' : '全屏'}</span></button>
      <button type="button" className="console-drawer-close" onClick={() => onPage()}>关闭</button>
    </div>
    {error && <p role="alert">{error}</p>}
    <div hidden={page !== 'tree'}>{tree}</div>
    <div hidden={page !== 'details'}>{details}</div>
  </dialog>
}

type ViewState = {
  inspectedCallId?: string
  location?: FailureLocation
  tasks?: Map<string, string>
  snapshot?: ConsoleSnapshot
  transcript?: ConsoleTranscript
  transcriptConversationId?: number
  focusedConversationId?: number
  focusConfirmed?: symbol
  focusPending?: boolean
  focusError?: string
  historyError?: string
}

function tabFeedback(snapshot: ConsoleSnapshot | undefined, launch: ConsoleAgent, operations?: Operations):
  { kind: 'working' | 'failure' | 'completed'; text: string } | null {
  if (snapshot?.confirmations?.length && snapshot.status === 'ready') return { kind: 'working', text: '等待审核' }
  if (operations?.release?.error || snapshot?.releaseFailure) return { kind: 'failure', text: '释放未确认' }
  if (operations?.release?.pending || snapshot?.status === 'releasing') return { kind: 'working', text: '释放中' }
  if (snapshot?.abortCompleted) return { kind: 'completed', text: '已中止' }
  if (operations?.abort?.error || snapshot?.abortFailure) return { kind: 'failure', text: '中止未确认' }
  if (operations?.abort?.pending || (snapshot?.status ?? launch.status) === 'aborting') return { kind: 'working', text: '中止中' }
  if ((snapshot?.status ?? launch.status) === 'failed') return { kind: 'failure', text: '失败' }
  if (snapshot?.working) return { kind: 'working', text: '处理中' }
  if (snapshot?.inputFailure) return { kind: 'failure', text: '失败' }
  if (snapshot?.workflow?.calls.some(call => call.status === 'active')) return { kind: 'working', text: '流程未结束' }
  if (snapshot?.inputCompleted) return { kind: 'completed', text: snapshot.workflow ? '本轮已回复' : '已完成' }
  if (launch.initialInputFailure) return { kind: 'failure', text: '失败' }
  return null
}

export function ConsoleAgentWorkspace({ agents, selectedId, active = true, onSelect, onReleased }: {
  agents: ConsoleAgent[]
  selectedId: string | null
  active?: boolean
  onSelect: (id: string) => void
  onReleased: (agentId: string, runId: string) => void
}) {
  const [views, setViews] = useState<Record<string, ViewState>>({})
  const [operations, setOperations] = useState<Record<string, Operations>>({})
  const { preferences, save } = useConsoleRails()
  const [showTools, setShowTools] = useState(false)
  const selected = agents.find(agent => agent.agentId === selectedId)
  const selectedConversation = selected && (views[selected.runId]?.focusedConversationId ?? selected.conversationId)
  const [mapTitles, setMapTitles] = useState<Record<string, string>>({})
  // Scheduler, nested Maps and older snapshots can carry only the file ID.
  const missingTitle = active && selected && views[selected.runId]?.snapshot?.workflow?.calls.find(call =>
    !call.mapName && /\.json$/i.test(call.mapTitle) && !Object.hasOwn(mapTitles, call.mapTitle))?.mapTitle
  useEffect(() => {
    if (!missingTitle) return
    const controller = new AbortController()
    void listMaps(controller.signal).then(({ titles }) => {
      if (!controller.signal.aborted) setMapTitles(previous => ({ ...previous, [missingTitle]: '', ...titles }))
    }, () => { /* The executed Map remains readable when its catalog is unavailable. */ })
    return () => controller.abort()
  }, [missingTitle])
  useLayoutEffect(() => setShowTools(false), [active, selected?.runId, selectedConversation])
  const mobile = useIsMobile()

  const [drawer, setDrawer] = useState<{ runId: string; page: DrawerPage }>()
  const [tall, setTall] = useState(() => {
    try { return localStorage.getItem(drawerHeightKey) !== 'half' } catch { return true }
  })
  function resizeDrawer(next: boolean) {
    setTall(next)
    try { localStorage.setItem(drawerHeightKey, next ? 'tall' : 'half') } catch { /* Keep the in-page preference. */ }
  }
  useLayoutEffect(() => { setDrawer(undefined) }, [mobile, selectedId, active])


  const viewsRef = useRef(views)
  viewsRef.current = views

  function forget(agent: ConsoleAgent) {
    const { agentId, runId } = agent
    forgetAgentInputs(agent)
    setViews(({ [runId]: _, ...current }) => current)
    setOperations(({ [runId]: _, ...current }) => current)
    onReleased(agentId, runId)
  }

  async function focusConversation(agent: ConsoleAgent, conversationId: number, showDetails = false) {
    const view = viewsRef.current[agent.runId]
    if (view?.focusPending || (view?.focusedConversationId ?? agent.conversationId) === conversationId) return
    setViews(current => ({ ...current, [agent.runId]: {
      ...current[agent.runId], focusPending: true, focusError: undefined,
    } }))
    const result = await focusConsoleConversation(agent, conversationId)
    if (result.kind !== 'ok') {
      setViews(current => {
        const currentView = current[agent.runId]
        if (!currentView) return current
        return { ...current, [agent.runId]: { ...currentView, focusPending: false,
          focusError: result.kind === 'rejected' ? result.message : '未确认切换 conversation；仍保留原正文。' } }
      })
      return
    }
    const selection = Symbol()
    const manager = showDetails && view?.snapshot?.workflow?.calls.some(call => call.conversationId === conversationId)
    setDrawer(current => current?.runId === agent.runId ? (manager ? { runId: agent.runId, page: 'details' } : undefined) : current)
    setViews(current => {
      const currentView = current[agent.runId]
      if (!currentView) return current
      const sameConversation = currentView.transcriptConversationId === conversationId
      return { ...current, [agent.runId]: {
        ...currentView, focusPending: false, focusError: undefined, focusConfirmed: selection,
        inspectedCallId: undefined, location: undefined,
        tasks: (currentView.focusedConversationId ?? agent.conversationId) === agent.conversationId
          ? directTasks(currentView.transcript?.tools, agent.conversationId) : currentView.tasks,
        focusedConversationId: conversationId, transcriptConversationId: conversationId,
        transcript: sameConversation ? currentView.transcript : undefined, historyError: undefined,
      } }
    })
    const history = await fetchConsoleTranscript(agent.agentId, conversationId === agent.conversationId ? undefined : conversationId)
    const wrongConversation = history.kind === 'ok' &&
      (history.value.transcriptConversationId ?? agent.conversationId) !== conversationId
    if (history.kind !== 'ok' || wrongConversation) {
      setViews(current => {
        const currentView = current[agent.runId]
        if (currentView?.focusConfirmed !== selection) return current
        const historyError = history.kind === 'rejected' ? history.message : '无法补齐此 conversation 的正文。'
        return { ...current, [agent.runId]: { ...currentView, historyError } }
      })
      return
    }
    setViews(current => {
      const currentView = current[agent.runId]
      if (currentView?.focusConfirmed !== selection) return current
      const transcript = currentView.transcript ? mergeTranscript(currentView.transcript, history.value) : history.value
      return { ...current, [agent.runId]: { ...currentView, transcript, historyError: undefined } }
    })
  }

  async function operate(agent: ConsoleAgent, kind: 'abort' | 'release') {
    setOperations(current => ({ ...current, [agent.runId]: { ...current[agent.runId], [kind]: { pending: true } } }))
    const result = await operateConsoleAgent(agent, kind)
    if (result.kind === 'ok' && kind === 'release') {
      forget(agent)
      return
    }
    const error = result.kind === 'rejected' ? result.message : result.kind === 'unreachable'
      ? (kind === 'abort' ? '尚未确认中止；仍可释放会话。' : '未确认进程树退出；已保留此 Agent。') : undefined
    setOperations(current => current[agent.runId]
      ? { ...current, [agent.runId]: { ...current[agent.runId], [kind]: { error } } } : current)
  }
  // The feed observes every open run and is independent of selection.
  useEffect(() => {
    if (agents.length === 0) return
    let connection = 0
    let observing = true
    const retired = new Set<string>()
    const stop = observeConsoleAgents(agents, (runId, snapshot) => {
      if (!observing || retired.has(runId)) return
      if (snapshot.status === 'released') {
        const agent = agents.find(item => item.runId === runId)
        if (agent) {
          retired.add(runId)
          forget(agent)
        }
        return
      }
      const agent = agents.find(item => item.runId === runId)
      if (!agent) return
      setViews(current => {
        const view = current[runId]
        const snapshotFocus = snapshot.focusedConversationId
        // A page that already confirmed a switch must not follow a delayed
        // snapshot of the conversation it switched away from.
        if ((view?.focusPending || view?.focusConfirmed) && snapshotFocus !== undefined &&
            snapshotFocus !== (view.focusedConversationId ?? agent.conversationId)) {
          return { ...current, [runId]: { ...view, snapshot } }
        }
        const conversationId = snapshotFocus ?? view?.focusedConversationId ?? agent.conversationId
        const owner = view?.transcriptConversationId ?? view?.focusedConversationId ?? agent.conversationId
        const sameConversation = owner === conversationId
        return { ...current, [runId]: {
          ...view, snapshot, focusedConversationId: conversationId,
          transcript: sameConversation && view?.transcript
            ? mergeTranscript(view.transcript, snapshot)
            : { messages: snapshot.messages, tools: snapshot.tools },
          transcriptConversationId: conversationId,
          ...(sameConversation ? {} : { historyError: undefined }),
        } }
      })
    }, () => {
      const started = ++connection
      for (const agent of agents) {
        const previous = viewsRef.current[agent.runId]
        const conversationId = previous?.focusedConversationId ?? agent.conversationId
        void fetchConsoleTranscript(agent.agentId, conversationId === agent.conversationId ? undefined : conversationId).then(result => {
          if (!observing || started !== connection || retired.has(agent.runId)) return
          setViews(current => {
            const view = current[agent.runId]
            if (view?.focusConfirmed !== previous?.focusConfirmed ||
                (view?.focusedConversationId ?? agent.conversationId) !== conversationId) return current
            if (result.kind !== 'ok' || (result.value.transcriptConversationId ?? agent.conversationId) !== conversationId) {
              const historyError = result.kind === 'rejected' ? result.message : '无法补齐此 Agent 的持久正文。'
              return { ...current, [agent.runId]: { ...view, historyError } }
            }
            const transcript = view?.transcript ? mergeTranscript(result.value, view.transcript) : result.value
            return { ...current, [agent.runId]: {
              ...view, transcript, transcriptConversationId: conversationId, historyError: undefined,
            } }
          })
        })
      }
    })
    return () => { observing = false; stop() }
  }, [agents, onReleased])
  if (agents.length === 0) return <div className="nier-sheet nier-empty console-workspace-empty">
    <h2>从一条消息开始</h2>
    <p>尚无打开的 Console Agent。</p>
    <p>发起 Agent 开始对话，或从历史中恢复已有对话。</p>
  </div>
  const listClosed = preferences.listClosed === true
  function agentList(tree?: ReactNode) {
    return <aside className="console-agent-list" aria-label="打开的会话">
      <h2>会话 <span>{agents.length}</span></h2>
      <div className="console-agent-tabs" role="tablist" aria-label="Console Agents" aria-orientation="vertical"
        onKeyDown={event => {
          if (!(event.target instanceof Element && event.target.matches('[role="tab"]'))) return
          if (!['ArrowUp', 'ArrowDown', 'Home', 'End'].includes(event.key)) return
          event.preventDefault()
          const index = agents.findIndex(agent => agent.agentId === selectedId)
          const next = event.key === 'Home' ? 0 : event.key === 'End' ? agents.length - 1
            : (index + (event.key === 'ArrowDown' ? 1 : -1) + agents.length) % agents.length
          onSelect(agents[next].agentId)
          if (!mobile) document.getElementById('console-tab-' + agents[next].agentId)?.focus()
        }}>
        {agents.map(agent => {
          const feedback = tabFeedback(views[agent.runId]?.snapshot, agent, operations[agent.runId])
          const statusId = 'console-status-' + agent.agentId
          const selected = agent.agentId === selectedId
          return <div key={agent.agentId}>
            <button type="button" role="tab" id={'console-tab-' + agent.agentId}
              aria-label={agent.name} aria-describedby={feedback ? statusId : undefined}
              aria-selected={selected} aria-controls={'console-agent-' + agent.agentId}
              tabIndex={selected ? 0 : -1}
              onClick={() => { setDrawer(undefined); onSelect(agent.agentId) }}>
              <span className="console-agent-name" title={agent.name}>{agent.name}</span>
              {feedback && <span id={statusId} className="console-tab-status" data-kind={feedback.kind}>{feedback.text}</span>}
            </button>
            {selected && tree}
          </div>
        })}
      </div>
    </aside>
  }
  const panels = agents.map(agent => {
      const view = views[agent.runId] ?? {}
      const { snapshot, transcript, historyError, focusError, focusPending } = view
      const focusedConversationId = view.focusedConversationId ?? agent.conversationId
      const transcriptSnapshot = snapshot &&
        (snapshot.focusedConversationId ?? focusedConversationId) === focusedConversationId ? snapshot : undefined
      const calls = snapshot?.workflow?.calls ?? []
      const root = calls.find(call => call.conversationId === agent.conversationId)
      const atRoot = focusedConversationId === agent.conversationId
      const selectedCall = atRoot ? root : calls.find(call => call.conversationId === focusedConversationId)
      const tasks = atRoot ? directTasks(transcript?.tools, agent.conversationId) : view.tasks
      const showTree = calls.length > (root ? 1 : 0) || Boolean(tasks?.size)
      const navigation = calls.length || showTree ? managerBranches(calls, root, mapTitles) : undefined
      const conversationTitle = selectedCall ? navigation!.branches.get(selectedCall.callId)!.mapName : agent.name
      const inspected = view.inspectedCallId ? navigation?.branches.get(view.inspectedCallId)?.call : undefined
      const detailCall = inspected ?? selectedCall
      const panelId = 'console-details-' + agent.agentId
      const page = drawer?.runId === agent.runId ? drawer.page : undefined
      const detailsOpen = Boolean(detailCall) && (mobile ? page === 'details' : !preferences.detailsClosed)
      function showPage(next?: DrawerPage) {
        setDrawer(next ? { runId: agent.runId, page: next } : undefined)
      }
      function inspect(callId: string, location?: FailureLocation) {
        setViews(current => ({ ...current, [agent.runId]: { ...current[agent.runId], inspectedCallId: callId, location } }))
        if (mobile) showPage('details')
        else if (preferences.detailsClosed || (location && listClosed)) {
          save({ detailsClosed: false, listClosed: location ? false : listClosed })
        }
      }
      const firstFailure = navigation?.firstFailure
      const location = view.location
      const locatedNode = location && navigation?.branches.get(location.callId)?.call.nodes.find(node =>
        node.nodeId === location.nodeId && node.attemptId === location.attemptId && node.status === 'failed')
      const operation = operations[agent.runId]
      const aborting = operation?.abort?.pending || snapshot?.status === 'aborting'
      const releasing = operation?.release?.pending || snapshot?.status === 'releasing'
      const releaseError = operation?.release?.error ?? snapshot?.releaseFailure?.message
      const abortError = snapshot?.abortCompleted ? undefined : operation?.abort?.error ?? snapshot?.abortFailure?.message
      const unavailable = Boolean(aborting || releasing || releaseError || (snapshot?.status ?? agent.status) !== 'ready')
      const failure = snapshot?.failure ?? agent.failure
      const feedback = tabFeedback(snapshot, agent, operation)
      const isSelected = active && selectedId === agent.agentId
      const toolsVisible = isSelected && showTools
      const canConfirm = isSelected && !unavailable
      const focus = {
        disabled: unavailable || !!focusPending,
        location: locatedNode ? location : undefined,
        onFocus: (conversationId: number) => {
          if (conversationId !== focusedConversationId) void focusConversation(agent, conversationId, page === 'details')
          else {
            if (mobile) showPage()
            if (location || inspected) setViews(current => ({ ...current, [agent.runId]: {
              ...current[agent.runId], location: undefined, inspectedCallId: undefined,
            } }))
          }
        },
      }
      function locateFailure() {
        if (!firstFailure || !navigation) return
        const { call, node } = firstFailure
        const ancestors = new Set<string>()
        let parent = navigation.branches.get(call.callId)?.parent
        while (parent) {
          ancestors.add(parent.callId)
          parent = navigation.branches.get(parent.callId)?.parent
        }
        inspect(call.callId, { callId: call.callId, nodeId: node.nodeId, attemptId: node.attemptId, ancestors })
      }
      const tree = navigation && showTree && <SessionTree agent={agent} failures={navigation.failures} branches={navigation.top}
        root={root} tasks={tasks} phases={snapshot?.phases} focusedConversationId={focusedConversationId}
        inspectedCallId={detailCall?.callId} onInspect={inspect} {...focus} />
      const details = navigation && <MapDetails call={detailCall} branches={navigation.branches} {...focus}
        detached={detailCall !== selectedCall} onInspect={inspect} />
      const listLabel = showTree ? '会话树' : '切换会话'
      const conversation = <section key={agent.runId} className="console-conversation" role="tabpanel" id={'console-agent-' + agent.agentId}
        aria-label={agent.name} hidden={selectedId !== agent.agentId}>
        <ScriptPreviews agentId={agent.agentId} tools={toolsVisible ? transcript?.tools : undefined} active={isSelected} nodesVisible={detailsOpen}>
        <div className="console-reader">
        <header className="console-conversation-header">
          <div className="console-conversation-heading">
            <h2 title={conversationTitle}>{conversationTitle}</h2>
            <p data-kind={feedback?.kind}>{feedback?.text ?? (snapshot ? '等待输入' : '正在连接…')}</p>
            <p className="console-model-settings"><span>{!mobile && '模型：'}{agent.model}</span><span>{mobile ? '思考 ' : '思考强度：'}{agent.thinking}</span></p>
          </div>
          <div className="console-agent-actions">
            <button type="button" aria-label={listLabel} title={listLabel} aria-controls={mobile ? panelId : 'console-agent-list'}
              aria-expanded={mobile ? page === 'tree' : !listClosed} aria-haspopup={mobile ? 'dialog' : undefined}
              onClick={() => mobile ? showPage('tree') : save({ listClosed: !listClosed })}>
              <ConsoleIcon name="agents" />
            </button>
            {!!transcript?.tools?.length && <ToolToggle visible={toolsVisible} onChange={setShowTools} />}
            {detailCall && <button type="button" aria-label="执行详情" title="执行详情" aria-expanded={detailsOpen}
              aria-controls={panelId} aria-haspopup={mobile ? 'dialog' : undefined}
              onClick={() => mobile ? showPage('details') : save({ detailsClosed: detailsOpen })}>
              <ConsoleIcon name="details" />
            </button>}
            {firstFailure && <button type="button" className="console-failure-count" disabled={focusPending}
              title="定位首个失败节点" onClick={locateFailure}>{navigation.failures} 失败</button>}
            <button type="button" className="console-abort" disabled={unavailable} aria-label="中止" title="中止"
              onClick={() => void operate(agent, 'abort')}><ConsoleIcon name="abort" /></button>
            <button type="button" className="console-release" disabled={releasing} aria-label="释放会话" title="释放会话"
              onClick={() => void operate(agent, 'release')}><ConsoleIcon name="release" /></button>
          </div>
        </header>
        <div className="console-conversation-alerts">
        {releaseError && <p role="alert">{releaseError}</p>}
        {abortError && <p role="alert">{abortError}</p>}
        {agent.initialInputFailure && <p role="alert">{agent.initialInputFailure.message}</p>}
        {failure && <p role="alert">{failure.message}{failure.exitUnconfirmed && ' 尚未确认进程树退出，仍保留占用。'}</p>}
        {snapshot?.inputFailure && <p role="alert">{snapshot.inputFailure.message}</p>}
        {focusError && !page && <p role="alert">{focusError}</p>}
        {historyError && <p role="alert">{historyError}</p>}
        <NativeConfirmationQueue agent={agent} confirmations={snapshot?.confirmations?.filter(item => item.replaySafe === true)} active={canConfirm} />
        </div>
        <TranscriptViewport showTools={toolsVisible} mobile={mobile} conversationId={focusedConversationId} transcript={transcript} snapshot={transcriptSnapshot} active={isSelected} />
        <Composer mobile={mobile} agent={agent} conversationId={focusedConversationId} unavailable={unavailable}
          focusPending={focusPending} />
        </div>
        {mobile ? <MobileDrawer id={panelId} page={page} tree={selectedId === agent.agentId && agentList(tree)}
          showTree={showTree} details={details} error={focusError} onPage={showPage} tall={tall} resize={resizeDrawer} />
          : navigation && <ConsoleRail side="right" id={panelId} closed={!detailsOpen} width={preferences.right}
            onResize={right => save({ right })}>{details}</ConsoleRail>}
        </ScriptPreviews>
      </section>
      return { agent, conversation, tree }
    })
  return <div className="console-workspace">
    {!mobile && <ConsoleRail side="left" id="console-agent-list" closed={listClosed} width={preferences.left}
      onResize={left => save({ left })}>{agentList(panels.find(panel => panel.agent === selected)?.tree)}</ConsoleRail>}
    {panels.map(panel => panel.conversation)}
  </div>
}
