import { Fragment, useEffect, useRef, useState } from 'react'
import { NierButton } from '../app/NierButton'
import { HistoryPagination, HistoryToolbar } from './HistoryToolbar'
import { OrchestrateTranscriptRows, ToolToggle } from './OrchestrateChatWorkspace'
import { ScriptPreviews } from './ScriptOutput'
import { fetchOrchestrateHistory, fetchOrchestrateTranscript, resumeOrchestrateChat, type OrchestrateChat,
  type OrchestrateHistoryItem, type OrchestrateHistoryTranscript } from '../controllers/chatController'

const PAGE_SIZE = 50
const STATUS: Record<OrchestrateHistoryItem['status'], string> = {
  released: '已释放', ready: '已打开', starting: '启动中', aborting: '中止中',
  releasing: '释放中', 'release-unconfirmed': '释放未确认', failed: '运行失败', occupied: '运行存储已占用',
}

export function OrchestrateChatHistory({ active, onResume }: { active: boolean; onResume: (chat: OrchestrateChat) => void }) {
  const panel = useRef<HTMLElement>(null)
  const [list, setList] = useState<OrchestrateHistoryItem[] | null>(null)
  const [listError, setListError] = useState<string>()
  const [selectedId, setSelectedId] = useState<string>()
  const [showTools, setShowTools] = useState(false)
  const [query, setQuery] = useState('')
  const [page, setPage] = useState(1)
  const search = query.trim().toLocaleLowerCase()
  const visible = (search ? list?.filter(item => item.name.toLocaleLowerCase().includes(search) ||
    item.zoneId.toLocaleLowerCase().includes(search) || item.chatId.toLocaleLowerCase().includes(search)) : list) ?? []
  const totalPages = Math.ceil(visible.length / PAGE_SIZE)
  const currentPage = Math.min(page, totalPages)
  const pagination = totalPages > 1 ? { panel, page: currentPage, totalPages, total: visible.length, navigate: setPage } : undefined
  const rows = totalPages > 1 ? visible.slice((currentPage - 1) * PAGE_SIZE, currentPage * PAGE_SIZE) : visible
  const [detailResult, setDetailResult] = useState<{ chatId: string; value?: OrchestrateHistoryTranscript; error?: string }>()
  const detail = detailResult?.chatId === selectedId ? detailResult?.value : undefined
  const detailError = detailResult?.chatId === selectedId ? detailResult?.error : undefined
  const [operations, setOperations] = useState<Record<string, { pending?: boolean; error?: string }>>({})

  useEffect(() => {
    if (!active) return
    let current = true
    void fetchOrchestrateHistory().then(result => {
      if (!current) return
      if (result.kind === 'ok') setList(result.value.chats)
      setListError(result.kind === 'rejected' ? result.message : result.kind === 'unreachable' ? '无法读取 Orchestrate 历史目录。' : undefined)
    })
    return () => { current = false }
  }, [active])

  useEffect(() => {
    setShowTools(false)
    if (!active || !selectedId) return
    let current = true
    void fetchOrchestrateTranscript(selectedId).then(result => {
      if (!current) return
      setDetailResult(result.kind === 'ok' ? { chatId: selectedId, value: result.value }
        : { chatId: selectedId, error: result.kind === 'rejected' ? result.message : '无法读取此 Chat 的历史正文。' })
    })
    return () => { current = false }
  }, [active, selectedId])

  async function resume(item: OrchestrateHistoryItem) {
    setOperations(current => ({ ...current, [item.chatId]: { pending: true } }))
    const result = await resumeOrchestrateChat(item.chatId)
    const error = result.kind === 'rejected' ? result.message : result.kind === 'unreachable' ? '未确认 Resume；未自动重试。' : undefined
    setOperations(current => ({ ...current, [item.chatId]: { error } }))
    if (result.kind === 'ok') onResume(result.value)
  }

  return <section ref={panel} tabIndex={-1} id="orchestrate-history" className="history-panel" aria-label="Orchestrate 历史">
    {active && <>
      {listError && <p role="alert">{listError}</p>}
      {!list && !listError && <p role="status">正在读取历史目录…</p>}
      {list?.length === 0 && <p>暂无 Orchestrate 历史。</p>}
      {list && list.length > 0 && <>
        <HistoryToolbar
          search={{ label: '查找历史', placeholder: '名称、zone 或 ID', value: query, onChange: value => {
            setQuery(value)
            setPage(1)
          } }}
          count={search ? `${visible.length} / ${list.length} 条 Chat` : totalPages <= 1 ? `${list.length} 条 Chat` : undefined}
          pagination={pagination}
        />
        {visible.length === 0 ? <p>没有匹配的历史。试试其他名称、zone 或 Chat ID。</p> :
          <table className="history-table history-table--orchestrate" aria-label="历史 Chat">
            <thead><tr><th scope="col">名称</th><th scope="col">zone</th><th scope="col">状态</th><th scope="col">操作</th></tr></thead>
            <tbody>{rows.map(item => {
              const selected = selectedId === item.chatId
              const detailId = `orchestrate-history-detail-${item.chatId}`
              return <Fragment key={item.chatId}>
                <tr className="orchestrate-history-row" data-selected={selected}>
                  <td className="history-name"><div className="orchestrate-history-identity">
                    <button type="button" id={`orchestrate-history-name-${item.chatId}`} className="orchestrate-history-open"
                      aria-expanded={selected} aria-controls={selected ? detailId : undefined}
                      onClick={() => setSelectedId(selected ? undefined : item.chatId)}>
                      <span aria-hidden="true">{selected ? '−' : '+'}</span><span>{item.name}</span>
                    </button>
                    <details className="history-disclosure">
                      <summary>标识信息</summary>
                      <dl><dt>Chat ID</dt><dd><code>{item.chatId}</code></dd>
                        <dt>Conversation ID</dt><dd>{item.conversationId}</dd></dl>
                    </details>
                  </div></td>
                  <td className="orchestrate-history-zone" data-label="zone">{item.zoneId}</td>
                  <td className="orchestrate-history-status" data-label="状态"><span data-status={item.status}>{STATUS[item.status]}</span></td>
                  <td className="orchestrate-history-action">
                    <NierButton className="history-resume" aria-label={`Resume ${item.name}`}
                      disabled={operations[item.chatId]?.pending} onClick={() => void resume(item)}>
                      {operations[item.chatId]?.pending ? '恢复中…' : 'Resume'}
                    </NierButton>
                  </td>
                </tr>
                {operations[item.chatId]?.error && <tr className="orchestrate-history-feedback"><td colSpan={4}><p role="alert">{operations[item.chatId].error}</p></td></tr>}
                {selected && <tr className="orchestrate-history-detail"><td colSpan={4}>
                  <article id={detailId} aria-label={`${item.name} 的历史正文`}>
                    <div className="orchestrate-history-detail-heading">
                      <h3>历史正文</h3>
                      {!!detail?.tools?.length && <ToolToggle visible={showTools} onChange={setShowTools} />}
                      <NierButton onClick={() => {
                        setSelectedId(undefined)
                        document.getElementById(`orchestrate-history-name-${item.chatId}`)?.focus()
                      }}>收起正文</NierButton>
                    </div>
                    {detailError && <p role="alert">{detailError}</p>}
                    {!detailError && !detail && <p role="status">正在读取历史正文…</p>}
                    {detail && <>
                      <p>{STATUS[detail.status]} · 只读历史</p>
                      {detail.messages.length === 0 && !(showTools && detail.tools?.length) && <p>此 Chat 暂无历史正文。</p>}
                      <ol className="orchestrate-transcript" role="list" aria-label="历史对话正文">
                        <ScriptPreviews chatId={item.chatId} tools={showTools ? detail.tools : undefined} active={active} historical>
                          <OrchestrateTranscriptRows transcript={detail} showTools={showTools} historical />
                        </ScriptPreviews>
                      </ol>
                    </>}
                  </article>
                </td></tr>}
              </Fragment>
            })}</tbody>
          </table>}
        {pagination && <HistoryPagination {...pagination} position="bottom" />}
      </>}
    </>}
  </section>
}
