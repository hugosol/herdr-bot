import { useEffect, useState } from 'react'
import { SessionsPanel } from '../sessions/SessionsPanel'
import { ResumeChat } from './ResumeChat'
import { ChatCreationDialog } from './ChatCreationDialog'
import type { SessionFeed } from '../sessions/sessionFeed'
import { useSessionFeedSnapshot } from '../sessions/useSessionFeed'
import { fetchChatHistory, saveChatMemo, type HistoryPage, type NativeRecordSelector, type NativeSessionRecord } from '../controllers/chatController'

type HistoryState = { kind: 'loading' } | ({ kind: 'loaded' } & HistoryPage) | { kind: 'error' }

function HistoryMemo({ chatId, title, initialMemo }: { chatId: string; title: string; initialMemo?: string }) {
  const [memo, setMemo] = useState(initialMemo)
  const [draft, setDraft] = useState(initialMemo ?? '')
  const [editing, setEditing] = useState(false)
  const [pending, setPending] = useState(false)
  const [error, setError] = useState(false)

  async function save() {
    if (pending) return
    setPending(true)
    setError(false)
    try {
      const savedMemo = await saveChatMemo(chatId, draft)
      setMemo(savedMemo)
      setDraft(savedMemo)
      setEditing(false)
    } catch {
      setError(true)
    } finally { setPending(false) }
  }

  return <div className="history-memo">
    {editing ? <>
      <label>
        <span>备忘内容</span>
        <textarea aria-label={`${title}的备忘`} value={draft} disabled={pending} onChange={(event) => setDraft(event.target.value)} rows={4} />
      </label>
      <div className="history-memo__controls">
        <button type="button" disabled={pending} onClick={() => void save()}>{pending ? '保存中…' : '保存'}</button>
        <button type="button" disabled={pending} onClick={() => { setEditing(false); setDraft(memo ?? ''); setError(false) }}>取消</button>
      </div>
      {error ? <p role="alert">保存备忘失败，草稿已保留。请重试。</p> : null}
    </> : <>
      {memo !== undefined ? <p className="history-memo__text">{memo}</p> : null}
      <button type="button" onClick={() => { setDraft(memo ?? ''); setError(false); setEditing(true) }}>{memo === undefined ? '新增备忘' : '编辑备忘'}</button>
    </>}
  </div>
}

function RecordedAt({ at }: { at: number }) {
  const time = new Date(at)
  return <time dateTime={time.toISOString()}>{time.toLocaleString('zh-CN')}</time>
}

type HistoryLaunch =
  | { rerun: NativeSessionRecord; retro?: never }
  | { rerun?: never; initialTaskId: 'task-retro'; retro: { selector: NativeRecordSelector; cwd: string | null; sessionFile?: string } }

