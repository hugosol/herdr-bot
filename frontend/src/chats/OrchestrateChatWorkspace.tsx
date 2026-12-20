import { type ReactNode, useEffect, useLayoutEffect, useRef, useState } from 'react'
import Markdown from 'react-markdown'
import { NierButton } from '../app/NierButton'
import './orchestrate-chat.css'
import { NativeMapApproval } from './NativeMapApproval'
import { OperationConfirmation } from './OperationConfirmation'
import { callStatusLabel, directTasks, type FailureLocation, managerBranches, SessionTree } from './SessionTree'
import { MapDetails } from './MapDetails'
import { ScriptOutput, ScriptPreviews } from './ScriptOutput'
import { confirmOrchestrateOperation, type OrchestrateConfirmation, fetchOrchestrateTranscript, focusOrchestrateConversation, observeOrchestrateChats, operateOrchestrateChat, sendOrchestrateInput, type OrchestrateChat, type OrchestrateSnapshot, type OrchestrateTranscript } from '../controllers/chatController'

type ToolSummary = NonNullable<OrchestrateSnapshot['tools']>[number]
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
  return <li className="orchestrate-tool" data-error={tool.isError === true} key={`tool:${tool.conversationId}:${tool.entryId}:${tool.callId}`}>
    <details>
      <summary>
        <span className="orchestrate-tool-name">{tool.name}</span>
        {description && description !== tool.name && <code>{description}</code>}
        <span className="orchestrate-tool-status">{historical ? '历史状态：' + tool.status : tool.status}</span>
        {result && <span className="orchestrate-tool-result">{result}</span>}
      </summary>
      {hasDetails && <div className="orchestrate-tool-detail" role="region" aria-label="工具详情" tabIndex={0}>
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
  return <button type="button" className="orchestrate-tool-toggle" aria-label={label} aria-expanded={visible}
    title={label} onClick={() => onChange(!visible)}>
    <svg aria-hidden="true" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.7">
      <path d="m8 6-6 6 6 6m8-12 6 6-6 6M14 3l-4 18" />
    </svg>
    <span>{label}</span><span aria-hidden="true" className="orchestrate-tool-short">工具</span>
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

export function OrchestrateTranscriptRows({ transcript, showTools, historical = false }: {
  transcript: OrchestrateTranscript; showTools: boolean; historical?: boolean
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
    rows.push(<li key={message.entryId} className="orchestrate-message" data-role={message.role}>
      <span className="orchestrate-message-role">
        {message.role === 'user' ? '用户' : '助手'}
        {message.timestamp !== undefined && messageTime(message.timestamp, today)}
      </span>
      {message.role === 'user' ? <p className="orchestrate-user-text">{message.text}</p>
        : <div className="orchestrate-markdown"><Markdown skipHtml components={markdownComponents}>{message.text}</Markdown></div>}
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
  transcript?: OrchestrateTranscript
  snapshot?: OrchestrateSnapshot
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
    observer.observe(mobile ? region.closest('.orchestrate-conversation')! : content.current!)
    return () => {
      element.removeEventListener('scroll', onScroll)
      observer.disconnect()
      scroller.current = null
    }
  }, [active, mobile, conversationId, positions])
  return <div className="orchestrate-timeline">
    <div className="orchestrate-transcript-scroll" ref={viewport} tabIndex={0} role="region" aria-label="对话阅读区">
      <ol className="orchestrate-transcript" role="list" aria-label="对话正文" ref={content}>
        {transcript && <OrchestrateTranscriptRows transcript={transcript} showTools={showTools} />}
        {snapshot?.streamingText && <li className="orchestrate-message" data-role="assistant">
          <span className="orchestrate-message-role">助手（生成中）</span>
          <div className="orchestrate-markdown"><Markdown skipHtml components={markdownComponents}>{snapshot.streamingText}</Markdown></div>
        </li>}
      </ol>
      {!transcript?.messages.length && !(showTools && transcript?.tools?.length) && !snapshot?.streamingText &&
        <p className="orchestrate-transcript-empty">{!transcript ? '正在读取对话正文…'
          : transcript.tools?.length ? '暂无对话消息。' : '还没有消息，从下方开始对话。'}</p>}
    </div>
    {readingEarlier && <div className="orchestrate-jump"><button type="button" onClick={() => {
      positions.delete(conversationId)
      restoring.current = false
      following.current = true; followLatest(); setReadingEarlier(false)
    }}>回到最新 ↓</button></div>}
  </div>
}

function mergeMessages(left: OrchestrateTranscript['messages'], right: OrchestrateTranscript['messages']) {
  const [base, extra] = left.length >= right.length ? [left, right] : [right, left]
  // Snapshots normally repeat a bounded tail. Search the shorter list and
  // avoid copying the transcript unless at least one entry is new to it.
  let missing: OrchestrateTranscript['messages'] | undefined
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

function mergeTranscript(older: OrchestrateTranscript | undefined, newer: OrchestrateTranscript): OrchestrateTranscript {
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
const pendingPrefix = (chat: Pick<OrchestrateChat, 'chatId' | 'runId'>) => `orchestrate:pending:${chat.chatId}:${chat.runId}:`
const pendingKey = (chat: Pick<OrchestrateChat, 'chatId' | 'runId'>, conversationId: number) => pendingPrefix(chat) + conversationId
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

function forgetChatInputs(chat: Pick<OrchestrateChat, 'chatId' | 'runId'>) {
  try {
    const prefix = pendingPrefix(chat)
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

function Composer({ chat, conversationId, unavailable, mobile, focusPending = false }: {
  mobile: boolean
  chat: OrchestrateChat; conversationId: number; unavailable: boolean; focusPending?: boolean
}) {
  const [states, setStates] = useState<Record<number, ComposerState>>({})
  const current = states[conversationId] ?? emptyComposer()
  const { pending, submitting, accepted, error } = current
  const disabled = submitting || unavailable || focusPending
  const inputId = 'orchestrate-input-' + chat.chatId + '-' + conversationId

  // A stored send belongs to the conversation that dispatched it, not to
  // whichever conversation is selected when the page reloads.
  useEffect(() => {
    let previous: PendingInput | undefined
    try { previous = storedInput(pendingKey(chat, conversationId)) } catch { previous = undefined }
    setStates(current => current[conversationId] ? current : {
      ...current, [conversationId]: { ...emptyComposer(), pending: previous },
    })
  }, [chat, conversationId])

  function update(id: number, change: (value: ComposerState) => ComposerState) {
    setStates(current => ({ ...current, [id]: change(current[id] ?? emptyComposer()) }))
  }

  async function submit(retry?: PendingInput) {
    const target = conversationId
    const key = pendingKey(chat, target)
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
    const result = await sendOrchestrateInput(chat, input.requestId, input.text, target)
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
    const panel = composer.closest<HTMLElement>('.orchestrate-conversation')!
    const alerts = panel.querySelector<HTMLElement>('.orchestrate-conversation-alerts')!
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

  return <form ref={form} className="orchestrate-composer" onSubmit={event => {
    event.preventDefault()
    if (!disabled && !pending && current.draft.trim() !== '') void submit()
  }}>
    <label htmlFor={inputId}>消息</label>
    <textarea className="zone-form__input" id={inputId} rows={mobile ? 1 : 2} value={pending?.text ?? current.draft}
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
    <div className="orchestrate-composer-footer">
      <span id={inputId + '-hint'}>{focusPending ? '正在切换 conversation；确认后才能输入。'
        : unavailable ? '当前运行不可输入；请查看会话状态。' : 'Enter 换行 · Ctrl / ⌘ + Enter 发送'}</span>
      <NierButton type="submit" variant="primary"
        disabled={disabled || Boolean(pending) || current.draft.trim() === ''}>
        {submitting ? '提交中…' : '发送'}
      </NierButton>
    </div>
    {accepted && <p className="orchestrate-input-receipt" role="status">输入已接纳，回复以对话正文为准。</p>}
    {pending && <NierButton disabled={disabled}
      onClick={() => void submit(pending)}>按同一请求重传</NierButton>}
    {(error || pending) && <p className="zone-feedback" role="alert">{pending && UNKNOWN_INPUT}{pending && error && ' '}{error}</p>}
  </form>
}

const UNKNOWN_CONFIRMATION = '未确认审核结果；不自动重发。'

type NativeConfirmation = Extract<OrchestrateConfirmation, { replaySafe: true }>

type NativeApprovalIntent = Pick<NativeConfirmation, 'confirmationId' | 'title'> & {
  approved: boolean
  parameters?: Record<string, unknown>
  feedback?: string
}

function storedApprovalIntents(key: string): NativeApprovalIntent[] {
  const intents: unknown = JSON.parse(localStorage.getItem(key) ?? '[]')
  if (!Array.isArray(intents) || !intents.every(item => item && typeof item.confirmationId === 'string' &&
    typeof item.title === 'string' && typeof item.approved === 'boolean' &&
    (item.parameters === undefined || (typeof item.parameters === 'object' && item.parameters !== null && !Array.isArray(item.parameters))) &&
    (item.feedback === undefined || typeof item.feedback === 'string'))) throw new Error('Invalid saved approval decisions')
  return intents
}

function NativeConfirmationQueue({ chat, confirmations, active }: {
  chat: OrchestrateChat; confirmations?: NativeConfirmation[]; active: boolean
}) {
  const key = `orchestrate:approval-intents:${chat.chatId}`
  const [intents, setIntents] = useState(() => {
    try { return storedApprovalIntents(key) } catch { return [] }
  })
  const [dismissed, setDismissed] = useState(() => new Set<string>())
  const [settled, setSettled] = useState(() => new Set<string>())
  const inFlight = useRef(false)
  const drafts = useRef(new Map<string, Record<string, Record<string, unknown>>>())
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
    const receipt = await confirmOrchestrateOperation(chat, id, approved, parameters)
    inFlight.current = false
    setSending(undefined)
    if (receipt.kind === 'rejected') {
      setFeedback({ id, message: receipt.message, error: true })
      if (receipt.code === 'orchestrate-parameter-invalid') {
        try {
          const remaining = storedApprovalIntents(key).filter(item => item.confirmationId !== id || item.approved !== approved)
          if (remaining.length) localStorage.setItem(key, JSON.stringify(remaining))
          else localStorage.removeItem(key)
          setIntents(remaining)
        } catch { /* The form remains available for a new attempt. */ }
      }
    }
    if (receipt.kind !== 'ok' && !(receipt.kind === 'rejected' && receipt.code === 'orchestrate-approval-unavailable')) return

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
      const sent = await sendOrchestrateInput(chat, `approval-feedback:${id}`, rejection)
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
        title={review.title} message={review.message} expiresAt={review.expiresAt}
        busy={false} error={feedback?.id === review.confirmationId ? feedback.message : null}
        onApprove={() => void answer({ confirmationId: review.confirmationId, title: review.title, approved: true }, false)}
        onReject={() => void answer({ confirmationId: review.confirmationId, title: review.title, approved: false }, false)}
        onDismiss={() => setDismissed(current => new Set(current).add(review.confirmationId))} />
      : <NativeMapApproval key={review.confirmationId}
        title={review.title} message={review.message} form={review.form}
        initial={drafts.current.get(review.confirmationId)}
        busy={false} error={feedback?.id === review.confirmationId ? feedback.message : null}
        onDraft={values => drafts.current.set(review.confirmationId, values)}
        onApprove={parameters => void answer({ confirmationId: review.confirmationId, title: review.title, approved: true, parameters }, false)}
        onReject={text => void answer({ confirmationId: review.confirmationId, title: review.title, approved: false, feedback: text }, false)}
        onDismiss={() => setDismissed(current => new Set(current).add(review.confirmationId))} />)}
    {pending?.map(item => dismissed.has(item.confirmationId) && <button key={item.confirmationId}
      type="button" className="zone-dialog__cancel" disabled={sending !== undefined} onClick={() => setDismissed(current => {
        const next = new Set(current)
        next.delete(item.confirmationId)
        return next
      })}>查看待审核操作：{item.title}</button>)}
    {intents.map(intent => !settled.has(intent.confirmationId) && <section key={intent.confirmationId} aria-label={intent.title}>
      <p>{intent.title} · {intent.approved ? '批准' : '拒绝'}</p>
      {sending === intent.confirmationId ? <p role="status">正在提交审核…</p> : <p role="alert">{UNKNOWN_CONFIRMATION}</p>}
      <button type="button" className="zone-dialog__cancel" disabled={sending !== undefined}
        onClick={() => void answer(intent, true)}>按原决定重试{intent.approved ? '批准' : '拒绝'}</button>
    </section>)}
    {feedback && feedback.id !== review?.confirmationId && <p role={feedback.error ? 'alert' : 'status'}>{feedback.message}</p>}
  </>
}

type Operation = { pending?: boolean; error?: string }
type Operations = Partial<Record<'abort' | 'release', Operation>>

type DesktopPanel = { collapsed: boolean; height?: number }
const desktopPanelKey = 'orchestrate.desktop-panel'

function readDesktopPanel(): DesktopPanel {
  try {
    const saved = JSON.parse(localStorage.getItem(desktopPanelKey) ?? 'null')
    return { collapsed: saved?.collapsed === true,
      height: Number.isSafeInteger(saved?.height) && saved.height > 0 ? saved.height : undefined }
  } catch {
    return { collapsed: false }
  }
}

const mobileIcons = {
  chats: 'M4 4h16v12H9l-5 4z M8 8h8 M8 12h5',
  tree: 'M5 3v14q0 2 2 2h5 M5 7h7 M12 4h8v6h-8z M12 16h8v6h-8z',
  details: 'M4 5h3v3H4z M11 6.5h9 M4 11h3v3H4z M11 12.5h9 M4 17h3v3H4z M11 18.5h9',
  abort: 'M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0 M9 9h6v6H9z',
  release: 'M10 4H4v16h6 M9 12h12 M16 7l5 5-5 5',
  working: 'M2 12h5l3-8 4 16 3-8h5',
  completed: 'M4 12l5 5L20 6',
  failure: 'M12 3 2 21h20L12 3z M12 9v5 M12 17v.2',
  idle: 'M20 12a8 8 0 1 1-16 0 8 8 0 1 1 16 0',
}

function MobileIcon({ name }: { name: keyof typeof mobileIcons }) {
  return <svg aria-hidden="true" width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor"
    strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round"><path d={mobileIcons[name]} /></svg>
}

type DrawerPage = 'tree' | 'details'
const drawerHeightKey = 'orchestrate.drawer-height'

function MobileDrawer({ id, page, tree, details, error, onPage, tall, resize }: {
  id: string; page?: DrawerPage; tree: ReactNode; details: ReactNode; error?: string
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
      const selected = dialog.current?.querySelector<HTMLButtonElement>('.orchestrate-tree-edge[aria-current="true"]')
      selected?.focus({ preventScroll: true })
      selected?.scrollIntoView?.({ block: 'nearest' })
    } else if (page) dialog.current?.focus({ preventScroll: true })
  }, [page])

  return <dialog id={id} ref={dialog} className="orchestrate-drawer" aria-label="编排详情" data-tall={tall}
    onCancel={event => { event.preventDefault(); onPage() }}>
    <div className="orchestrate-drawer-actions">
      {page === 'details' && tree && <button type="button" onClick={() => onPage('tree')}>
        <span aria-hidden="true">‹ </span>返回会话树
      </button>}
      <button type="button" className="orchestrate-drawer-grip" aria-label={tall ? '切换至半屏' : '展开至全屏'}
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
      <button type="button" className="orchestrate-drawer-close" onClick={() => onPage()}>关闭</button>
    </div>
    {error && <p role="alert">{error}</p>}
    <div hidden={page !== 'tree'}>{tree}</div>
    <div hidden={page !== 'details'}>{details}</div>
  </dialog>
}

function ContextPanel({ id, collapsed, height, onResize, children }: {
  id: string; collapsed: boolean; height?: number; onResize: (height: number) => void; children: ReactNode
}) {
  const panel = useRef<HTMLDivElement>(null)
  const separator = useRef<HTMLDivElement>(null)
  const drag = useRef<{ pointer: number; start: number; height: number } | null>(null)
  const [preview, setPreview] = useState<number>()
  const size = preview ?? height
  useLayoutEffect(() => {
    const handle = separator.current
    const area = panel.current!
    if (!handle) {
      drag.current = null
      setPreview(undefined)
      return
    }
    const observer = new ResizeObserver(() => {
      const total = area.parentElement!.clientHeight
      if (total) handle.setAttribute('aria-valuenow', String(Math.round(100 * area.offsetHeight / total)))
    })
    observer.observe(area)
    observer.observe(area.parentElement!)
    return () => observer.disconnect()
  }, [collapsed])

  function finishDrag(commit: boolean) {
    if (commit && preview !== undefined) onResize(panel.current!.offsetHeight)
    drag.current = null
    setPreview(undefined)
  }

  return <>
    <div ref={panel} id={id} className="orchestrate-context" hidden={collapsed}
      data-sized={size !== undefined || undefined} style={{ height: size }}>{children}</div>
    {!collapsed && <div ref={separator} role="separator" tabIndex={0} className="orchestrate-resize"
      aria-label="调整编排区高度" aria-controls={id} aria-orientation="horizontal" title="拖动或按上下方向键调整编排区高度"
      onPointerDown={event => {
        if (event.button !== 0 || !event.isPrimary) return
        event.currentTarget.setPointerCapture(event.pointerId)
        drag.current = { pointer: event.pointerId, start: event.clientY, height: panel.current!.offsetHeight }
      }}
      onPointerMove={event => {
        const start = drag.current
        if (start?.pointer === event.pointerId) setPreview(Math.max(0, start.height + event.clientY - start.start))
      }}
      onPointerUp={event => { if (drag.current?.pointer === event.pointerId) finishDrag(true) }}
      onLostPointerCapture={() => finishDrag(false)}
      onKeyDown={event => {
        if (event.key !== 'ArrowUp' && event.key !== 'ArrowDown') return
        event.preventDefault()
        const area = panel.current!
        const next = area.offsetHeight + (event.key === 'ArrowUp' ? -16 : 16)
        onResize(Math.max(80, Math.min(next, Math.floor(area.parentElement!.clientHeight * 0.7))))
      }} />}
  </>
}

type ViewState = {
  location?: FailureLocation
  tasks?: Map<string, string>
  snapshot?: OrchestrateSnapshot
  transcript?: OrchestrateTranscript
  transcriptConversationId?: number
  focusedConversationId?: number
  focusConfirmed?: symbol
  focusPending?: boolean
  focusError?: string
  historyError?: string
}

function tabFeedback(snapshot: OrchestrateSnapshot | undefined, launch: OrchestrateChat, operations?: Operations):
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

export function OrchestrateChatWorkspace({ chats, selectedId, active = true, onSelect, onReleased }: {
  chats: OrchestrateChat[]
  selectedId: string | null
  active?: boolean
  onSelect: (id: string) => void
  onReleased: (chatId: string, runId: string) => void
}) {
  const [views, setViews] = useState<Record<string, ViewState>>({})
  const [operations, setOperations] = useState<Record<string, Operations>>({})
  const [listOpen, setListOpen] = useState(false)
  const [showTools, setShowTools] = useState(false)
  const selected = chats.find(chat => chat.chatId === selectedId)
  const selectedConversation = selected && (views[selected.runId]?.focusedConversationId ?? selected.conversationId)
  useLayoutEffect(() => setShowTools(false), [active, selected?.runId, selectedConversation])
  const [desktopPanel, setDesktopPanel] = useState(readDesktopPanel)
  const [mobileQuery] = useState(() => window.matchMedia?.('(max-width: 700px)'))
  const [mobile, setMobile] = useState(mobileQuery?.matches ?? false)
  useEffect(() => {
    if (!mobileQuery) return
    const update = () => setMobile(mobileQuery.matches)
    mobileQuery.addEventListener('change', update)
    return () => mobileQuery.removeEventListener('change', update)
  }, [mobileQuery])

  const [drawer, setDrawer] = useState<{ runId: string; page: DrawerPage }>()
  const [tall, setTall] = useState(() => {
    try { return localStorage.getItem(drawerHeightKey) !== 'half' } catch { return true }
  })
  function resizeDrawer(next: boolean) {
    setTall(next)
    try { localStorage.setItem(drawerHeightKey, next ? 'tall' : 'half') } catch { /* Keep the in-page preference. */ }
  }
  useLayoutEffect(() => { setDrawer(undefined) }, [mobile, selectedId, active])

  function saveDesktopPanel(next: DesktopPanel) {
    setDesktopPanel(next)
    try { localStorage.setItem(desktopPanelKey, JSON.stringify(next)) } catch { /* Keep the in-page preference. */ }
  }
  const viewsRef = useRef(views)
  viewsRef.current = views

  function forget(chat: OrchestrateChat) {
    const { chatId, runId } = chat
    forgetChatInputs(chat)
    setViews(({ [runId]: _, ...current }) => current)
    setOperations(({ [runId]: _, ...current }) => current)
    onReleased(chatId, runId)
  }

  async function focusConversation(chat: OrchestrateChat, conversationId: number, showDetails = false) {
    const view = viewsRef.current[chat.runId]
    if (view?.focusPending || (view?.focusedConversationId ?? chat.conversationId) === conversationId) return
    setViews(current => ({ ...current, [chat.runId]: {
      ...current[chat.runId], focusPending: true, focusError: undefined,
    } }))
    const result = await focusOrchestrateConversation(chat, conversationId)
    if (result.kind !== 'ok') {
      setViews(current => {
        const currentView = current[chat.runId]
        if (!currentView) return current
        return { ...current, [chat.runId]: { ...currentView, focusPending: false,
          focusError: result.kind === 'rejected' ? result.message : '未确认切换 conversation；仍保留原正文。' } }
      })
      return
    }
    const selection = Symbol()
    const manager = showDetails && view?.snapshot?.workflow?.calls.some(call => call.conversationId === conversationId)
    setDrawer(current => current?.runId === chat.runId ? (manager ? { runId: chat.runId, page: 'details' } : undefined) : current)
    setViews(current => {
      const currentView = current[chat.runId]
      if (!currentView) return current
      const sameConversation = currentView.transcriptConversationId === conversationId
      return { ...current, [chat.runId]: {
        ...currentView, focusPending: false, focusError: undefined, focusConfirmed: selection,
        tasks: (currentView.focusedConversationId ?? chat.conversationId) === chat.conversationId
          ? directTasks(currentView.transcript?.tools, chat.conversationId) : currentView.tasks,
        focusedConversationId: conversationId, transcriptConversationId: conversationId,
        transcript: sameConversation ? currentView.transcript : undefined, historyError: undefined,
      } }
    })
    const history = await fetchOrchestrateTranscript(chat.chatId, conversationId === chat.conversationId ? undefined : conversationId)
    const wrongConversation = history.kind === 'ok' &&
      (history.value.transcriptConversationId ?? chat.conversationId) !== conversationId
    if (history.kind !== 'ok' || wrongConversation) {
      setViews(current => {
        const currentView = current[chat.runId]
        if (currentView?.focusConfirmed !== selection) return current
        const historyError = history.kind === 'rejected' ? history.message : '无法补齐此 conversation 的正文。'
        return { ...current, [chat.runId]: { ...currentView, historyError } }
      })
      return
    }
    setViews(current => {
      const currentView = current[chat.runId]
      if (currentView?.focusConfirmed !== selection) return current
      const transcript = currentView.transcript ? mergeTranscript(currentView.transcript, history.value) : history.value
      return { ...current, [chat.runId]: { ...currentView, transcript, historyError: undefined } }
    })
  }

  async function operate(chat: OrchestrateChat, kind: 'abort' | 'release') {
    setOperations(current => ({ ...current, [chat.runId]: { ...current[chat.runId], [kind]: { pending: true } } }))
    const result = await operateOrchestrateChat(chat, kind)
    if (result.kind === 'ok' && kind === 'release') {
      forget(chat)
      return
    }
    const error = result.kind === 'rejected' ? result.message : result.kind === 'unreachable'
      ? (kind === 'abort' ? '尚未确认中止；仍可释放会话。' : '未确认进程树退出；已保留此 Chat。') : undefined
    setOperations(current => current[chat.runId]
      ? { ...current, [chat.runId]: { ...current[chat.runId], [kind]: { error } } } : current)
  }
  // The feed observes every open run and is independent of selection.
  useEffect(() => {
    if (chats.length === 0) return
    let connection = 0
    let observing = true
    const retired = new Set<string>()
    const stop = observeOrchestrateChats(chats, (runId, snapshot) => {
      if (!observing || retired.has(runId)) return
      if (snapshot.status === 'released') {
        const chat = chats.find(item => item.runId === runId)
        if (chat) {
          retired.add(runId)
          forget(chat)
        }
        return
      }
      const chat = chats.find(item => item.runId === runId)
      if (!chat) return
      setViews(current => {
        const view = current[runId]
        const snapshotFocus = snapshot.focusedConversationId
        // A page that already confirmed a switch must not follow a delayed
        // snapshot of the conversation it switched away from.
        if ((view?.focusPending || view?.focusConfirmed) && snapshotFocus !== undefined &&
            snapshotFocus !== (view.focusedConversationId ?? chat.conversationId)) {
          return { ...current, [runId]: { ...view, snapshot } }
        }
        const conversationId = snapshotFocus ?? view?.focusedConversationId ?? chat.conversationId
        const owner = view?.transcriptConversationId ?? view?.focusedConversationId ?? chat.conversationId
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
      for (const chat of chats) {
        const previous = viewsRef.current[chat.runId]
        const conversationId = previous?.focusedConversationId ?? chat.conversationId
        void fetchOrchestrateTranscript(chat.chatId, conversationId === chat.conversationId ? undefined : conversationId).then(result => {
          if (!observing || started !== connection || retired.has(chat.runId)) return
          setViews(current => {
            const view = current[chat.runId]
            if (view?.focusConfirmed !== previous?.focusConfirmed ||
                (view?.focusedConversationId ?? chat.conversationId) !== conversationId) return current
            if (result.kind !== 'ok' || (result.value.transcriptConversationId ?? chat.conversationId) !== conversationId) {
              const historyError = result.kind === 'rejected' ? result.message : '无法补齐此 Chat 的持久正文。'
              return { ...current, [chat.runId]: { ...view, historyError } }
            }
            const transcript = view?.transcript ? mergeTranscript(result.value, view.transcript) : result.value
            return { ...current, [chat.runId]: {
              ...view, transcript, transcriptConversationId: conversationId, historyError: undefined,
            } }
          })
        })
      }
    })
    return () => { observing = false; stop() }
  }, [chats, onReleased])
  if (chats.length === 0) return <div className="nier-sheet nier-empty orchestrate-workspace-empty">
    <h2>从一条消息开始</h2>
    <p>尚无打开的 Orchestrate Chat。</p>
    <p>发起 Chat 开始对话，或从历史中恢复已有对话。</p>
  </div>
  return <div className="orchestrate-workspace" data-list-open={listOpen}>
    {!mobile && <button type="button" className="orchestrate-switcher" aria-expanded={listOpen} aria-controls="orchestrate-chat-list"
      onClick={() => setListOpen(!listOpen)}>{listOpen ? '收起会话列表' : '切换会话'} · {chats.length}</button>}
    <aside className="orchestrate-chat-list" id="orchestrate-chat-list" aria-label="打开的会话" popover={mobile ? 'auto' : undefined}>
    <h2>打开的会话 <span>{chats.length}</span>
      {mobile && <button type="button" popoverTarget="orchestrate-chat-list" popoverTargetAction="hide">关闭</button>}
    </h2>
    <div className="orchestrate-chat-tabs" role="tablist" aria-label="Orchestrate Chats" aria-orientation="vertical"
      onKeyDown={event => {
        if (!['ArrowUp', 'ArrowDown', 'Home', 'End'].includes(event.key)) return
        event.preventDefault()
        const index = chats.findIndex(chat => chat.chatId === selectedId)
        const next = event.key === 'Home' ? 0 : event.key === 'End' ? chats.length - 1
          : (index + (event.key === 'ArrowDown' ? 1 : -1) + chats.length) % chats.length
        onSelect(chats[next].chatId)
        document.getElementById('orchestrate-tab-' + chats[next].chatId)?.focus()
      }}>
      {chats.map(chat => {
        const feedback = tabFeedback(views[chat.runId]?.snapshot, chat, operations[chat.runId])
        const statusId = 'orchestrate-status-' + chat.chatId
        return <button key={chat.chatId} type="button" role="tab"
          className="zone-dialog__cancel" id={'orchestrate-tab-' + chat.chatId}
          aria-label={chat.name} aria-describedby={feedback ? statusId : undefined}
          aria-selected={selectedId === chat.chatId} aria-controls={'orchestrate-chat-' + chat.chatId}
          tabIndex={selectedId === chat.chatId ? 0 : -1}
          onClick={event => {
            if (mobile) event.currentTarget.closest('aside')?.hidePopover()
            onSelect(chat.chatId)
            if (listOpen) document.querySelector<HTMLButtonElement>('.orchestrate-switcher')?.focus()
            setListOpen(false)
          }}>
          <span className="orchestrate-chat-name">{chat.name}</span>
          {feedback && <span id={statusId} className="orchestrate-tab-status" data-kind={feedback.kind}>{feedback.text}</span>}
        </button>
      })}
    </div>
    </aside>
    {chats.map(chat => {
      const view = views[chat.runId] ?? {}
      const { snapshot, transcript, historyError, focusError, focusPending } = view
      const focusedConversationId = view.focusedConversationId ?? chat.conversationId
      const transcriptSnapshot = snapshot &&
        (snapshot.focusedConversationId ?? focusedConversationId) === focusedConversationId ? snapshot : undefined
      const calls = snapshot?.workflow?.calls ?? []
      const root = calls.find(call => call.conversationId === chat.conversationId)
      const atRoot = focusedConversationId === chat.conversationId
      const selectedCall = atRoot ? root : calls.find(call => call.conversationId === focusedConversationId)
      const tasks = atRoot ? directTasks(transcript?.tools, chat.conversationId) : view.tasks
      const showTree = calls.length > (root ? 1 : 0) || Boolean(tasks?.size)
      const panelLabel = showTree ? '会话树' : selectedCall ? '执行详情' : undefined
      const navigation = panelLabel ? managerBranches(calls, root) : undefined
      const panelId = 'orchestrate-context-' + chat.chatId
      const page = drawer?.runId === chat.runId ? drawer.page : undefined
      const collapsed = mobile ? !page : desktopPanel.collapsed
      function showPage(next?: DrawerPage) {
        setDrawer(next ? { runId: chat.runId, page: next } : undefined)
      }
      function togglePanel() {
        if (mobile) showPage(showTree ? 'tree' : 'details')
        else saveDesktopPanel({ ...desktopPanel, collapsed: !collapsed })
      }
      const compactStatus = !mobile && collapsed && calls.length > 0
        ? selectedCall?.status ?? (calls.some(call => call.status === 'active') ? 'active'
          : calls.every(call => call.status === 'cancelled') ? 'cancelled' : 'finished')
        : undefined
      const firstFailure = navigation?.firstFailure
      const location = view.location
      const locatedNode = location && navigation?.branches.get(location.callId)?.call.nodes.find(node =>
        node.nodeId === location.nodeId && node.attemptId === location.attemptId && node.status === 'failed')
      const operation = operations[chat.runId]
      const aborting = operation?.abort?.pending || snapshot?.status === 'aborting'
      const releasing = operation?.release?.pending || snapshot?.status === 'releasing'
      const releaseError = operation?.release?.error ?? snapshot?.releaseFailure?.message
      const abortError = snapshot?.abortCompleted ? undefined : operation?.abort?.error ?? snapshot?.abortFailure?.message
      const unavailable = Boolean(aborting || releasing || releaseError || (snapshot?.status ?? chat.status) !== 'ready')
      const failure = snapshot?.failure ?? chat.failure
      const feedback = tabFeedback(snapshot, chat, operation)
      const isSelected = active && selectedId === chat.chatId
      const toolsVisible = isSelected && showTools
      const canConfirm = isSelected && !unavailable
      const focus = {
        disabled: unavailable || !!focusPending,
        location: locatedNode ? location : undefined,
        onFocus: (conversationId: number) => {
          if (location) setViews(current => ({ ...current, [chat.runId]: { ...current[chat.runId], location: undefined } }))
          if (mobile && conversationId === focusedConversationId) showPage()
          else void focusConversation(chat, conversationId, page === 'details')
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
        setViews(current => ({ ...current, [chat.runId]: {
          ...current[chat.runId],
          location: { callId: call.callId, nodeId: node.nodeId, attemptId: node.attemptId, ancestors },
        } }))
        if (mobile) showPage(call === selectedCall ? 'details' : 'tree')
        else if (collapsed) togglePanel()
        if (!unavailable && call.conversationId !== undefined) void focusConversation(chat, call.conversationId, true)
      }
      const tree = navigation && showTree && <SessionTree chat={chat} failures={navigation.failures} branches={navigation.top}
        root={root} tasks={tasks} phases={snapshot?.phases} focusedConversationId={focusedConversationId} {...focus} />
      const details = navigation && <MapDetails call={selectedCall} branches={navigation.branches} {...focus} />
      return <section className="orchestrate-conversation" key={chat.runId} role="tabpanel" id={'orchestrate-chat-' + chat.chatId}
        aria-labelledby={'orchestrate-tab-' + chat.chatId} hidden={selectedId !== chat.chatId}>
        <header className="orchestrate-conversation-header">
        <div className="orchestrate-conversation-heading">
          {!mobile && <h2>{chat.name}{selectedCall && <span className="orchestrate-current-manager"> / {selectedCall.mapTitle}</span>}</h2>}
          <p data-kind={feedback?.kind}>{mobile && <MobileIcon name={feedback?.kind ?? 'idle'} />}
            {feedback?.text ?? (snapshot ? '等待输入' : '正在连接…')}</p>
          <p className="orchestrate-model-settings"><span>{!mobile && '模型：'}{chat.model}</span><span>{mobile ? '思考 ' : '思考强度：'}{chat.thinking}</span></p>
        </div>
        <div className="orchestrate-chat-actions">
          {mobile && <button type="button" popoverTarget="orchestrate-chat-list" aria-label="切换会话">
            <MobileIcon name="chats" />切换{chats.length > 1 && <span>{chats.length}</span>}
          </button>}
          {panelLabel && <button type="button" className="orchestrate-panel-toggle" aria-label={panelLabel} aria-expanded={mobile ? page === (showTree ? 'tree' : 'details') : !collapsed}
            aria-controls={panelId} aria-haspopup={mobile ? 'dialog' : undefined} onClick={togglePanel}>
            {mobile ? <MobileIcon name={showTree ? 'tree' : 'details'} /> : <span aria-hidden="true">{collapsed ? '▸' : '▾'} </span>}{panelLabel}
            {compactStatus && <span> · {callStatusLabel(compactStatus)}</span>}
          </button>}
          {mobile && showTree && selectedCall && <button type="button" aria-label="执行详情" aria-expanded={page === 'details'}
            aria-controls={panelId} aria-haspopup="dialog" onClick={() => showPage('details')}>
            <MobileIcon name="details" />详情
          </button>}
          {!!transcript?.tools?.length && <ToolToggle visible={toolsVisible} onChange={setShowTools} />}
          {firstFailure && <button type="button" className="orchestrate-failure-count" disabled={focusPending}
            title="定位首个失败节点" onClick={locateFailure}>{navigation.failures} 失败</button>}
          <button type="button" className="zone-dialog__cancel orchestrate-abort" disabled={unavailable} aria-label="中止" title="中止"
            onClick={() => void operate(chat, 'abort')}>{mobile ? <MobileIcon name="abort" /> : '中止'}</button>
          <button type="button" className="zone-dialog__cancel orchestrate-release" disabled={releasing} aria-label="释放会话" title="释放会话"
            onClick={() => void operate(chat, 'release')}>{mobile ? <MobileIcon name="release" /> : '释放会话'}</button>
        </div>
        </header>
        <ScriptPreviews chatId={chat.chatId} tools={toolsVisible ? transcript?.tools : undefined} active={isSelected} nodesVisible={mobile ? page === 'details' : !collapsed}>
        {navigation && (mobile
          ? <MobileDrawer id={panelId} page={page} tree={tree} details={details} error={focusError}
            onPage={showPage} tall={tall} resize={resizeDrawer} />
          : <ContextPanel id={panelId} collapsed={collapsed} height={desktopPanel.height}
            onResize={height => saveDesktopPanel({ ...desktopPanel, height })}>{tree}{details}</ContextPanel>)}
        <div className="orchestrate-conversation-alerts">
        {releaseError && <p role="alert">{releaseError}</p>}
        {abortError && <p role="alert">{abortError}</p>}
        {chat.initialInputFailure && <p role="alert">{chat.initialInputFailure.message}</p>}
        {failure && <p role="alert">{failure.message}{failure.exitUnconfirmed && ' 尚未确认进程树退出，仍保留占用。'}</p>}
        {snapshot?.inputFailure && <p role="alert">{snapshot.inputFailure.message}</p>}
        {focusError && !page && <p role="alert">{focusError}</p>}
        {historyError && <p role="alert">{historyError}</p>}
        <NativeConfirmationQueue chat={chat} confirmations={snapshot?.confirmations?.filter(item => item.replaySafe === true)} active={canConfirm} />
        </div>
        <TranscriptViewport showTools={toolsVisible} mobile={mobile} conversationId={focusedConversationId} transcript={transcript} snapshot={transcriptSnapshot} active={isSelected} />
        </ScriptPreviews>
        <Composer mobile={mobile} chat={chat} conversationId={focusedConversationId} unavailable={unavailable}
          focusPending={focusPending} />
      </section>
    })}
  </div>
}
