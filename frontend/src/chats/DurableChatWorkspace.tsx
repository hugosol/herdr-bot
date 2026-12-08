import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import Markdown from 'react-markdown'
import './durable-chat.css'
import { NativeMapApproval } from './NativeMapApproval'
import { OperationConfirmation } from './OperationConfirmation'
import { confirmDurableOperation, type DurableConfirmation, fetchDurableTranscript, observeDurableChats, operateDurableChat, sendDurableInput, type DurableChat, type DurableSnapshot, type DurableTranscript } from '../controllers/chatController'

type ToolSummary = NonNullable<DurableSnapshot['tools']>[number]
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
  return <li className="durable-tool" data-error={tool.isError === true} key={`tool:${tool.conversationId}:${tool.entryId}:${tool.callId}`}>
    <details>
      <summary>
        <span className="durable-tool-name">{tool.name}</span>
        {description && description !== tool.name && <code>{description}</code>}
        <span className="durable-tool-status">{historical ? '历史状态：' + tool.status : tool.status}</span>
        {result && <span className="durable-tool-result">{result}</span>}
      </summary>
      {hasDetails && <div className="durable-tool-detail" role="region" aria-label="工具详情" tabIndex={0}>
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
  </li>
}

export function DurableTranscriptRows({ transcript, historical = false }: { transcript: DurableTranscript; historical?: boolean }) {
  const rows = []
  const { messages, tools } = transcript
  let toolIndex = 0
  let tool = tools?.[toolIndex]
  for (const message of messages) {
    while (tool && tool.entryId < message.entryId) {
      rows.push(toolRow(tool, historical))
      tool = tools?.[++toolIndex]
    }
    rows.push(<li key={message.entryId} className="durable-message" data-role={message.role}>
      <span className="durable-message-role">{message.role === 'user' ? '用户' : '助手'}</span>
      {message.role === 'user' ? <p className="durable-user-text">{message.text}</p>
        : <div className="durable-markdown"><Markdown skipHtml components={markdownComponents}>{message.text}</Markdown></div>}
    </li>)
  }
  while (tool) {
    rows.push(toolRow(tool, historical))
    tool = tools?.[++toolIndex]
  }
  return rows
}

function TranscriptViewport({ transcript, snapshot, active }: {
  transcript?: DurableTranscript; snapshot?: DurableSnapshot; active: boolean
}) {
  const viewport = useRef<HTMLDivElement>(null)
  const content = useRef<HTMLOListElement>(null)
  const following = useRef(true)
  const [readingEarlier, setReadingEarlier] = useState(false)
  function followLatest() {
    const element = viewport.current
    if (element) element.scrollTop = element.scrollHeight
  }
  useLayoutEffect(() => {
    if (active && following.current) followLatest()
  }, [active, transcript, snapshot?.streamingText])
  useEffect(() => {
    if (!active) return
    const observer = new ResizeObserver(() => { if (following.current) followLatest() })
    observer.observe(viewport.current!)
    observer.observe(content.current!)
    return () => observer.disconnect()
  }, [active])
  return <div className="durable-timeline">
    <div className="durable-transcript-scroll" ref={viewport} tabIndex={0} role="region" aria-label="对话阅读区"
      onScroll={event => {
        const element = event.currentTarget
        following.current = element.scrollHeight - element.scrollTop - element.clientHeight < 64
        setReadingEarlier(!following.current)
      }}>
      <ol className="durable-transcript" role="list" aria-label="对话正文" ref={content}>
        {transcript && <DurableTranscriptRows transcript={transcript} />}
        {snapshot?.streamingText && <li className="durable-message" data-role="assistant">
          <span className="durable-message-role">助手（生成中）</span>
          <div className="durable-markdown"><Markdown skipHtml components={markdownComponents}>{snapshot.streamingText}</Markdown></div>
        </li>}
      </ol>
      {!transcript?.messages.length && !transcript?.tools?.length && !snapshot?.streamingText &&
        <p className="durable-transcript-empty">{transcript ? '还没有消息，从下方开始对话。' : '正在读取对话正文…'}</p>}
    </div>
    {readingEarlier && <div className="durable-jump"><button type="button" onClick={() => {
      following.current = true; followLatest(); setReadingEarlier(false)
    }}>回到最新 ↓</button></div>}
  </div>
}