function HistoryPanel({ feed, chatId }: { feed: SessionFeed; chatId?: string }) {
  const [launch, setLaunch] = useState<HistoryLaunch | null>(null)
  const [page, setPage] = useState(1)
  const [state, setState] = useState<HistoryState>({ kind: 'loading' })
  const snapshot = useSessionFeedSnapshot(feed)
  const registered = snapshot.connection === 'live' ? snapshot.sessions : []
  const navigate = (target: number) => {
    setState({ kind: 'loading' })
    setPage(target)
  }
  useEffect(() => {
    const controller = new AbortController()
    void fetchChatHistory(page, controller.signal, chatId)
      .then((body) => {
        if (!controller.signal.aborted) setState({ kind: 'loaded', ...body })
      })
      .catch(() => { if (!controller.signal.aborted) setState({ kind: 'error' }) })
    return () => controller.abort()
  }, [page, chatId])

  return <section aria-label="历史会话" className="history-panel">
    {launch !== null && <ChatCreationDialog
      key={'initialTaskId' in launch ? `retro:${JSON.stringify(launch.retro.selector)}` : `rerun:${JSON.stringify([launch.rerun.agentType, launch.rerun.sessionId])}`}
      {...launch}
      onClose={() => setLaunch(null)}
    />}
    {state.kind === 'loading' ? <p role="status">正在读取历史会话…</p> : null}
    {state.kind === 'error' ? <p role="alert">读取历史会话失败，未确认历史数据。请退出后重新进入历史视图。</p> : null}
    {state.kind === 'loaded' && state.sessions.length === 0 ? <p>{chatId === undefined ? '尚无历史会话。已登记的会话会收录在这里。' : '此 Chat 没有历史记录。'}</p> : null}
    {state.kind === 'loaded' && state.sessions.length > 0 ? <table className="history-table" aria-label="历史会话目录">
      <thead><tr><th>名称</th><th>agent 类型</th><th>Workspace</th><th>首次收录时间</th><th>备忘</th><th>原生会话记录</th></tr></thead>
      <tbody>{state.sessions.map((chat) => {
        const { chatId } = chat
        const ungrouped = chatId === undefined ? chat.records[0] : undefined
        const name = chatId === undefined
          ? ungrouped?.sessionName || ungrouped?.launchTitle || '未分组'
          : chat.title || chatId
        const agent = chat.agentType ?? ungrouped?.agentType
        const agentLabel = agent === 'omp' || agent === 'pi' ? agent : '—'
        const workspaceId = chat.originalWorkspaceId ?? ungrouped?.originalWorkspaceId
        const workspaceName = chat.originalWorkspaceName ?? ungrouped?.originalWorkspaceName
        return <tr key={chatId ?? JSON.stringify([ungrouped?.agentType, ungrouped?.sessionId])}>
          <td data-label="名称"><div>{name}</div></td>
          <td data-label="agent 类型">{agentLabel}</td>
          <td data-label="Workspace"><div>{workspaceId ? <>
            {workspaceName && <span className="history-workspace-name">{workspaceName}</span>}
            <span>{workspaceId}</span>
          </> : '未记录'}</div></td>
          <td data-label="首次收录时间"><RecordedAt at={chat.firstRecordedAt} /></td>
          <td data-label="备忘">{chatId === undefined ? '—' : <HistoryMemo chatId={chatId} title={name} initialMemo={chat.memo} />}</td>
          <td data-label="原生会话记录"><div>
            {chat.records.length === 0 ? '尚无原生会话记录' : <ul className="history-records" aria-label="原生会话记录">{chat.records.map((record) => {
              const { sessionId, agentType, sessionName, launchTitle, cwd, firstRecordedAt, sessionFile, sourceTaskId, launchOptions, originalWorkspaceId, originalWorkspaceName } = record
              const sameSession = registered.find(current => current.agentType === agentType && current.sessionId === sessionId)
              const businessOccupancy = record.business ? registered.find(current => current.chatId === chatId && current.business) : undefined
              const occupancy = sameSession ?? businessOccupancy
              const selector: NativeRecordSelector | null = chatId !== undefined && (agentType === 'omp' || agentType === 'pi')
                ? { chatId, sessionId, agentType } : null
              return <li key={JSON.stringify([agentType, sessionId])}>
                {(sessionName ?? launchTitle) && <div>{sessionName ?? launchTitle}</div>}
                <div>{agentType} · <code>{sessionId}</code> · <RecordedAt at={firstRecordedAt} /></div>
                {cwd && <div>{cwd}</div>}
                {sessionFile && <div>原生会话文件：<code>{sessionFile}</code></div>}
                {originalWorkspaceId && <div>{originalWorkspaceName ?? originalWorkspaceId}</div>}
                {sourceTaskId && <div>来源 Task：<code>{sourceTaskId}</code></div>}
                {launchOptions ? <div>发起选项：<code>{launchOptions.agent}</code>
                  {launchOptions.suite && <> · Suite <code>{launchOptions.suite}</code></>}
                  {launchOptions.trigger?.model && <> · 模型 <code>{launchOptions.trigger.model}</code></>}
                  {launchOptions.trigger?.thinking && <> · 思考级别 <code>{launchOptions.trigger.thinking}</code></>}
                  {launchOptions.trigger?.skill && <> · Skill <code>{launchOptions.trigger.skill}</code></>}
                </div> : <div>未记录可靠发起选项</div>}
                {occupancy && <p aria-live="polite">{sameSession
                  ? occupancy.online ? '此原生会话已在线接入，不能 Resume。' : '此原生会话已离线，但登记仍保留，暂不能 Resume。'
                  : occupancy.online ? '此 Chat 已有业务会话接入，不能 Resume。' : '此 Chat 的业务接入仍在离线保留期，暂不能 Resume。'}</p>}
                <div className="history-record__actions">
                  <button type="button" className="history-resume" onClick={() => setLaunch({ rerun: record })}>Rerun</button>
                  {selector ? <ResumeChat record={selector} disabled={occupancy !== undefined} /> : <button type="button" className="history-resume" disabled>Resume</button>}
                  <button type="button" className="history-resume" disabled={selector === null} onClick={() => { if (selector !== null) setLaunch({ initialTaskId: 'task-retro', retro: { selector, cwd: cwd ?? null, sessionFile } }) }}>Retro</button>
                  {selector === null && <p>{chatId === undefined ? '尚未确定 Chat 分组。' : '未记录受支持的 agent 类型，不能恢复或复盘。'}</p>}
                </div>
              </li>
            })}</ul>}
          </div></td>
        </tr>
      })}</tbody>
    </table> : null}
    {state.kind === 'loaded' && chatId === undefined ? <nav className="history-pagination" aria-label="历史分页">
      <p aria-live="polite">第 {state.page} / {state.totalPages} 页 · 共 {state.total} 条</p>
      <div className="history-pagination__controls">
        <button type="button" disabled={state.page === 1} onClick={() => navigate(1)}>首页</button>
        <button type="button" disabled={state.page === 1} onClick={() => navigate(state.page - 1)}>上一页</button>
        <button type="button" disabled={state.page === state.totalPages} onClick={() => navigate(state.page + 1)}>下一页</button>
        <button type="button" disabled={state.page === state.totalPages} onClick={() => navigate(state.totalPages)}>末页</button>
      </div>
    </nav> : null}
  </section>
}

