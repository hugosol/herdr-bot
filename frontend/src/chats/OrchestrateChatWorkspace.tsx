import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import Markdown from 'react-markdown'
import './orchestrate-chat.css'
import { NativeMapApproval } from './NativeMapApproval'
import { OperationConfirmation } from './OperationConfirmation'
import { callStatusLabel, SessionTree } from './SessionTree'
import { confirmOrchestrateOperation, type OrchestrateConfirmation, fetchOrchestrateTranscript, fetchScriptOutputPreviews, focusOrchestrateConversation, observeOrchestrateChats, operateOrchestrateChat, sendOrchestrateInput, type OrchestrateChat, type OrchestrateSnapshot, type OrchestrateTranscript, type ScriptOutputObservation } from '../controllers/chatController'

type ToolSummary = NonNullable<OrchestrateSnapshot['tools']>[number]
type PreviewRead = { observation?: ScriptOutputObservation; unavailable?: boolean }
const emptyPreviewReads = new Map<string, PreviewRead>()

function samePreview(left?: ScriptOutputObservation, right?: ScriptOutputObservation) {
  if (left === right) return true
  if (!left || !right || left.state !== right.state || left.saveFailed !== right.saveFailed) return false
  const a = left.preview
  const b = right.preview
  if (!a || !b) return a === b
  return a.lastOutputAt === b.lastOutputAt && a.lines.length === b.lines.length && a.lines.every((line, index) => line === b.lines[index])
}

function useScriptOutputPreviews(chatId: string, tools: ToolSummary[] | undefined, active: boolean, historical: boolean) {
  const attempts = useMemo(() => JSON.stringify(tools?.flatMap(tool => tool.dispatchAttempt
    ? [[tool.dispatchAttempt.attemptId, !historical && tool.status !== 'done']] : []) ?? []), [tools, historical])
  const [read, setRead] = useState<{ chatId: string; attempts: Map<string, PreviewRead> }>()
  useEffect(() => {
    if (!active) return
    const pending = new Map<string, boolean>(JSON.parse(attempts))
    if (!pending.size) return
    const controller = new AbortController()
    let timer: number | undefined
    async function refresh(ids: string[]) {
      const updates = new Map<string, PreviewRead>()
      const refreshIds: string[] = []
      for (let start = 0; start < ids.length; start += 128) {
        const batch = ids.slice(start, start + 128)
        const result = await fetchScriptOutputPreviews(chatId, batch, controller.signal)
        if (controller.signal.aborted) return
        for (const attempt of batch) {
          const observation = result.kind === 'ok' && Object.hasOwn(result.value.previews, attempt) ? result.value.previews[attempt] : undefined
          const unavailable = result.kind !== 'ok' || observation?.state === 'unavailable'
          updates.set(attempt, { observation, unavailable })
          if (observation?.state === 'tracking' || (!observation && pending.get(attempt)) || result.kind !== 'ok') refreshIds.push(attempt)
        }
      }
      setRead(previous => {
        const old = previous?.chatId === chatId ? previous.attempts : emptyPreviewReads
        let next: Map<string, PreviewRead> | undefined
        for (const [attempt, update] of updates) {
          const before = old.get(attempt)
          const current = update.unavailable && before?.observation?.preview ? { ...update, observation: before.observation } : update
          if (before && before.unavailable === current.unavailable && samePreview(before.observation, current.observation)) continue
          next ??= new Map(old)
          next.set(attempt, current)
        }
        return next ? { chatId, attempts: next } : previous
      })
      if (refreshIds.length) timer = window.setTimeout(() => void refresh(refreshIds), 500)
    }
    void refresh([...pending.keys()])
    return () => { controller.abort(); window.clearTimeout(timer) }
  }, [active, attempts, chatId])
  return read?.chatId === chatId ? read?.attempts ?? emptyPreviewReads : emptyPreviewReads
}

function ScriptOutput({ known, read }: { known: boolean; read?: PreviewRead }) {
  const { observation, unavailable } = read ?? {}
  if (!known && !observation) return null
  const preview = observation?.preview
  const status = unavailable || observation?.state === 'unavailable' ? '无法读取脚本输出预览'
    : observation?.state === 'tracking' ? (preview ? '正在跟踪 · 最近已保存' : '正在跟踪，等待输出')
    : observation?.state === 'finished' ? '执行已结束 · 最后保存'
    : observation?.state === 'interrupted' ? '跟踪已中断 · 最后保存'
    : read ? '无已保存的输出预览' : '正在读取脚本输出预览…'
  return <section className="orchestrate-script-preview" aria-label="脚本输出预览">
    <p>脚本输出预览 · {status}{observation?.saveFailed && ' · 最新输出未能保存'}</p>
    {preview && <pre tabIndex={0}>{preview.lines.join('\n')}</pre>}
  </section>
}

const markdownComponents = { h1: 'h3', h2: 'h3' } as const

function ToolDetail({ label, text, truncated }: { label: string; text: string; truncated?: boolean }) {
  return <section aria-label={label}>
    <h4>{label}{truncated && <small>（已截断）</small>}</h4>
    <pre>{text}</pre>
  </section>
}

