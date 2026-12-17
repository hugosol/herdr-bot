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

type HistoryState = { kind: 'loading' } | ({ kind: 'loaded'; editing: HistoryChat[]; refreshFailed?: boolean } & HistoryPage) | { kind: 'error' }

function MemoEditor({ chatId, title, initialMemo, onClose }: {
  chatId: string; title: string; initialMemo?: string; onClose: (savedMemo?: string) => void
}) {
  const [draft, setDraft] = useState(initialMemo ?? '')
  const [pending, setPending] = useState(false)
  const [error, setError] = useState(false)

  async function save() {
    if (pending) return
    setPending(true)
    setError(false)
    try {
      onClose(await saveChatMemo(chatId, draft))
    } catch {
      setError(true)
    } finally { setPending(false) }
  }

  return <>
    <label>
      <span>备忘内容</span>
      <textarea aria-label={`${title}的备忘`} value={draft} disabled={pending} onChange={(event) => setDraft(event.target.value)} rows={4} />
    </label>
    <div className="history-memo__controls">
      <NierButton variant="primary" disabled={pending} onClick={() => void save()}>{pending ? '保存中…' : '保存'}</NierButton>
      <NierButton disabled={pending} onClick={() => onClose()}>取消</NierButton>
    </div>
    {error && <p role="alert">保存备忘失败，草稿已保留。请重试。</p>}
  </>
}

function RecordedAt({ at }: { at: number }) {
  const time = new Date(at)
  return <time dateTime={time.toISOString()}>{time.toLocaleString('zh-CN')}</time>
}

type HistoryLaunch =
  | { rerun: NativeSessionRecord; retro?: never }
  | { rerun?: never; initialTaskId: 'task-retro'; retro: { selector: NativeRecordSelector; cwd: string | null; sessionFile?: string } }

