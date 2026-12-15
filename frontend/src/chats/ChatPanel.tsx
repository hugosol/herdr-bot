import { useEffect, useRef, useState } from 'react'
import { NierButton } from '../app/NierButton'
import { NierTitleText } from '../app/NierTitleText'
import { SessionsPanel } from '../sessions/SessionsPanel'
import { HistoryPagination, HistoryToolbar } from './HistoryToolbar'
import { ResumeChat } from './ResumeChat'
import { ChatCreationDialog } from './ChatCreationDialog'
import type { SessionFeed } from '../sessions/sessionFeed'
import { useSessionFeedSnapshot } from '../sessions/useSessionFeed'
import { fetchChatHistory, saveChatMemo, type HistoryChat, type HistoryPage, type NativeRecordSelector, type NativeSessionRecord } from '../controllers/chatController'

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
        <NierButton variant="primary" disabled={pending} onClick={() => void save()}>{pending ? '保存中…' : '保存'}</NierButton>
        <NierButton disabled={pending} onClick={() => { setEditing(false); setDraft(memo ?? ''); setError(false) }}>取消</NierButton>
      </div>
      {error ? <p role="alert">保存备忘失败，草稿已保留。请重试。</p> : null}
    </> : <>
      {memo !== undefined ? <p className="history-memo__text">{memo}</p> : null}
      <NierButton variant="quiet" onClick={() => { setDraft(memo ?? ''); setError(false); setEditing(true) }}>{memo === undefined ? '新增备忘' : '编辑备忘'}</NierButton>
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

function matchesHistory(chat: HistoryChat, search: string) {
  const includes = (text?: string | null) => text?.toLocaleLowerCase().includes(search)
  return includes(chat.title) || includes(chat.chatId) || includes(chat.originalWorkspaceName) ||
    chat.records.some(record => includes(record.sessionName) || includes(record.launchTitle) ||
      includes(record.sessionId) || includes(record.originalWorkspaceName))
}