function toolRow(tool: ToolSummary, historical: boolean, previews: Map<string, PreviewRead>) {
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
      read={previews.get(tool.dispatchAttempt.attemptId)} />}
  </li>
}

export function OrchestrateTranscriptRows({ transcript, chatId, active, historical = false }: {
  transcript: OrchestrateTranscript; chatId: string; active: boolean; historical?: boolean
}) {
  const rows = []
  const { messages, tools } = transcript
  const previews = useScriptOutputPreviews(chatId, tools, active, historical)
  let toolIndex = 0
  let tool = tools?.[toolIndex]
  for (const message of messages) {
    while (tool && tool.entryId < message.entryId) {
      rows.push(toolRow(tool, historical, previews))
      tool = tools?.[++toolIndex]
    }
    rows.push(<li key={message.entryId} className="orchestrate-message" data-role={message.role}>
      <span className="orchestrate-message-role">{message.role === 'user' ? '用户' : '助手'}</span>
      {message.role === 'user' ? <p className="orchestrate-user-text">{message.text}</p>
        : <div className="orchestrate-markdown"><Markdown skipHtml components={markdownComponents}>{message.text}</Markdown></div>}
    </li>)
  }
  while (tool) {
    rows.push(toolRow(tool, historical, previews))
    tool = tools?.[++toolIndex]
  }
  return rows
}