function mergeMessages(left: DurableTranscript['messages'], right: DurableTranscript['messages']) {
  const [base, extra] = left.length >= right.length ? [left, right] : [right, left]
  // Snapshots normally repeat a bounded tail. Search the shorter list and
  // avoid copying the transcript unless at least one entry is new to it.
  let missing: DurableTranscript['messages'] | undefined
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

function mergeTranscript(older: DurableTranscript | undefined, newer: DurableTranscript): DurableTranscript {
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
const pendingKey = (chat: DurableChat) => `pi-durable:pending:${chat.chatId}:${chat.runId}`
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

function Composer({ chat, unavailable }: { chat: DurableChat; unavailable: boolean }) {
  const key = pendingKey(chat)
  const [pending, setPending] = useState(() => {
    try { return storedInput(key) } catch { return undefined }
  })
  const [draft, setDraft] = useState('')
  const [submitting, setSubmitting] = useState(false)
  const [accepted, setAccepted] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const disabled = submitting || unavailable
  const inputId = 'durable-input-' + chat.chatId

  async function submit(retry?: PendingInput) {
    let input: PendingInput
    if (retry) input = retry
    else {
      try {
        const previous = storedInput(key)
        if (previous) {
          setPending(previous)
          setError(null)
          return
        }
        const requestId = Array.from(crypto.getRandomValues(new Uint8Array(16)), byte => byte.toString(16).padStart(2, '0')).join('')
        input = { requestId, text: draft }
        // Keep only dispatched text, and save it before the network request so
        // a reload or page close cannot turn a lost response into a new send.
        localStorage.setItem(key, JSON.stringify(input))
      } catch {
        setError('无法保存本次请求标识；未发送消息。')
        return
      }
    }
    setSubmitting(true)
    setAccepted(false)
    setError(null)
    const result = await sendDurableInput(chat, input.requestId, input.text)
    setSubmitting(false)
    if (result.kind === 'ok') {
      forgetInput(key, input.requestId)
      setPending(undefined)
      setAccepted(true)
      if (!retry) setDraft('')
    } else if (!retry && result.kind === 'rejected') {
      forgetInput(key, input.requestId)
      setError(result.message)
    } else {
      if (!retry) setDraft('')
      setPending(input)
      if (result.kind === 'rejected') setError(result.message)
    }
  }

  return <form className="durable-composer" onSubmit={event => {
    event.preventDefault()
    if (!disabled && !pending && draft.trim() !== '') void submit()
  }}>
    <label htmlFor={inputId}>消息</label>
    <textarea className="zone-form__input" id={inputId} rows={3} value={pending?.text ?? draft} disabled={disabled || Boolean(pending)}
      aria-describedby={inputId + '-hint'} placeholder="输入消息…"
      onKeyDown={event => {
        if (event.key === 'Enter' && (event.ctrlKey || event.metaKey) && !event.nativeEvent.isComposing) {
          event.preventDefault()
          event.currentTarget.form?.requestSubmit()
        }
      }} onChange={event => { setDraft(event.target.value); setAccepted(false) }} />
    <div className="durable-composer-footer">
      <span id={inputId + '-hint'}>{unavailable ? '当前运行不可输入；请查看会话状态。' : 'Enter 换行 · Ctrl / ⌘ + Enter 发送'}</span>
      <button type="submit" className="zone-register" disabled={disabled || Boolean(pending) || draft.trim() === ''}>
        {submitting ? '提交中…' : '发送'}
      </button>
    </div>
    {accepted && <p className="durable-input-receipt" role="status">输入已接纳，回复以对话正文为准。</p>}
    {pending && <button type="button" className="zone-dialog__cancel" disabled={disabled}
      onClick={() => void submit(pending)}>按同一请求重传</button>}
    {(error || pending) && <p className="zone-feedback" role="alert">{pending && UNKNOWN_INPUT}{pending && error && ' '}{error}</p>}
  </form>
}

type ConfirmationDecision =
  | { kind: 'submitting' }
  | { kind: 'uncertain'; message: string }
  | { kind: 'closed'; message: string; error?: boolean }

const definitiveConfirmationRejections = {
  'durable-chat-not-found': true,
  'durable-run-mismatch': true,
  'durable-operation-conflict': true,
  'durable-operation-forbidden': true,
}

const UNKNOWN_CONFIRMATION = '未确认审核结果；不自动重发。'

type LegacyConfirmation = Extract<DurableConfirmation, { expiresAt: number }>
type NativeConfirmation = Extract<DurableConfirmation, { replaySafe: true }>

function ConfirmationQueue({ chat, confirmations, active }: {
  chat: DurableChat; confirmations?: LegacyConfirmation[]; active: boolean
}) {
  const key = `pi-durable:confirmations:${chat.runId}`
  const [decisions, setDecisions] = useState(() => {
    const restored = new Map<string, ConfirmationDecision>()
    try {
      const ids: unknown = JSON.parse(sessionStorage.getItem(key) ?? '[]')
      if (Array.isArray(ids)) for (const id of ids) {
        if (typeof id === 'string') restored.set(id, { kind: 'uncertain', message: UNKNOWN_CONFIRMATION })
      }
    } catch { /* Unreadable approval state is not used. */ }
    return restored
  })
  const attempted = useRef<Set<string> | null>(null)
  const [shown, setShown] = useState<{ id: string; expiresAt: number }>()
  const [notice, setNotice] = useState<{ message: string; error?: boolean }>()
  const queue = confirmations?.filter(item => decisions.get(item.confirmationId)?.kind !== 'closed')
  const confirmation = queue?.find(item => item.confirmationId === shown?.id) ?? queue?.[0]
  const id = confirmation?.confirmationId
  const expiresAt = confirmation?.expiresAt
  useLayoutEffect(() => {
    if (shown?.id === id) return
    if (shown && !decisions.has(shown.id)) {
      setNotice({ message: Date.now() >= shown.expiresAt ? '本次审核已过期。' : '本次审核已取消。' })
    }
    setShown(id !== undefined && expiresAt !== undefined ? { id, expiresAt } : undefined)
  }, [id, expiresAt, shown, decisions])
  const decision = id ? decisions.get(id) : undefined

  function record(id: string, outcome: ConfirmationDecision) {
    setDecisions(current => new Map(current).set(id, outcome))
    if (outcome.kind === 'closed') setNotice(outcome)
    else if (outcome.kind === 'uncertain') setNotice({ message: outcome.message, error: true })
  }

  async function decide(approved: boolean) {
    if (!confirmation || !id || !active || decision?.kind === 'submitting') return
    if (decision?.kind === 'uncertain') {
      record(id, { kind: 'closed', message: decision.message, error: true })
      return
    }
    if (Date.now() >= confirmation.expiresAt) {
      record(id, { kind: 'closed', message: '本次审核已过期。' })
      return
    }
    const sent = attempted.current ??= new Set(decisions.keys())
    if (sent.has(id)) return
    sent.add(id)
    try {
      sessionStorage.setItem(key, JSON.stringify([...sent]))
    } catch {
      record(id, { kind: 'closed', message: '无法保存本次审核标识；未提交审核。', error: true })
      return
    }
    setNotice(undefined)
    record(id, { kind: 'submitting' })
    const receipt = await confirmDurableOperation(chat, id, approved)
    if (receipt.kind === 'ok') {
      record(id, { kind: 'closed', message: approved ? '批准已提交，不代表业务已完成。' : '已拒绝本次操作。' })
    } else if (receipt.kind === 'rejected' && Object.hasOwn(definitiveConfirmationRejections, receipt.code)) {
      record(id, { kind: 'closed', message: receipt.message, error: true })
    } else {
      record(id, { kind: 'uncertain', message: UNKNOWN_CONFIRMATION })
    }
  }

  return <>
    {active && confirmation && <OperationConfirmation key={id}
      title={confirmation.title} message={confirmation.message} expiresAt={confirmation.expiresAt}
      busy={decision?.kind === 'submitting'} error={decision?.kind === 'uncertain' ? decision.message : null}
      approveDisabled={decision?.kind === 'uncertain'} onApprove={() => void decide(true)} onReject={() => void decide(false)} />}
    {notice && !(active && decision?.kind === 'uncertain') && <p role={notice.error ? 'alert' : 'status'}>{notice.message}</p>}
  </>
}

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
  chat: DurableChat; confirmations?: NativeConfirmation[]; active: boolean
}) {
  const key = `pi-durable:approval-intents:${chat.chatId}`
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
    const receipt = await confirmDurableOperation(chat, id, approved, parameters)
    inFlight.current = false
    setSending(undefined)
    if (receipt.kind === 'rejected') {
      setFeedback({ id, message: receipt.message, error: true })
      if (receipt.code === 'durable-parameter-invalid') {
        try {
          const remaining = storedApprovalIntents(key).filter(item => item.confirmationId !== id || item.approved !== approved)
          if (remaining.length) localStorage.setItem(key, JSON.stringify(remaining))
          else localStorage.removeItem(key)
          setIntents(remaining)
        } catch { /* The form remains available for a new attempt. */ }
      }
    }
    if (receipt.kind !== 'ok' && !(receipt.kind === 'rejected' && receipt.code === 'durable-approval-unavailable')) return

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
      const sent = await sendDurableInput(chat, `approval-feedback:${id}`, rejection)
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

function WorkflowOutputs({ outputs }: { outputs?: { id: string; path: string }[] }) {
  if (!outputs?.length) return null
  return <ul aria-label="输出">{outputs.map(output => <li key={output.id}>{output.id}：{output.path}</li>)}</ul>
}

type Operation = { pending?: boolean; error?: string }
type Operations = Partial<Record<'abort' | 'release', Operation>>

function tabFeedback(snapshot: DurableSnapshot | undefined, launch: DurableChat, operations?: Operations) {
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

export function DurableChatWorkspace({ chats, selectedId, active = true, onSelect, onReleased }: {
  chats: DurableChat[]
  selectedId: string | null
  active?: boolean
  onSelect: (id: string) => void
  onReleased: (chatId: string, runId: string) => void
}) {
  const [views, setViews] = useState<Record<string, { snapshot?: DurableSnapshot; transcript?: DurableTranscript; historyError?: string }>>({})
  const [operations, setOperations] = useState<Record<string, Operations>>({})
  const [listOpen, setListOpen] = useState(false)

  function forget(chat: DurableChat) {
    const { chatId, runId } = chat
    forgetInput(pendingKey(chat))
    setViews(({ [runId]: _, ...current }) => current)
    setOperations(({ [runId]: _, ...current }) => current)
    onReleased(chatId, runId)
  }

  async function operate(chat: DurableChat, kind: 'abort' | 'release') {
    setOperations(current => ({ ...current, [chat.runId]: { ...current[chat.runId], [kind]: { pending: true } } }))
    const result = await operateDurableChat(chat, kind)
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
    const stop = observeDurableChats(chats, (runId, snapshot) => {
      if (!observing || retired.has(runId)) return
      if (snapshot.status === 'released') {
        const chat = chats.find(item => item.runId === runId)
        if (chat) {
          retired.add(runId)
          forget(chat)
        }
        return
      }
      setViews(current => ({ ...current, [runId]: {
        ...current[runId], snapshot, transcript: mergeTranscript(current[runId]?.transcript, snapshot),
      } }))
    }, () => {
      const started = ++connection
      for (const { chatId, runId, conversationId } of chats) {
        void fetchDurableTranscript(chatId).then(result => {
          if (!observing || started !== connection || retired.has(runId)) return
          setViews(current => {
            const view = current[runId]
            if (result.kind !== 'ok' || result.value.conversationId !== conversationId) {
              const historyError = result.kind === 'rejected' ? result.message : '无法补齐此 Chat 的持久正文。'
              return { ...current, [runId]: { ...view, historyError } }
            }
            const transcript = view?.transcript ? mergeTranscript(result.value, view.transcript) : result.value
            return { ...current, [runId]: { snapshot: view?.snapshot, transcript } }
          })
        })
      }
    })
    return () => { observing = false; stop() }
  }, [chats, onReleased])
  if (chats.length === 0) return <div className="durable-workspace-empty">
    <h2>从一条消息开始</h2>
    <p>尚无打开的 pi-durable Chat。</p>
    <p>发起 Chat 开始对话，或从历史中恢复已有对话。</p>
  </div>
  return <div className="durable-workspace" data-list-open={listOpen}>
    <button type="button" className="durable-switcher" aria-expanded={listOpen} aria-controls="durable-chat-list"
      onClick={() => setListOpen(!listOpen)}>{listOpen ? '收起会话列表' : '切换会话'} · {chats.length}</button>
    <aside className="durable-chat-list" id="durable-chat-list" aria-label="打开的会话">
    <h2>打开的会话 <span>{chats.length}</span></h2>
    <div className="durable-chat-tabs" role="tablist" aria-label="pi-durable Chats" aria-orientation="vertical"
      onKeyDown={event => {
        if (!['ArrowUp', 'ArrowDown', 'Home', 'End'].includes(event.key)) return
        event.preventDefault()
        const index = chats.findIndex(chat => chat.chatId === selectedId)
        const next = event.key === 'Home' ? 0 : event.key === 'End' ? chats.length - 1
          : (index + (event.key === 'ArrowDown' ? 1 : -1) + chats.length) % chats.length
        onSelect(chats[next].chatId)
        document.getElementById('durable-tab-' + chats[next].chatId)?.focus()
      }}>
      {chats.map(chat => {
        const feedback = tabFeedback(views[chat.runId]?.snapshot, chat, operations[chat.runId])
        const statusId = 'durable-status-' + chat.chatId
        return <button key={chat.chatId} type="button" role="tab"
          className="zone-dialog__cancel" id={'durable-tab-' + chat.chatId}
          aria-label={chat.name} aria-describedby={feedback ? statusId : undefined}
          aria-selected={selectedId === chat.chatId} aria-controls={'durable-chat-' + chat.chatId}
          tabIndex={selectedId === chat.chatId ? 0 : -1}
          onClick={() => {
            onSelect(chat.chatId)
            if (listOpen) document.querySelector<HTMLButtonElement>('.durable-switcher')?.focus()
            setListOpen(false)
          }}>
          <span className="durable-chat-name">{chat.name}</span>
          {feedback && <span id={statusId} className="durable-tab-status" data-kind={feedback.kind}>{feedback.text}</span>}
        </button>
      })}
    </div>
    </aside>
    {chats.map(chat => {
      const { snapshot, transcript, historyError } = views[chat.runId] ?? {}
      const operation = operations[chat.runId]
      const aborting = operation?.abort?.pending || snapshot?.status === 'aborting'
      const releasing = operation?.release?.pending || snapshot?.status === 'releasing'
      const releaseError = operation?.release?.error ?? snapshot?.releaseFailure?.message
      const abortError = snapshot?.abortCompleted ? undefined : operation?.abort?.error ?? snapshot?.abortFailure?.message
      const unavailable = Boolean(aborting || releasing || releaseError || (snapshot?.status ?? chat.status) !== 'ready')
      const failure = snapshot?.failure ?? chat.failure
      const feedback = tabFeedback(snapshot, chat, operation)
      const isSelected = active && selectedId === chat.chatId
      const canConfirm = isSelected && !unavailable
      return <section className="durable-conversation" key={chat.runId} role="tabpanel" id={'durable-chat-' + chat.chatId}
        aria-labelledby={'durable-tab-' + chat.chatId} hidden={selectedId !== chat.chatId}>
        <header className="durable-conversation-header">
        <div className="durable-conversation-heading"><h2>{chat.name}</h2>
          <p data-kind={feedback?.kind}>{feedback?.text ?? (snapshot ? '等待输入' : '正在连接…')}</p>
          <p className="durable-model-settings"><span>模型：{chat.model}</span><span>思考强度：{chat.thinking}</span></p>
        </div>
        <div className="durable-chat-actions">
          <button type="button" className="zone-dialog__cancel" disabled={unavailable} onClick={() => void operate(chat, 'abort')}>中止</button>
          <button type="button" className="zone-dialog__cancel" disabled={releasing} onClick={() => void operate(chat, 'release')}>释放会话</button>
        </div>
        </header>
        <div className="durable-conversation-alerts">
        {releaseError && <p role="alert">{releaseError}</p>}
        {abortError && <p role="alert">{abortError}</p>}
        {chat.initialInputFailure && <p role="alert">{chat.initialInputFailure.message}</p>}
        {failure && <p role="alert">{failure.message}{failure.exitUnconfirmed && ' 尚未确认进程树退出，仍保留占用。'}</p>}
        {snapshot?.inputFailure && <p role="alert">{snapshot.inputFailure.message}</p>}
        {historyError && <p role="alert">{historyError}</p>}
        {snapshot?.workflow && snapshot.workflow.calls.length > 0 && <details className="durable-workflow">
          <summary>Map 调用 · {snapshot.workflow.calls.length}</summary>
          <p>会话空闲不表示流程结束。外部节点不会随内部取消自动停止。</p>
          {snapshot.workflow.calls.map(call => <section key={call.callId} aria-label={call.mapTitle + ' ' + call.callId}>
            <h3>{call.mapTitle} · {call.status === 'finished' ? '已结束' : call.status === 'cancelled' ? '已取消' : '执行中'}</h3>
            <small>{call.callId}{call.parentCallId && ' · 父调用 ' + call.parentCallId}</small>
            <ul>{call.nodes.map(node => <li key={node.nodeId}>
              {node.nodeId} · {node.status}
              {node.approved && <span> · {node.approved === 'manual' ? '人工批准' : '自动批准'}</span>}
              {node.collected !== undefined && <span> · {node.collected ? '已收集' : '未收集'}</span>}
              {node.latestReportBody && <p>{node.latestReportBody}</p>}
              <WorkflowOutputs outputs={node.outputs} />
            </li>)}</ul>
            <WorkflowOutputs outputs={call.outputs} />
          </section>)}
        </details>}
        <ConfirmationQueue chat={chat} confirmations={snapshot?.confirmations?.filter(item => item.expiresAt !== null)} active={canConfirm} />
        <NativeConfirmationQueue chat={chat} confirmations={snapshot?.confirmations?.filter(item => item.replaySafe === true)} active={canConfirm} />
        </div>
        <TranscriptViewport transcript={transcript} snapshot={snapshot} active={isSelected} />
        <Composer chat={chat} unavailable={unavailable} />
      </section>
    })}
  </div>
}
