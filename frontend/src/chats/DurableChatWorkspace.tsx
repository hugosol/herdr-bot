import { useEffect, useState } from 'react'
import { observeDurableChats, operateDurableChat, sendDurableInput, type DurableChat, type DurableSnapshot, type DurableTranscript } from '../controllers/chatController'

type ToolSummary = NonNullable<DurableSnapshot['tools']>[number]
const COMMAND_SUMMARY_LIMIT = 120

function commandSummary(command: string) {
  const line = command.replace(/[\r\n\u2028\u2029]+[ \t]*/g, ' ')
  if (line.length <= COMMAND_SUMMARY_LIMIT) return line
  let prefixEnd = 0
  let characters = 0
  for (const character of line) {
    characters++
    if (characters > COMMAND_SUMMARY_LIMIT) return line.slice(0, prefixEnd) + '…'
    if (characters < COMMAND_SUMMARY_LIMIT) prefixEnd += character.length
  }
  return line
}

function toolRow(tool: ToolSummary, historical: boolean) {
  const argument = tool.name === 'bash' ? commandSummary(tool.command ?? '') : tool.path
  const result = tool.status !== 'done' ? null
    : tool.isError === true ? '错误' : tool.isError === undefined ? '结果未确认' : null
  return <li className="durable-tool" key={`tool:${tool.conversationId}:${tool.entryId}:${tool.callId}`}>
    <span>{tool.name}</span>
    <code>{argument}</code>
    {tool.name === 'read' && tool.offset !== undefined && <small>offset={tool.offset}</small>}
    {tool.name === 'read' && tool.limit !== undefined && <small>limit={tool.limit}</small>}
    {tool.name === 'bash' && tool.timeout !== undefined && <small>timeout={tool.timeout}s</small>}
    <span>{historical ? '历史状态：' + tool.status : tool.status}</span>
    {result && <span className="durable-tool-result">{result}</span>}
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
    rows.push(<li key={message.entryId}>
      <span>{message.role === 'user' ? '用户' : '助手'}</span><p>{message.text}</p>
    </li>)
  }
  while (tool) {
    rows.push(toolRow(tool, historical))
    tool = tools?.[++toolIndex]
  }
  return rows
}

function Composer({ chat, unavailable }: { chat: DurableChat; unavailable: boolean }) {
  const [draft, setDraft] = useState('')
  const [submitting, setSubmitting] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const disabled = submitting || unavailable
  const inputId = 'durable-input-' + chat.chatId

  async function submit() {
    setSubmitting(true)
    setError(null)
    // Random request identity is scoped to this dispatch. The same run's
    // composer owns its receipt, even after another Chat becomes selected.
    const requestId = Array.from(crypto.getRandomValues(new Uint8Array(16)), byte => byte.toString(16).padStart(2, '0')).join('')
    const result = await sendDurableInput(chat, requestId, draft)
    setSubmitting(false)
    if (result.kind === 'ok') setDraft('')
    else setError(result.kind === 'rejected' ? result.message : '未确认输入是否提交；不自动重发。')
  }

  return <form className="durable-composer" onSubmit={event => {
    event.preventDefault()
    if (!disabled && draft.trim() !== '') void submit()
  }}>
    <label htmlFor={inputId}>消息</label>
    <textarea className="zone-form__input" id={inputId} rows={3} value={draft} disabled={disabled}
      onChange={event => setDraft(event.target.value)} />
    <button type="submit" className="zone-register" disabled={disabled || draft.trim() === ''}>
      {submitting ? '提交中…' : '发送'}
    </button>
    {error && <p className="zone-feedback" role="alert">{error}</p>}
  </form>
}

type Operation = { pending?: boolean; error?: string }
type Operations = Partial<Record<'abort' | 'release', Operation>>

function tabFeedback(snapshot: DurableSnapshot | undefined, launch: DurableChat, operations?: Operations) {
  if (operations?.release?.error || snapshot?.releaseFailure) return { kind: 'failure', text: '释放未确认' }
  if (operations?.release?.pending || snapshot?.status === 'releasing') return { kind: 'working', text: '释放中' }
  if (snapshot?.abortCompleted) return { kind: 'completed', text: '已中止' }
  if (operations?.abort?.error || snapshot?.abortFailure) return { kind: 'failure', text: '中止未确认' }
  if (operations?.abort?.pending || (snapshot?.status ?? launch.status) === 'aborting') return { kind: 'working', text: '中止中' }
  if ((snapshot?.status ?? launch.status) === 'failed') return { kind: 'failure', text: '失败' }
  if (snapshot?.working) return { kind: 'working', text: '处理中' }
  if (snapshot?.inputFailure) return { kind: 'failure', text: '失败' }
  if (snapshot?.inputCompleted) return { kind: 'completed', text: '已完成' }
  if (launch.initialInputFailure) return { kind: 'failure', text: '失败' }
  return null
}

