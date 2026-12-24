import { Fragment, useEffect, useRef, useState } from 'react'
import { NierButton } from '../app/NierButton'
import { HistoryPagination, HistoryToolbar } from './HistoryToolbar'
import { ConsoleTranscriptRows, ToolToggle } from './ConsoleAgentWorkspace'
import { ScriptPreviews } from './ScriptOutput'
import { fetchConsoleHistory, fetchConsoleTranscript, resumeConsoleAgent, type ConsoleAgent,
  type AgentResult, type ConsoleHistoryItem, type ConsoleHistoryPage, type ConsoleHistoryTranscript } from '../controllers/agentController'

const STATUS: Record<ConsoleHistoryItem['status'], string> = {
  released: '已释放', ready: '已打开', starting: '启动中', aborting: '中止中',
  releasing: '释放中', 'release-unconfirmed': '释放未确认', failed: '运行失败', occupied: '运行存储已占用',
}

const twoDigits = (value: number) => String(value).padStart(2, '0')

function RecordedAt({ at }: { at: number }) {
  const date = new Date(at)
  const day = `${date.getFullYear()}-${twoDigits(date.getMonth() + 1)}-${twoDigits(date.getDate())}`
  const time = `${twoDigits(date.getHours())}:${twoDigits(date.getMinutes())}`
  return <time dateTime={date.toISOString()}>{day} {time}</time>
}

