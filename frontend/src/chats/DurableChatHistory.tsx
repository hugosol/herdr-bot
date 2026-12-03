import { useEffect, useState } from 'react'
import { DurableTranscriptRows } from './DurableChatWorkspace'
import { fetchDurableHistory, fetchDurableTranscript, resumeDurableChat, type DurableChat,
  type DurableHistoryItem, type DurableHistoryTranscript } from '../controllers/chatController'

const STATUS: Record<DurableHistoryItem['status'], string> = {
  released: '已释放', ready: '已打开', starting: '启动中', aborting: '中止中',
  releasing: '释放中', 'release-unconfirmed': '释放未确认', failed: '运行失败', occupied: '运行存储已占用',
}

export function DurableChatHistory({ active, onResume }: { active: boolean; onResume: (chat: DurableChat) => void }) {
  const [list, setList] = useState<DurableHistoryItem[] | null>(null)
  const [listError, setListError] = useState<string>()
  const [selectedId, setSelectedId] = useState<string>()
  const [detailResult, setDetailResult] = useState<{ chatId: string; value?: DurableHistoryTranscript; error?: string }>()
  const detail = detailResult?.chatId === selectedId ? detailResult?.value : undefined
  const detailError = detailResult?.chatId === selectedId ? detailResult?.error : undefined
  const [operations, setOperations] = useState<Record<string, { pending?: boolean; error?: string }>>({})

  useEffect(() => {
    if (!active) return
    let current = true
    void fetchDurableHistory().then(result => {
      if (!current) return
      if (result.kind === 'ok') setList(result.value.chats)
      setListError(result.kind === 'rejected' ? result.message : result.kind === 'unreachable' ? '无法读取 pi-durable 历史目录。' : undefined)
    })
    return () => { current = false }
  }, [active])

  useEffect(() => {
    if (!active || !selectedId) return
    let current = true
    void fetchDurableTranscript(selectedId).then(result => {
      if (!current) return
      setDetailResult(result.kind === 'ok' ? { chatId: selectedId, value: result.value }
        : { chatId: selectedId, error: result.kind === 'rejected' ? result.message : '无法读取此 Chat 的历史正文。' })
    })
    return () => { current = false }
  }, [active, selectedId])

  async function resume(item: DurableHistoryItem) {
    setOperations(current => ({ ...current, [item.chatId]: { pending: true } }))
    const result = await resumeDurableChat(item.chatId)
    const error = result.kind === 'rejected' ? result.message : result.kind === 'unreachable' ? '未确认 Resume；未自动重试。' : undefined
    setOperations(current => ({ ...current, [item.chatId]: { error } }))
    if (result.kind === 'ok') onResume(result.value)
  }

  return <section id="durable-history" aria-label="pi-durable 历史">
    {active && <>
      <h2>pi-durable 历史</h2>
      {listError && <p role="alert">{listError}</p>}
      {!list && !listError && <p role="status">正在读取历史目录…</p>}
      {list?.length === 0 && <p>暂无 pi-durable 历史。</p>}
      {list && list.length > 0 && <ul className="durable-transcript" aria-label="历史 Chat">
        {list.map(item => <li key={item.chatId}>
          <div className="durable-chat-actions">
            <button type="button" className="zone-dialog__cancel" aria-pressed={selectedId === item.chatId}
              onClick={() => setSelectedId(item.chatId)}>{item.name}</button>
            <span>{STATUS[item.status]}</span>
            <button type="button" className="zone-dialog__cancel" aria-label={`Resume ${item.name}`}
              disabled={operations[item.chatId]?.pending} onClick={() => void resume(item)}>
              {operations[item.chatId]?.pending ? '恢复中…' : 'Resume'}
            </button>
          </div>
          {operations[item.chatId]?.error && <p role="alert">{operations[item.chatId].error}</p>}
        </li>)}
      </ul>}
      {detailError && <p role="alert">{detailError}</p>}
      {selectedId && !detailError && !detail && <p role="status">正在读取历史正文…</p>}
      {detail && <article aria-label={`${detail.name} 的历史正文`}>
        <h3>{detail.name}</h3>
        <p>{STATUS[detail.status]} · 只读历史</p>
        <ol className="durable-transcript" aria-label="历史对话正文">
          <DurableTranscriptRows transcript={detail} historical />
        </ol>
      </article>}
    </>}
  </section>
}