export function DurableChatWorkspace({ chats, selectedId, onSelect, onReleased }: {
  chats: DurableChat[]
  selectedId: string | null
  onSelect: (id: string) => void
  onReleased: (chatId: string, runId: string) => void
}) {
  const [snapshots, setSnapshots] = useState<Record<string, DurableSnapshot>>({})
  const [operations, setOperations] = useState<Record<string, Operations>>({})

  function forget(chatId: string, runId: string) {
    setSnapshots(({ [runId]: _, ...current }) => current)
    setOperations(({ [runId]: _, ...current }) => current)
    onReleased(chatId, runId)
  }

  async function operate(chat: DurableChat, kind: 'abort' | 'release') {
    setOperations(current => ({ ...current, [chat.runId]: { ...current[chat.runId], [kind]: { pending: true } } }))
    const result = await operateDurableChat(chat, kind)
    if (result.kind === 'ok' && kind === 'release') {
      forget(chat.chatId, chat.runId)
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
    return observeDurableChats(chats, (runId, snapshot) => {
      if (snapshot.status === 'released') {
        const chat = chats.find(item => item.runId === runId)
        if (chat) forget(chat.chatId, runId)
        return
      }
      setSnapshots(current => ({ ...current, [runId]: snapshot }))
    })
  }, [chats, onReleased])
  if (chats.length === 0) return <p>尚无打开的 pi-durable Chat。</p>
  return <>
    <div className="durable-chat-tabs" role="tablist" aria-label="pi-durable Chats">
      {chats.map(chat => {
        const feedback = tabFeedback(snapshots[chat.runId], chat, operations[chat.runId])
        const statusId = 'durable-status-' + chat.chatId
        return <button key={chat.chatId} type="button" role="tab"
          className="zone-dialog__cancel" id={'durable-tab-' + chat.chatId}
          aria-label={chat.name} aria-describedby={feedback ? statusId : undefined}
          aria-selected={selectedId === chat.chatId} aria-controls={'durable-chat-' + chat.chatId}
          onClick={() => onSelect(chat.chatId)}>
          {chat.name}
          {feedback && <span id={statusId} className="durable-tab-status" data-kind={feedback.kind}>{feedback.text}</span>}
        </button>
      })}
    </div>
    {chats.map(chat => {
      const snapshot = snapshots[chat.runId]
      const operation = operations[chat.runId]
      const aborting = operation?.abort?.pending || snapshot?.status === 'aborting'
      const releasing = operation?.release?.pending || snapshot?.status === 'releasing'
      const releaseError = operation?.release?.error ?? snapshot?.releaseFailure?.message
      const abortError = snapshot?.abortCompleted ? undefined : operation?.abort?.error ?? snapshot?.abortFailure?.message
      const unavailable = Boolean(aborting || releasing || releaseError || (snapshot?.status ?? chat.status) !== 'ready')
      const failure = snapshot?.failure ?? chat.failure
      return <section key={chat.runId} role="tabpanel" id={'durable-chat-' + chat.chatId}
        aria-labelledby={'durable-tab-' + chat.chatId} hidden={selectedId !== chat.chatId}>
        <h2>{chat.name}</h2>
        <div className="durable-chat-actions">
          <button type="button" className="zone-dialog__cancel" disabled={unavailable} onClick={() => void operate(chat, 'abort')}>中止</button>
          <button type="button" className="zone-dialog__cancel" disabled={releasing} onClick={() => void operate(chat, 'release')}>释放会话</button>
        </div>
        {releaseError && <p role="alert">{releaseError}</p>}
        {abortError && <p role="alert">{abortError}</p>}
        {chat.initialInputFailure && <p role="alert">{chat.initialInputFailure.message}</p>}
        {failure && <p role="alert">{failure.message}{failure.exitUnconfirmed && ' 尚未确认进程树退出，仍保留占用。'}</p>}
        {snapshot?.inputFailure && <p role="alert">{snapshot.inputFailure.message}</p>}
        <ol className="durable-transcript" aria-label="对话正文">
          {snapshot && <DurableTranscriptRows transcript={snapshot} />}
          {snapshot?.streamingText && <li><span>助手（生成中）</span><p>{snapshot.streamingText}</p></li>}
        </ol>
        <Composer chat={chat} unavailable={unavailable} />
      </section>
    })}
  </>
}