export function ConsoleAgentHistory({ active, onResume }: { active: boolean; onResume: (agent: ConsoleAgent) => void }) {
  const panel = useRef<HTMLElement>(null)
  const [query, setQuery] = useState('')
  const [composing, setComposing] = useState(false)
  const [selection, setSelection] = useState({ page: 1, q: '' })
  const [result, setResult] = useState<AgentResult<ConsoleHistoryPage>>()
  const keyword = query.trim()
  const waiting = composing || keyword !== selection.q
  const list = result?.kind === 'ok' ? result.value : undefined
  const pagination = list && list.totalPages > 1 && !waiting ? {
    panel, page: list.page, totalPages: list.totalPages, total: list.total,
    navigate: (page: number) => navigate(page, selection.q),
  } : undefined
  const [selectedId, setSelectedId] = useState<string>()
  const [showTools, setShowTools] = useState(false)
  const [detailResult, setDetailResult] = useState<{ agentId: string; value?: ConsoleHistoryTranscript; error?: string }>()
  const detail = detailResult?.agentId === selectedId ? detailResult?.value : undefined
  const detailError = detailResult?.agentId === selectedId ? detailResult?.error : undefined
  const [operations, setOperations] = useState<Record<string, { pending?: boolean; error?: string }>>({})

  function navigate(page: number, q: string) {
    setResult(undefined)
    setSelection({ page, q })
  }

  useEffect(() => {
    if (!active || composing || keyword === selection.q) return
    const timer = window.setTimeout(() => navigate(1, keyword), 300)
    return () => window.clearTimeout(timer)
  }, [active, composing, keyword, selection.q])

  useEffect(() => {
    if (!active) {
      setComposing(false)
      setResult(undefined)
      return
    }
    if (waiting || result) return
    const controller = new AbortController()
    void fetchConsoleHistory(selection, controller.signal).then(response => {
      if (!controller.signal.aborted) setResult(response)
    })
    return () => controller.abort()
  }, [active, waiting, selection, result])

  useEffect(() => {
    setShowTools(false)
    if (!active || !selectedId) return
    let current = true
    void fetchConsoleTranscript(selectedId).then(result => {
      if (!current) return
      setDetailResult(result.kind === 'ok' ? { agentId: selectedId, value: result.value }
        : { agentId: selectedId, error: result.kind === 'rejected' ? result.message : '无法读取此 Agent 的历史正文。' })
    })
    return () => { current = false }
  }, [active, selectedId])

  async function resume(item: ConsoleHistoryItem) {
    setOperations(current => ({ ...current, [item.agentId]: { pending: true } }))
    const result = await resumeConsoleAgent(item.agentId)
    const error = result.kind === 'rejected' ? result.message : result.kind === 'unreachable' ? '未确认 Resume；未自动重试。' : undefined
    setOperations(current => ({ ...current, [item.agentId]: { error } }))
    if (result.kind === 'ok') onResume(result.value)
  }

  return <section ref={panel} tabIndex={-1} id="console-history" className="history-panel" aria-label="Console 历史">
    {active && <>
      <HistoryToolbar
        search={{
          label: '查找历史', placeholder: 'Agent 名称', value: query, onChange: setQuery,
          onCompositionStart: () => setComposing(true),
          onCompositionEnd: value => { setQuery(value); setComposing(false) },
        }}
        count={list && list.totalPages === 1 && list.total > 0 ? `${selection.q ? '匹配 ' : ''}${list.total} 条 Agent` : undefined}
        pagination={pagination}
      />
      {!result && <p role="status">正在读取历史目录…</p>}
      {result && result.kind !== 'ok' && <p role="alert">{result.kind === 'rejected' ? result.message : '无法读取 Console 历史目录。'}</p>}
      {list && <>
        {list.agents.length === 0 ? <p role="status">{selection.q ? '没有匹配的历史。试试其他名称。' : '暂无 Console 历史。'}</p> :
          <table className="history-table history-table--console" aria-label="历史 Agent">
            <thead><tr>
              <th scope="col">名称</th><th scope="col">首次收录时间</th><th scope="col">Dock</th>
              <th scope="col">状态</th><th scope="col">操作</th>
            </tr></thead>
            <tbody>{list.agents.map(item => {
              const selected = selectedId === item.agentId
              const detailId = `console-history-detail-${item.agentId}`
              return <Fragment key={item.agentId}>
                <tr className="console-history-row" data-selected={selected}>
                  <td className="history-name"><div className="console-history-identity">
                    <button type="button" id={`console-history-name-${item.agentId}`} className="console-history-open"
                      aria-expanded={selected} aria-controls={selected ? detailId : undefined}
                      onClick={() => setSelectedId(selected ? undefined : item.agentId)}>
                      <span aria-hidden="true">{selected ? '−' : '+'}</span><span>{item.name}</span>
                    </button>
                    <details className="history-disclosure">
                      <summary>标识信息</summary>
                      <dl><dt>Agent ID</dt><dd><code>{item.agentId}</code></dd>
                        <dt>Conversation ID</dt><dd>{item.conversationId}</dd></dl>
                    </details>
                  </div></td>
                  <td data-label="首次收录时间"><RecordedAt at={item.firstRecordedAt} /></td>
                  <td className="console-history-dock" data-label="Dock">{item.dockId}</td>
                  <td className="console-history-status" data-label="状态"><span data-status={item.status}>{STATUS[item.status]}</span></td>
                  <td className="console-history-action">
                    <NierButton className="history-resume" aria-label={`Resume ${item.name}`}
                      disabled={operations[item.agentId]?.pending} onClick={() => void resume(item)}>
                      {operations[item.agentId]?.pending ? '恢复中…' : 'Resume'}
                    </NierButton>
                  </td>
                </tr>
                {operations[item.agentId]?.error && <tr className="console-history-feedback"><td colSpan={5}><p role="alert">{operations[item.agentId].error}</p></td></tr>}
                {selected && <tr className="console-history-detail"><td colSpan={5}>
                  <article id={detailId} aria-label={`${item.name} 的历史正文`}>
                    <div className="console-history-detail-heading">
                      <h3>历史正文</h3>
                      {!!detail?.tools?.length && <ToolToggle visible={showTools} onChange={setShowTools} />}
                      <NierButton onClick={() => {
                        setSelectedId(undefined)
                        document.getElementById(`console-history-name-${item.agentId}`)?.focus()
                      }}>收起正文</NierButton>
                    </div>
                    {detailError && <p role="alert">{detailError}</p>}
                    {!detailError && !detail && <p role="status">正在读取历史正文…</p>}
                    {detail && <>
                      <p>{STATUS[detail.status]} · 只读历史</p>
                      {detail.messages.length === 0 && !(showTools && detail.tools?.length) && <p>此 Agent 暂无历史正文。</p>}
                      <ol className="console-transcript" role="list" aria-label="历史对话正文">
                        <ScriptPreviews agentId={item.agentId} tools={showTools ? detail.tools : undefined} active={active} historical>
                          <ConsoleTranscriptRows transcript={detail} showTools={showTools} historical />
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