const HISTORY_HASH = '#chat/history/'

export function chatHistoryHref(chatId: string): string {
  return `${HISTORY_HASH}${encodeURIComponent(chatId)}`
}

export function selectedHistoryChatId(): string | null {
  const { hash } = window.location
  if (!hash.startsWith(HISTORY_HASH)) return null
  try { return decodeURIComponent(hash.slice(HISTORY_HASH.length)) || null } catch { return null }
}

export function ChatPanel({ feed, historyChatId, onCloseHistoryLink }: { feed: SessionFeed; historyChatId?: string; onCloseHistoryLink?: () => void }) {
  const [showHistory, setShowHistory] = useState(false)
  const history = showHistory || historyChatId !== undefined
  function toggle() {
    setShowHistory(!history)
    if (historyChatId !== undefined) onCloseHistoryLink?.()
  }
  return <div className={`chat-views${history ? ' chat-views--history' : ''}`} data-testid="chat-views">
    <header className="chat-views__header">
      <h2>{history ? '历史会话' : '当前会话'}</h2>
      <button type="button" className="chat-views__toggle" aria-label={history ? '查看当前会话' : '查看历史会话'} onClick={toggle}>
        <span aria-hidden="true">{history ? '◀' : '▶'}</span>
        <span>{history ? '当前' : '历史'}</span>
      </button>
    </header>
    {history ? <HistoryPanel key={historyChatId ?? ''} feed={feed} chatId={historyChatId} /> : <SessionsPanel feed={feed} />}
  </div>
}
