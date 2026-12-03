import { useEffect, useState } from 'react'
import { observeDurableChats, sendDurableInput, type DurableChat, type DurableSnapshot } from '../controllers/chatController'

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

function tabFeedback(snapshot: DurableSnapshot | undefined, launch: DurableChat) {
  if (snapshot?.status === 'failed') return { kind: 'failure', text: '失败' }
  if (snapshot?.working) return { kind: 'working', text: '处理中' }
  if (snapshot?.inputFailure) return { kind: 'failure', text: '失败' }
  if (snapshot?.inputCompleted) return { kind: 'completed', text: '已完成' }
  if (launch.initialInputFailure) return { kind: 'failure', text: '失败' }
  return null
}

export function DurableChatWorkspace({ chats, selectedId, onSelect }: {
  chats: DurableChat[]
  selectedId: string | null
  onSelect: (id: string) => void
}) {
  const [snapshots, setSnapshots] = useState<Record<string, DurableSnapshot>>({})
  // The feed observes every open run and is independent of selection.
  useEffect(() => {
    if (chats.length === 0) return
    return observeDurableChats(chats, (runId, snapshot) => {
      setSnapshots(current => ({ ...current, [runId]: snapshot }))
    })
  }, [chats])
  if (chats.length === 0) return <p>尚无打开的 pi-durable Chat。</p>
  return <>
    <div className="durable-chat-tabs" role="tablist" aria-label="pi-durable Chats">
      {chats.map(chat => {
        const feedback = tabFeedback(snapshots[chat.runId], chat)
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
      return <section key={chat.runId} role="tabpanel" id={'durable-chat-' + chat.chatId}
        aria-labelledby={'durable-tab-' + chat.chatId} hidden={selectedId !== chat.chatId}>
        <h2>{chat.name}</h2>
        {chat.initialInputFailure && <p role="alert">{chat.initialInputFailure.message}</p>}
        {snapshot?.failure && <p role="alert">{snapshot.failure.message}</p>}
        {snapshot?.inputFailure && <p role="alert">{snapshot.inputFailure.message}</p>}
        <ol className="durable-transcript" aria-label="对话正文">
          {snapshot?.messages.map(message => <li key={message.entryId}>
            <span>{message.role === 'user' ? '用户' : '助手'}</span><p>{message.text}</p>
          </li>)}
          {snapshot?.streamingText && <li><span>助手（生成中）</span><p>{snapshot.streamingText}</p></li>}
        </ol>
        <Composer chat={chat} unavailable={snapshot?.status === 'failed'} />
      </section>
    })}
  </>
}
