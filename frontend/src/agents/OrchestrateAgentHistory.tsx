import { Fragment, useEffect, useRef, useState } from 'react'
import { NierButton } from '../app/NierButton'
import { HistoryPagination, HistoryToolbar } from './HistoryToolbar'
import { OrchestrateTranscriptRows, ToolToggle } from './OrchestrateAgentWorkspace'
import { ScriptPreviews } from './ScriptOutput'
import { fetchOrchestrateHistory, fetchOrchestrateTranscript, resumeOrchestrateAgent, type OrchestrateAgent,
  type AgentResult, type OrchestrateHistoryItem, type OrchestrateHistoryPage, type OrchestrateHistoryTranscript } from '../controllers/agentController'

const STATUS: Record<OrchestrateHistoryItem['status'], string> = {
  released: '已释放', ready: '已打开', starting: '启动中', aborting: '中止中',
  releasing: '释放中', 'release-unconfirmed': '释放未确认', failed: '运行失败', occupied: '运行存储已占用',
}

export function OrchestrateAgentHistory({ active, onResume }: { active: boolean; onResume: (agent: OrchestrateAgent) => void }) {
  const panel = useRef<HTMLElement>(null)
  const [query, setQuery] = useState('')
  const [composing, setComposing] = useState(false)
  const [selection, setSelection] = useState({ page: 1, q: '' })
  const [result, setResult] = useState<AgentResult<OrchestrateHistoryPage>>()
  const keyword = query.trim()
  const waiting = composing || keyword !== selection.q
  const list = result?.kind === 'ok' ? result.value : undefined
  const pagination = list && list.totalPages > 1 && !waiting ? {
    panel, page: list.page, totalPages: list.totalPages, total: list.total,
    navigate: (page: number) => navigate(page, selection.q),
  } : undefined
  const [selectedId, setSelectedId] = useState<string>()
  const [showTools, setShowTools] = useState(false)
  const [detailResult, setDetailResult] = useState<{ agentId: string; value?: OrchestrateHistoryTranscript; error?: string }>()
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
    void fetchOrchestrateHistory(selection, controller.signal).then(response => {
      if (!controller.signal.aborted) setResult(response)
    })
    return () => controller.abort()
  }, [active, waiting, selection, result])

  useEffect(() => {
    setShowTools(false)
    if (!active || !selectedId) return
    let current = true
    void fetchOrchestrateTranscript(selectedId).then(result => {
      if (!current) return
      setDetailResult(result.kind === 'ok' ? { agentId: selectedId, value: result.value }
        : { agentId: selectedId, error: result.kind === 'rejected' ? result.message : '无法读取此 Agent 的历史正文。' })
    })
    return () => { current = false }
  }, [active, selectedId])

  async function resume(item: OrchestrateHistoryItem) {
    setOperations(current => ({ ...current, [item.agentId]: { pending: true } }))
    const result = await resumeOrchestrateAgent(item.agentId)
    const error = result.kind === 'rejected' ? result.message : result.kind === 'unreachable' ? '未确认 Resume；未自动重试。' : undefined
    setOperations(current => ({ ...current, [item.agentId]: { error } }))
    if (result.kind === 'ok') onResume(result.value)
  }

  return <section ref={panel} tabIndex={-1} id="orchestrate-history" className="history-panel" aria-label="Orchestrate 历史">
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
      {result && result.kind !== 'ok' && <p role="alert">{result.kind === 'rejected' ? result.message : '无法读取 Orchestrate 历史目录。'}</p>}
      {list && <>
        {list.agents.length === 0 ? <p role="status">{selection.q ? '没有匹配的历史。试试其他名称。' : '暂无 Orchestrate 历史。'}</p> :
          <table className="history-table history-table--orchestrate" aria-label="历史 Agent">
            <thead><tr><th scope="col">名称</th><th scope="col">Dock</th><th scope="col">状态</th><th scope="col">操作</th></tr></thead>
            <tbody>{list.agents.map(item => {
              const selected = selectedId === item.agentId
              const detailId = `orchestrate-history-detail-${item.agentId}`
              return <Fragment key={item.agentId}>
                <tr className="orchestrate-history-row" data-selected={selected}>
                  <td className="history-name"><div className="orchestrate-history-identity">
                    <button type="button" id={`orchestrate-history-name-${item.agentId}`} className="orchestrate-history-open"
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
                  <td className="orchestrate-history-dock" data-label="Dock">{item.dockId}</td>
                  <td className="orchestrate-history-status" data-label="状态"><span data-status={item.status}>{STATUS[item.status]}</span></td>
                  <td className="orchestrate-history-action">
                    <NierButton className="history-resume" aria-label={`Resume ${item.name}`}
                      disabled={operations[item.agentId]?.pending} onClick={() => void resume(item)}>
                      {operations[item.agentId]?.pending ? '恢复中…' : 'Resume'}
                    </NierButton>
                  </td>
                </tr>
                {operations[item.agentId]?.error && <tr className="orchestrate-history-feedback"><td colSpan={4}><p role="alert">{operations[item.agentId].error}</p></td></tr>}
                {selected && <tr className="orchestrate-history-detail"><td colSpan={4}>
                  <article id={detailId} aria-label={`${item.name} 的历史正文`}>
                    <div className="orchestrate-history-detail-heading">
                      <h3>历史正文</h3>
                      {!!detail?.tools?.length && <ToolToggle visible={showTools} onChange={setShowTools} />}
                      <NierButton onClick={() => {
                        setSelectedId(undefined)
                        document.getElementById(`orchestrate-history-name-${item.agentId}`)?.focus()
                      }}>收起正文</NierButton>
                    </div>
                    {detailError && <p role="alert">{detailError}</p>}
                    {!detailError && !detail && <p role="status">正在读取历史正文…</p>}
                    {detail && <>
                      <p>{STATUS[detail.status]} · 只读历史</p>
                      {detail.messages.length === 0 && !(showTools && detail.tools?.length) && <p>此 Agent 暂无历史正文。</p>}
                      <ol className="orchestrate-transcript" role="list" aria-label="历史对话正文">
                        <ScriptPreviews agentId={item.agentId} tools={showTools ? detail.tools : undefined} active={active} historical>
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
