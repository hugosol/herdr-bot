import { useEffect, useRef, useState } from 'react'
import { NierButton } from '../app/NierButton'
import { HistoryPagination, HistoryToolbar } from './HistoryToolbar'
import { fetchConsoleHistory, resumeConsoleAgent, type ConsoleAgent, type AgentResult,
  type ConsoleHistoryItem, type ConsoleHistoryPage, type ConsoleHistoryQuery } from '../controllers/agentController'
import './console-history.css'

const PURPOSE = { chief: 'Chief', manager: 'Map', normal: 'Chat' } as const
const filters = [undefined, 'chief', 'manager', 'normal'] as const
const STATUS = {
  ready: '已打开', starting: '启动中', aborting: '中止中', releasing: '释放中',
  'release-unconfirmed': '释放未确认', failed: '运行失败', occupied: '运行存储已占用',
}

const clock = new Intl.DateTimeFormat('zh-CN', { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' })

function groupByDay(agents: ConsoleHistoryItem[]) {
  const today = new Date()
  const yesterday = new Date(today)
  yesterday.setDate(today.getDate() - 1)
  const groups: { day: string; label: string; date: string; rows: { item: ConsoleHistoryItem; at: Date }[] }[] = []
  for (const item of agents) {
    const at = new Date(item.firstRecordedAt)
    const day = at.toDateString()
    let group = groups.at(-1)
    if (group?.day !== day) {
      const label = day === today.toDateString() ? '今天' : day === yesterday.toDateString() ? '昨天' : ''
      const year = at.getFullYear() === today.getFullYear() ? '' : `${at.getFullYear()}年`
      group = { day, label, date: `${year}${at.getMonth() + 1}月${at.getDate()}日`, rows: [] }
      groups.push(group)
    }
    group.rows.push({ item, at })
  }
  return groups
}

export function ConsoleAgentHistory({ active, onResume }: { active: boolean; onResume: (agent: ConsoleAgent) => void }) {
  const panel = useRef<HTMLElement>(null)
  const [query, setQuery] = useState('')
  const [composing, setComposing] = useState(false)
  const [selection, setSelection] = useState<ConsoleHistoryQuery>({ page: 1, q: '' })
  const [result, setResult] = useState<AgentResult<ConsoleHistoryPage>>()
  const [operations, setOperations] = useState<Record<string, { pending?: boolean; error?: string }>>({})
  const keyword = query.trim()
  const waiting = composing || keyword !== selection.q
  const list = result?.kind === 'ok' ? result.value : undefined
  const filtered = selection.q || selection.purpose
  const pagination = list && list.totalPages > 1 && !waiting ? {
    panel, page: list.page, totalPages: list.totalPages, total: list.total,
    navigate: (page: number) => navigate({ ...selection, page }),
  } : undefined

  function navigate(next: ConsoleHistoryQuery) {
    setResult(undefined)
    setSelection(next)
  }

  useEffect(() => {
    if (!active || composing || keyword === selection.q) return
    const timer = window.setTimeout(() => navigate({ ...selection, page: 1, q: keyword }), 300)
    return () => window.clearTimeout(timer)
  }, [active, composing, keyword, selection])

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
          label: '查找历史', placeholder: '搜索会话名称', value: query, onChange: setQuery,
          onCompositionStart: () => setComposing(true),
          onCompositionEnd: value => { setQuery(value); setComposing(false) },
        }}
        count={list && list.totalPages === 1 && list.total > 0 ? `${filtered ? '匹配 ' : ''}${list.total} 条 Agent` : undefined}
        pagination={pagination}
      >
        <div className="console-history-filters" role="group" aria-label="会话用途">
          {filters.map(purpose => <NierButton key={purpose ?? 'all'} variant="quiet" aria-pressed={purpose === selection.purpose}
            onClick={() => { if (purpose !== selection.purpose) navigate({ ...selection, page: 1, purpose }) }}>
            {purpose ? PURPOSE[purpose] : '全部'}
          </NierButton>)}
        </div>
      </HistoryToolbar>
      {!result && <p role="status">正在读取历史目录…</p>}
      {result && result.kind !== 'ok' && <p role="alert">{result.kind === 'rejected' ? result.message : '无法读取 Console 历史目录。'}</p>}
      {list && <>
        {!list.agents.length && <p role="status">{filtered ? '没有匹配的历史。试试其他名称或用途。' : '暂无 Console 历史。'}</p>}
        {groupByDay(list.agents).map(group => <div className="console-history-day" key={group.day}>
          <h3>{group.label ? <>{group.label}<small>{group.date}</small></> : group.date}</h3>
          <ul aria-label="历史 Agent">
            {group.rows.map(({ item, at }) => {
              const purpose = item.purpose ?? 'normal'
              const operation = operations[item.agentId]
              return <li className="console-history-row" key={item.agentId}>
                <time dateTime={at.toISOString()}>{clock.format(at)}</time>
                <span className="console-history-purpose" data-purpose={purpose}>{PURPOSE[purpose]}</span>
                <div className="console-history-name">
                  <strong className="console-history-title">{item.name}</strong>
                  {item.status !== 'released' && <span className="console-history-status" data-status={item.status}
                    title={STATUS[item.status]}>{STATUS[item.status]}</span>}
                </div>
                <div className="console-history-meta">
                  <span title={item.dockId}>{item.dockId}</span>
                  <span title={item.model}>{item.model}</span>
                  <span>· {item.thinking}</span>
                </div>
                <NierButton className="history-resume" aria-label={`Resume ${item.name}`}
                  disabled={operation?.pending} onClick={() => void resume(item)}>
                  {operation?.pending ? '恢复中…' : 'Resume'}
                </NierButton>
                {operation?.error && <p role="alert">{operation.error}</p>}
              </li>
            })}
          </ul>
        </div>)}
        {pagination && <HistoryPagination {...pagination} position="bottom" />}
      </>}
    </>}
  </section>
}
