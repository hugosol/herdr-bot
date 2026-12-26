import { useEffect, useRef, useState } from 'react'
import { NierButton } from '../app/NierButton'
import { HistoryPagination, HistoryToolbar } from './HistoryToolbar'
import { HistoryMemo } from './HistoryMemo'
import { fetchConsoleHistory, resumeConsoleAgent, type ConsoleAgent,
  type ConsoleHistoryItem, type ConsoleHistoryPage, type ConsoleHistoryQuery } from '../controllers/agentController'
import './console-history.css'

type HistoryState =
  | (ConsoleHistoryPage & { kind: 'loaded'; editing: ConsoleHistoryItem[]; refresh?: ConsoleHistoryQuery | 'failed' })
  | { kind: 'error'; message: string }

const PURPOSE = { chief: 'Chief', manager: 'Map', normal: 'Chat' } as const
const filters = [undefined, 'chief', 'manager', 'normal'] as const
const STATUS = {
  ready: '已打开', starting: '启动中', aborting: '中止中', releasing: '释放中',
  'release-unconfirmed': '释放未确认', failed: '运行失败', occupied: '运行存储已占用',
}

const clock = new Intl.DateTimeFormat('zh-CN', { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' })

function groupByDay({ agents, editing }: ConsoleHistoryPage & { editing: ConsoleHistoryItem[] }) {
  // Keep draft rows under their original day so a search refresh never remounts their editors.
  const displaced = editing.filter(editor => !agents.some(item => item.agentId === editor.agentId))
  const rows = displaced.length ? agents.concat(displaced).sort((a, b) => b.firstRecordedAt - a.firstRecordedAt) : agents
  const today = new Date()
  const yesterday = new Date(today)
  yesterday.setDate(today.getDate() - 1)
  const groups: { day: string; label: string; date: string; rows: { item: ConsoleHistoryItem; at: Date }[] }[] = []
  for (const item of rows) {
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
  const [result, setResult] = useState<HistoryState>()
  const [operations, setOperations] = useState<Record<string, { pending?: boolean; error?: string }>>({})
  const keyword = query.trim()
  const waiting = composing || keyword !== selection.q
  const list = result?.kind === 'loaded' ? result : undefined
  const request = result ? list?.refresh : selection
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
    if (waiting || !request || request === 'failed') return
    const controller = new AbortController()
    void fetchConsoleHistory(request, controller.signal).then(response => {
      if (controller.signal.aborted) return
      setResult(previous => {
        if (previous?.kind === 'loaded' && previous.refresh !== request) return previous
        if (response.kind === 'ok') {
          return { ...response.value, kind: 'loaded', editing: previous?.kind === 'loaded' ? previous.editing : [] }
        }
        if (previous?.kind === 'loaded') return { ...previous, refresh: 'failed' }
        return { kind: 'error', message: response.kind === 'rejected' ? response.message : '无法读取 Console 历史目录。' }
      })
    })
    return () => controller.abort()
  }, [active, waiting, request])

  function closeEditor(editor: ConsoleHistoryItem, savedMemo?: string) {
    setResult(previous => {
      if (previous?.kind !== 'loaded' || !previous.editing.includes(editor)) return previous
      const editing = previous.editing.filter(item => item !== editor)
      if (savedMemo === undefined) return { ...previous, editing }
      const agents = previous.agents.map(item => item.agentId === editor.agentId ? { ...item, memo: savedMemo } : item)
      // Each save supersedes the previous search, even for the same keyword and page.
      return { ...previous, agents, editing, refresh: selection.q ? { ...selection } : undefined }
    })
  }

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
          label: '查找历史', placeholder: '搜索会话名称或备注', value: query, onChange: setQuery,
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
      {result?.kind === 'error' && <p role="alert">{result.message}</p>}
      {list && <>
        {list.refresh === 'failed' && <p role="alert">刷新 Console 历史失败，当前显示的是上次读取的结果。</p>}
        {!list.agents.length && <p role="status">{filtered ? '没有匹配的历史。试试其他名称、备注或用途。' : '暂无 Console 历史。'}</p>}
        {groupByDay(list).map(group => <div className="console-history-day" key={group.day}>
          <h3>{group.label ? <>{group.label}<small>{group.date}</small></> : group.date}</h3>
          <ul aria-label="历史 Agent">
            {group.rows.map(({ item, at }) => {
              const purpose = item.purpose ?? 'normal'
              const operation = operations[item.agentId]
              const editor = list.editing.find(edit => edit.agentId === item.agentId)
              const displaced = editor && !list.agents.includes(item)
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
                <HistoryMemo directory="console" agentId={item.agentId} title={item.name} memo={item.memo}
                  onEdit={() => setResult(previous => previous?.kind === 'loaded' ? { ...previous, editing: [...previous.editing, item] } : previous)}
                  onClose={editor && (saved => closeEditor(editor, saved))} />
                {displaced ? <p className="console-history-displaced">此会话已不在当前页，仍可完成备注编辑。</p> : <>
                  <NierButton className="history-resume" aria-label={`Resume ${item.name}`}
                    disabled={operation?.pending} onClick={() => void resume(item)}>
                    {operation?.pending ? '恢复中…' : 'Resume'}
                  </NierButton>
                  {operation?.error && <p role="alert">{operation.error}</p>}
                </>}
              </li>
            })}
          </ul>
        </div>)}
        {pagination && <HistoryPagination {...pagination} position="bottom" />}
      </>}
    </>}
  </section>
}