function TranscriptViewport({ chatId, transcript, snapshot, active }: {
  chatId: string; transcript?: OrchestrateTranscript; snapshot?: OrchestrateSnapshot; active: boolean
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
  return <div className="orchestrate-timeline">
    <div className="orchestrate-transcript-scroll" ref={viewport} tabIndex={0} role="region" aria-label="对话阅读区"
      onScroll={event => {
        const element = event.currentTarget
        following.current = element.scrollHeight - element.scrollTop - element.clientHeight < 64
        setReadingEarlier(!following.current)
      }}>
      <ol className="orchestrate-transcript" role="list" aria-label="对话正文" ref={content}>
        {transcript && <OrchestrateTranscriptRows transcript={transcript} chatId={chatId} active={active} />}
        {snapshot?.streamingText && <li className="orchestrate-message" data-role="assistant">
          <span className="orchestrate-message-role">助手（生成中）</span>
          <div className="orchestrate-markdown"><Markdown skipHtml components={markdownComponents}>{snapshot.streamingText}</Markdown></div>
        </li>}
      </ol>
      {!transcript?.messages.length && !transcript?.tools?.length && !snapshot?.streamingText &&
        <p className="orchestrate-transcript-empty">{transcript ? '还没有消息，从下方开始对话。' : '正在读取对话正文…'}</p>}
    </div>
    {readingEarlier && <div className="orchestrate-jump"><button type="button" onClick={() => {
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

function Composer({ chat, conversationId, unavailable, focusPending = false }: {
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

  return <form className="orchestrate-composer" onSubmit={event => {
    event.preventDefault()
    if (!disabled && !pending && current.draft.trim() !== '') void submit()
  }}>
    <label htmlFor={inputId}>消息</label>
    <textarea className="zone-form__input" id={inputId} rows={3} value={pending?.text ?? current.draft}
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
      <button type="submit" className="zone-register"
        disabled={disabled || Boolean(pending) || current.draft.trim() === ''}>
        {submitting ? '提交中…' : '发送'}
      </button>
    </div>
    {accepted && <p className="orchestrate-input-receipt" role="status">输入已接纳，回复以对话正文为准。</p>}
    {pending && <button type="button" className="zone-dialog__cancel" disabled={disabled}
      onClick={() => void submit(pending)}>按同一请求重传</button>}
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

function WorkflowOutputs({ outputs }: { outputs?: { id: string; path: string }[] }) {
  if (!outputs?.length) return null
  return <ul aria-label="输出">{outputs.map(output => <li key={output.id}>{output.id}：{output.path}</li>)}</ul>
}

type Operation = { pending?: boolean; error?: string }
type Operations = Partial<Record<'abort' | 'release', Operation>>

type ViewState = {
  snapshot?: OrchestrateSnapshot
  transcript?: OrchestrateTranscript
  transcriptConversationId?: number
  focusedConversationId?: number
  focusConfirmed?: number
  focusPending?: boolean
  focusError?: string
  historyError?: string
}

function tabFeedback(snapshot: OrchestrateSnapshot | undefined, launch: OrchestrateChat, operations?: Operations) {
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
  const viewsRef = useRef(views)
  viewsRef.current = views

  function forget(chat: OrchestrateChat) {
    const { chatId, runId } = chat
    forgetChatInputs(chat)
    setViews(({ [runId]: _, ...current }) => current)
    setOperations(({ [runId]: _, ...current }) => current)
    onReleased(chatId, runId)
  }

  async function focusConversation(chat: OrchestrateChat, conversationId: number) {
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
    setViews(current => {
      const currentView = current[chat.runId]
      if (!currentView) return current
      const sameConversation = currentView.transcriptConversationId === conversationId
      return { ...current, [chat.runId]: {
        ...currentView, focusPending: false, focusError: undefined, focusConfirmed: conversationId,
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
        if (currentView?.transcriptConversationId !== conversationId) return current
        const historyError = history.kind === 'rejected' ? history.message : '无法补齐此 conversation 的正文。'
        return { ...current, [chat.runId]: { ...currentView, historyError } }
      })
      return
    }
    setViews(current => {
      const currentView = current[chat.runId]
      if (currentView?.transcriptConversationId !== conversationId) return current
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
        if (view?.focusConfirmed !== undefined && snapshotFocus !== undefined && snapshotFocus !== view.focusConfirmed) {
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
        const conversationId = viewsRef.current[chat.runId]?.focusedConversationId ?? chat.conversationId
        void fetchOrchestrateTranscript(chat.chatId, conversationId === chat.conversationId ? undefined : conversationId).then(result => {
          if (!observing || started !== connection || retired.has(chat.runId)) return
          setViews(current => {
            const view = current[chat.runId]
            if ((view?.focusedConversationId ?? chat.conversationId) !== conversationId) return current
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
  if (chats.length === 0) return <div className="orchestrate-workspace-empty">
    <h2>从一条消息开始</h2>
    <p>尚无打开的 orchestrate Chat。</p>
    <p>发起 Chat 开始对话，或从历史中恢复已有对话。</p>
  </div>
  return <div className="orchestrate-workspace" data-list-open={listOpen}>
    <button type="button" className="orchestrate-switcher" aria-expanded={listOpen} aria-controls="orchestrate-chat-list"
      onClick={() => setListOpen(!listOpen)}>{listOpen ? '收起会话列表' : '切换会话'} · {chats.length}</button>
    <aside className="orchestrate-chat-list" id="orchestrate-chat-list" aria-label="打开的会话">
    <h2>打开的会话 <span>{chats.length}</span></h2>
    <div className="orchestrate-chat-tabs" role="tablist" aria-label="orchestrate Chats" aria-orientation="vertical"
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
          onClick={() => {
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
      return <section className="orchestrate-conversation" key={chat.runId} role="tabpanel" id={'orchestrate-chat-' + chat.chatId}
        aria-labelledby={'orchestrate-tab-' + chat.chatId} hidden={selectedId !== chat.chatId}>
        <header className="orchestrate-conversation-header">
        <div className="orchestrate-conversation-heading"><h2>{chat.name}</h2>
          <p data-kind={feedback?.kind}>{feedback?.text ?? (snapshot ? '等待输入' : '正在连接…')}</p>
          <p className="orchestrate-model-settings"><span>模型：{chat.model}</span><span>思考强度：{chat.thinking}</span></p>
        </div>
        <div className="orchestrate-chat-actions">
          <button type="button" className="zone-dialog__cancel" disabled={unavailable} onClick={() => void operate(chat, 'abort')}>中止</button>
          <button type="button" className="zone-dialog__cancel" disabled={releasing} onClick={() => void operate(chat, 'release')}>释放会话</button>
        </div>
        </header>
        <SessionTree chat={chat} calls={snapshot?.workflow?.calls} tools={transcript?.tools} phases={snapshot?.phases}
          focusedConversationId={focusedConversationId}
          disabled={unavailable || focusPending}
          onFocus={conversationId => void focusConversation(chat, conversationId)} />
        {snapshot?.workflow && snapshot.workflow.calls.length > 0 && <details className="orchestrate-workflow">
          <summary>运行概要 · {snapshot.workflow.calls.length}</summary>
          <p>会话空闲不表示流程结束。外部节点不会随内部取消自动停止。</p>
          {snapshot.workflow.calls.map(call => <section key={call.callId} aria-label={call.mapTitle + ' ' + call.callId}>
            <h3>{call.mapTitle} · {callStatusLabel(call.status)}</h3>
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
        <div className="orchestrate-conversation-alerts">
        {releaseError && <p role="alert">{releaseError}</p>}
        {abortError && <p role="alert">{abortError}</p>}
        {chat.initialInputFailure && <p role="alert">{chat.initialInputFailure.message}</p>}
        {failure && <p role="alert">{failure.message}{failure.exitUnconfirmed && ' 尚未确认进程树退出，仍保留占用。'}</p>}
        {snapshot?.inputFailure && <p role="alert">{snapshot.inputFailure.message}</p>}
        {focusError && <p role="alert">{focusError}</p>}
        {historyError && <p role="alert">{historyError}</p>}
        <NativeConfirmationQueue chat={chat} confirmations={snapshot?.confirmations?.filter(item => item.replaySafe === true)} active={canConfirm} />
        </div>
        <TranscriptViewport chatId={chat.chatId} transcript={transcript} snapshot={transcriptSnapshot} active={isSelected} />
        <Composer chat={chat} conversationId={focusedConversationId} unavailable={unavailable}
          focusPending={focusPending} />
      </section>
    })}
  </div>
}