function HistoryPanel({ feed, chatId }: { feed: SessionFeed; chatId?: string }) {
  const panel = useRef<HTMLElement>(null)
  const [launch, setLaunch] = useState<HistoryLaunch | null>(null)
  const [page, setPage] = useState(1)
  const [query, setQuery] = useState('')
  const [state, setState] = useState<HistoryState>({ kind: 'loading' })
  const snapshot = useSessionFeedSnapshot(feed)
  const registered = snapshot.connection === 'live' ? snapshot.sessions : []
  const navigate = (target: number) => {
    setState({ kind: 'loading' })
    setQuery('')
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

  // Filter only the loaded page. Keep hidden rows mounted so memo drafts and Resume results survive a search.
  const search = query.trim().toLocaleLowerCase()
  const matches = search && state.kind === 'loaded'
    ? new Set(state.sessions.filter(chat => matchesHistory(chat, search))) : null

  const pagination = state.kind === 'loaded' && chatId === undefined
    ? { panel, page: state.page, totalPages: state.totalPages, total: state.total, navigate } : undefined

  return <section ref={panel} tabIndex={-1} aria-label="历史会话" className="history-panel">
    {launch !== null && <ChatCreationDialog
      key={'initialTaskId' in launch ? `retro:${JSON.stringify(launch.retro.selector)}` : `rerun:${JSON.stringify([launch.rerun.agentType, launch.rerun.sessionId])}`}
      {...launch}
      onClose={() => setLaunch(null)}
    />}
    {state.kind === 'loading' ? <p role="status">正在读取历史会话…</p> : null}
    {state.kind === 'error' ? <p role="alert">读取历史会话失败，未确认历史数据。请退出后重新进入历史视图。</p> : null}
    {state.kind === 'loaded' && pagination && <HistoryToolbar
      search={state.sessions.length ? { label: '筛选本页', placeholder: '名称、工作区或 ID', value: query, onChange: setQuery } : undefined}
      count={matches ? '本页匹配 ' + matches.size + ' 条' : undefined}
      pagination={pagination}
    />}
    {matches?.size === 0 && <p>本页没有匹配的历史。请更换关键词或翻页。</p>}
    {state.kind === 'loaded' && state.sessions.length === 0 ? <p>{chatId === undefined ? '尚无历史会话。已登记的会话会收录在这里。' : '此 Chat 没有历史记录。'}</p> : null}
    {state.kind === 'loaded' && state.sessions.length > 0 ? <table className="history-table history-table--chat" aria-label="历史会话目录" hidden={matches?.size === 0}>
      <thead><tr><th scope="col">名称</th><th scope="col">agent 类型</th><th scope="col">Workspace</th><th scope="col">首次收录时间</th><th scope="col">备忘</th><th scope="col">原生会话记录</th></tr></thead>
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
        return <tr hidden={matches !== null && !matches.has(chat)} key={chatId ?? JSON.stringify([ungrouped?.agentType, ungrouped?.sessionId])}>
          <td className="history-name" data-label="名称"><strong>{name}</strong></td>
          <td data-label="agent 类型"><span className="history-agent">{agentLabel}</span></td>
          <td data-label="Workspace">{workspaceName || (workspaceId ? '名称未记录' : '未记录')}</td>
          <td data-label="首次收录时间"><RecordedAt at={chat.firstRecordedAt} /></td>
          <td data-label="备忘">{chatId === undefined ? '—' : <HistoryMemo chatId={chatId} title={name} initialMemo={chat.memo} />}</td>
          <td className="history-native" data-label="原生会话记录"><div>
            {chat.records.length === 0 ? '尚无原生会话记录' : <ul className="history-records" aria-label="原生会话记录">{chat.records.map((record) => {
              const { sessionId, agentType, sessionName, launchTitle, cwd, firstRecordedAt, sessionFile, sourceTaskId, launchOptions, originalWorkspaceName } = record
              const sameSession = registered.find(current => current.agentType === agentType && current.sessionId === sessionId)
              const selector: NativeRecordSelector | null = chatId !== undefined && (agentType === 'omp' || agentType === 'pi')
                ? { chatId, sessionId, agentType } : null
              return <li key={JSON.stringify([agentType, sessionId])}>
                <div className="history-record__heading">
                  {(sessionName ?? launchTitle) && <strong>{sessionName ?? launchTitle}</strong>}
                  <div className="history-record__time">{agentType} · <RecordedAt at={firstRecordedAt} /></div>
                </div>
                {cwd && <div className="history-record__path">{cwd}</div>}
                <details className="history-disclosure">
                  <summary>会话详情</summary>
                  <div>原生会话 ID：<code>{sessionId}</code></div>
                  {sessionFile && <div>原生会话文件：<code>{sessionFile}</code></div>}
                  {originalWorkspaceName && <div>Workspace：<span>{originalWorkspaceName}</span></div>}
                  {sourceTaskId && <div>来源 Task：<code>{sourceTaskId}</code></div>}
                  {launchOptions ? <div>发起选项：<code>{launchOptions.agent}</code>
                    {launchOptions.sendInitialMessage === false && <> · 仅启动</>}
                    {launchOptions.suite && <> · Suite <code>{launchOptions.suite}</code></>}
                    {launchOptions.trigger?.model && <> · 模型 <code>{launchOptions.trigger.model}</code></>}
                    {launchOptions.trigger?.thinking && <> · 思考级别 <code>{launchOptions.trigger.thinking}</code></>}
                    {launchOptions.trigger?.skill && <> · Skill <code>{launchOptions.trigger.skill}</code></>}
                    {launchOptions.skillArgs && <> · Skill 参数 <code>{launchOptions.skillArgs}</code></>}
                  </div> : <div>未记录可靠发起选项</div>}
                </details>
                {sameSession && <p className="history-registration" aria-live="polite">{sameSession.online
                  ? '此原生会话已在线接入，不能 Resume。'
                  : '此原生会话已离线，但登记仍保留，暂不能 Resume。'}</p>}
                <div className="history-record__actions">
                  <NierButton onClick={() => setLaunch({ rerun: record })}>Rerun</NierButton>
                  {selector ? <ResumeChat record={selector} disabled={sameSession !== undefined} /> : <NierButton className="history-resume" disabled>Resume</NierButton>}
                  <NierButton disabled={selector === null} onClick={() => { if (selector !== null) setLaunch({ initialTaskId: 'task-retro', retro: { selector, cwd: cwd ?? null, sessionFile } }) }}>Retro</NierButton>
                  {selector === null && <p>{chatId === undefined ? '尚未确定 Chat 分组。' : '未记录受支持的 agent 类型，不能恢复或复盘。'}</p>}
                </div>
              </li>
            })}</ul>}
          </div></td>
        </tr>
      })}</tbody>
    </table> : null}
    {pagination && matches?.size !== 0 && <HistoryPagination {...pagination} position="bottom" />}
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
    <header className="nier-toolbar">
      <h1><NierTitleText>Chat</NierTitleText></h1>
      <h2>{history ? '历史会话' : '当前会话'}</h2>
      <NierButton aria-label={history ? '查看当前会话' : '查看历史会话'} onClick={toggle}>
        {history ? '当前' : '历史'}
        <svg aria-hidden="true" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8"><path d={history ? 'M15 5l-7 7 7 7' : 'M9 5l7 7-7 7'} /></svg>
      </NierButton>
    </header>
    {history ? <HistoryPanel key={historyChatId ?? ''} feed={feed} chatId={historyChatId} /> : <SessionsPanel feed={feed} />}
  </div>
}