function HistoryPanel({ feed, chatId }: { feed: SessionFeed; chatId?: string }) {
  const panel = useRef<HTMLElement>(null)
  const [launch, setLaunch] = useState<HistoryLaunch | null>(null)
  const [query, setQuery] = useState('')
  const [composing, setComposing] = useState(false)
  const [selection, setSelection] = useState({ page: 1, q: '' })
  const [memoRevision, setMemoRevision] = useState(0)
  const [state, setState] = useState<HistoryState>({ kind: 'loading' })
  const snapshot = useSessionFeedSnapshot(feed)
  const registered = snapshot.connection === 'live' ? snapshot.sessions : []
  const keyword = query.trim()
  const waiting = composing || keyword !== selection.q
  const historyRevision = snapshot.historyRevision
  const settled = useRef<{ selection: typeof selection; historyRevision: number; memoRevision: number } | null>(null)

  function navigate(page: number, q: string) {
    setState({ kind: 'loading' })
    setSelection({ page, q })
  }

  useEffect(() => {
    if (composing || keyword === selection.q) return
    const timer = window.setTimeout(() => navigate(1, keyword), 300)
    return () => window.clearTimeout(timer)
  }, [composing, keyword, selection.q])

  useEffect(() => {
    // Defer feed refreshes during composition/debounce. Cancelled input alone needs no new read.
    const last = settled.current
    if (waiting || (last?.selection === selection && last.historyRevision === historyRevision && last.memoRevision === memoRevision)) return
    const controller = new AbortController()
    void fetchChatHistory(chatId === undefined ? selection : { chatId }, controller.signal)
      .then((body) => {
        if (controller.signal.aborted) return
        setState(previous => ({ kind: 'loaded', ...body, editing: previous.kind === 'loaded' ? previous.editing : [] }))
      })
      .catch(() => {
        if (controller.signal.aborted) return
        setState(previous => previous.kind === 'loaded' ? { ...previous, refreshFailed: true } : { kind: 'error' })
      })
      .finally(() => {
        if (!controller.signal.aborted) settled.current = { selection, historyRevision, memoRevision }
      })
    return () => controller.abort()
  }, [selection, chatId, historyRevision, memoRevision, waiting])

  function closeEditor(editor: HistoryChat, savedMemo?: string) {
    setState(previous => {
      if (previous.kind !== 'loaded' || !previous.editing.includes(editor)) return previous
      const editing = previous.editing.filter(chat => chat !== editor)
      const sessions = savedMemo === undefined ? previous.sessions : previous.sessions.map(chat =>
        chat.chatId === editor.chatId ? { ...chat, memo: savedMemo } : chat)
      return { ...previous, sessions, editing }
    })
    if (savedMemo !== undefined && selection.q) setMemoRevision(revision => revision + 1)
  }

  const pagination = state.kind === 'loaded' && chatId === undefined && !waiting
    ? { panel, page: state.page, totalPages: state.totalPages, total: state.total, navigate: (page: number) => navigate(page, selection.q) } : undefined
  // A refresh can move a Chat off this page. Keep its editor mounted until the user finishes or navigates.
  const editing = state.kind === 'loaded' ? state.editing : []
  const sessions = state.kind === 'loaded' ? state.sessions : []
  const displaced = editing.length ? editing.filter(edit => !sessions.some(chat => chat.chatId === edit.chatId)) : editing
  const rows = displaced.length ? sessions.concat(displaced) : sessions

  return <section ref={panel} tabIndex={-1} aria-label="历史会话" className="history-panel">
    {launch !== null && <ChatCreationDialog
      key={'initialTaskId' in launch ? `retro:${JSON.stringify(launch.retro.selector)}` : `rerun:${JSON.stringify([launch.rerun.agentType, launch.rerun.sessionId])}`}
      {...launch}
      onClose={() => setLaunch(null)}
    />}
    {state.kind === 'loading' ? <p role="status">正在读取历史会话…</p> : null}
    {state.kind === 'error' ? <p role="alert">读取历史会话失败，未确认历史数据。请退出后重新进入历史视图。</p> : null}
    {state.kind === 'loaded' && state.refreshFailed && <p role="alert">刷新历史会话失败，当前显示的是上次读取的结果。</p>}
    {chatId === undefined && <HistoryToolbar
      search={{
        label: '搜索历史', placeholder: '名称或备忘', value: query, onChange: setQuery,
        onCompositionStart: () => setComposing(true),
        onCompositionEnd: value => { setQuery(value); setComposing(false) },
      }}
      pagination={pagination}
    />}
    {state.kind === 'loaded' && sessions.length === 0 && <p role="status">{chatId !== undefined ? '此 Chat 没有历史记录。'
      : selection.q ? '没有匹配的历史。请更换关键词。' : '尚无历史会话。已登记的会话会收录在这里。'}</p>}
    {rows.length > 0 ? <table className="history-table history-table--chat" aria-label="历史会话目录">
      <thead><tr><th scope="col">名称</th><th scope="col">agent 类型</th><th scope="col">首次收录时间</th><th scope="col">备忘</th><th scope="col">原生会话记录</th></tr></thead>
      <tbody>{rows.map((chat, index) => {
        const { chatId, title: name, memo } = chat
        const editor = editing.find(edit => edit.chatId === chatId)
        const ungrouped = chatId === undefined ? chat.records[0] : undefined
        const agent = ungrouped?.agentType ?? chat.agentType
        const agentLabel = agent === 'omp' || agent === 'pi' ? agent : '—'
        return <tr key={chatId ?? JSON.stringify([ungrouped?.agentType, ungrouped?.sessionId])}>
          <td className="history-name" data-label="名称"><strong>{name}</strong></td>
          <td data-label="agent 类型"><span className="history-agent">{agentLabel}</span></td>
          <td data-label="首次收录时间"><RecordedAt at={chat.firstRecordedAt} /></td>
          <td data-label="备忘">{chatId === undefined ? '—' : <div className="history-memo">
            {editor ? <MemoEditor chatId={chatId} title={name} initialMemo={memo} onClose={saved => closeEditor(editor, saved)} /> : <>
              {memo !== undefined && <p className="history-memo__text">{memo}</p>}
              <NierButton variant="quiet" onClick={() => setState(previous => previous.kind === 'loaded'
                ? { ...previous, editing: [...previous.editing, chat] } : previous)}>{memo === undefined ? '新增备忘' : '编辑备忘'}</NierButton>
            </>}
          </div>}</td>
          <td className="history-native" data-label="原生会话记录"><div>
            {index >= sessions.length ? '此 Chat 已不在当前页，仍可完成备忘编辑。'
              : chat.records.length === 0 ? '尚无原生会话记录' : <ul className="history-records" aria-label="原生会话记录">{chat.records.map((record) => {
              const { sessionId, agentType, displayName, cwd, firstRecordedAt, sessionFile, sourceTaskId, launchOptions } = record
              const sameSession = registered.find(current => current.agentType === agentType && current.sessionId === sessionId)
              const selector: NativeRecordSelector | null = chatId !== undefined && (agentType === 'omp' || agentType === 'pi')
                ? { chatId, sessionId, agentType } : null
              return <li key={JSON.stringify([agentType, sessionId])}>
                <div className="history-record__heading">
                  <strong>{displayName}</strong>
                  <div className="history-record__time">{agentType} · <RecordedAt at={firstRecordedAt} /></div>
                </div>
                {cwd && <div className="history-record__path">{cwd}</div>}
                <details className="history-disclosure">
                  <summary>会话详情</summary>
                  <div>原生会话 ID：<code>{sessionId}</code></div>
                  {sessionFile && <div>原生会话文件：<code>{sessionFile}</code></div>}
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
    {pagination && <HistoryPagination {...pagination} position="bottom" />}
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
