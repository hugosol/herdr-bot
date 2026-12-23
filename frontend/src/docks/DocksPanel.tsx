import { useCallback, useEffect, useEffectEvent, useRef, useState } from 'react'

import { AgentLaunchDialog } from '../agents/AgentLaunchDialog'
import type { ConsoleAgent } from '../controllers/agentController'
import { InspectorHeading } from '../app/InspectorHeading'
import { NierButton } from '../app/NierButton'
import { NierTitleText } from '../app/NierTitleText'
import { GitAheadIndicator } from './git/GitAheadIndicator'
import { DockBrowser } from './browser/DockBrowser'
import { DockDialog, type DockAction } from './DockDialog'
import { DockOrderHandle } from './DockOrderHandle'
import {
  fetchDockOverview,
  type DockSummary,
} from '../controllers/dockGitController'
import { useDockWatch } from './useDockWatch'
import {
  describeDockFailure,
  fetchDocks,
  saveDockOrder,
  type DockList,
  type DockRegistration,
} from '../controllers/dockController'
import { dockDisplayName } from './dockDisplay'
import './docks.css'
import { replaceReaderLocation, selectedReaderLocation } from './reader/readerLocation'
import {
  describeWatchProblem,
  type DockWatchFeed,
} from './dockWatch'

type Overview =
  | { kind: 'loading'; summaries: Map<string, DockSummary> | null }
  | { kind: 'ready'; summaries: Map<string, DockSummary> }
  | { kind: 'failed'; summaries: null; message: string }

type Feedback = {
  kind: 'success' | 'error'
  text: string
}

type Location = { id: string; focus: 'open' | 'handle' }

/** 每次进入 Dock 入口都读取服务端的有序登记列表。 */
export function DocksPanel({
  active,
  watchFeed,
  onConsoleLaunched,
}: {
  onConsoleLaunched?: (agent: ConsoleAgent) => void
  active: boolean
  watchFeed?: DockWatchFeed
}) {
  const watch = useDockWatch(watchFeed, active)
  const [list, setList] = useState<DockList | null>(null)
  const docks = list?.docks ?? null
  const creation = list?.creation
  const [listFailure, setListFailure] = useState<string | null>(null)
  const [loading, setLoading] = useState(false)
  const [ordering, setOrdering] = useState(false)
  const [dialog, setDialog] = useState<DockAction | null>(null)
  const [query, setQuery] = useState('')
  const [agentDock, setAgentDock] = useState<string | null>(null)
  const [feedback, setFeedback] = useState<Feedback | null>(null)
  const [location, setLocation] = useState<Location | null>(null)
  const locatedRow = useRef<HTMLLIElement>(null)
  const feedbackRef = useRef<HTMLParagraphElement>(null)
  const busy = loading || ordering
  // 当前进入的 Dock；顶层 tab 往返期间保持，返回列表时才清除。
  const [openRegistration, setOpenDock] = useState<DockRegistration | null>(null)
  const openDock = openRegistration?.path ?? null
  const [initialReader, setInitialReader] = useState(selectedReaderLocation)
  const [restorePending, setRestorePending] = useState(initialReader !== null)
  const [listAttempt, setListAttempt] = useState(0)
  const listScroll = useRef(0)
  useEffect(() => {
    window.scrollTo({ top: openDock === null ? listScroll.current : 0 })
  }, [openDock])

  useEffect(() => {
    const row = locatedRow.current
    if (!active || !location || !row) return
    row.querySelector<HTMLButtonElement>(`.dock-item__${location.focus}`)?.focus({ preventScroll: true })
    row.scrollIntoView?.({ block: location.focus === 'open' ? 'center' : 'nearest' })
    const timeout = window.setTimeout(() => setLocation(null), 1800)
    return () => window.clearTimeout(timeout)
  }, [active, location])

  useEffect(() => {
    if (active && feedback?.kind === 'error') feedbackRef.current?.scrollIntoView?.({ block: 'nearest' })
  }, [active, feedback])

  const [overview, setOverview] = useState<Overview>({ kind: 'loading', summaries: null })
  const overviewSequence = useRef(0)

  const loadOverview = useCallback(async () => {
    const sequence = overviewSequence.current + 1
    overviewSequence.current = sequence
    setOverview(current => current.kind === 'loading' ? current : {
      kind: 'loading', summaries: current.summaries,
    })
    const result = await fetchDockOverview()
    if (overviewSequence.current !== sequence) return
    if (result.kind === 'ok') {
      setOverview({
        kind: 'ready',
        summaries: new Map(result.value.map((summary) => [summary.path, summary])),
      })
    } else {
      // 读取失败时清除旧角标：不能继续把上一次的计数显示成当前事实。
      setOverview({
        kind: 'failed',
        summaries: null,
        message: result.kind === 'rejected'
          ? result.message
          : '无法确认待提交数量：请求没有得到可用响应。',
      })
    }
  }, [])

  // 写入会返回完整列表。切回入口时不要用并发读取的旧结果覆盖它。
  const readList = useEffectEvent(() => {
    if (ordering || dialog !== null) return
    let cancelled = false
    setLoading(true)
    void fetchDocks().then((result) => {
      if (cancelled) return
      setLoading(false)
      if (result.kind === 'ok') {
        setList(result)
        setListFailure(null)
      } else {
        setList(null)
        setListFailure(describeDockFailure(result, '列表读取'))
      }
    })
    void loadOverview()
    return () => { cancelled = true }
  })
  useEffect(() => {
    if (active) return readList()
  }, [active, listAttempt])

  useEffect(() => {
    if (!restorePending || initialReader === null || docks === null) return
    const registration = docks.find(dock => dock.id === initialReader.dockId)
    if (registration === undefined) return
    setOpenDock(registration)
    setRestorePending(false)
  }, [restorePending, initialReader, docks])

  // 自动更新通知到达时只重读角标概览：事件已由后端按 Dock 合并，页面不再自行节流。
  const watchRevision = watch.docks.reduce(
    (sum, entry) => sum + entry.generation,
    0,
  )
  useEffect(() => {
    if (!active || openDock !== null || watchRevision === 0) return
    void loadOverview()
  }, [active, openDock, watchRevision, loadOverview])

  function openDialog(action: DockAction) {
    setDialog(action)
    setFeedback(null)
    setLocation(null)
  }

  function finishDialog(current: DockList, message: string, locateId?: string) {
    setDialog(null)
    setList(current)
    setListFailure(null)
    setFeedback({ kind: 'success', text: message })
    if (locateId) {
      setQuery('')
      setLocation({ id: locateId, focus: 'open' })
    }
    if (current !== list) void loadOverview()
  }

  const normalizedQuery = query.trim().toLocaleLowerCase()
  async function move(from: number, to: number) {
    if (busy || !docks || normalizedQuery || from === to || to < 0 || to >= docks.length) return
    const ids = docks.map(dock => dock.id)
    const id = ids[from]
    ids.splice(from, 1)
    ids.splice(to, 0, id)
    setOrdering(true)
    setLocation(null)
    setFeedback(null)
    const result = await saveDockOrder(ids)
    setOrdering(false)
    if (result.kind === 'ok') {
      setList(result)
      setLocation({ id, focus: 'handle' })
      setFeedback({ kind: 'success', text: `已调整顺序：${id} 移至第 ${to + 1} 位。` })
    } else {
      setFeedback({ kind: 'error', text: describeDockFailure(result, '排序') })
    }
  }

  function badgeFor(summary: DockSummary | undefined) {
    if (summary === undefined) {
      return overview.kind === 'loading'
        ? <span className="dock-item__placeholder" role="img" aria-label="正在读取 Git 状态" />
        : null
    }
    if (summary.error !== undefined) {
      return (
        <span
          className="dock-badge dock-badge--error"
          data-testid="dock-badge"
          role="img"
          aria-label={`待提交状态不可用：${summary.error}`}
          title={summary.error}
        >
          状态不可用
        </span>
      )
    }
    if (!summary.repository) return null
    return (
      <>
        <GitAheadIndicator sync={summary.sync} />
        {summary.pendingCount !== undefined && summary.pendingCount > 0 && (
          <span
            className="dock-badge"
            data-testid="dock-badge"
            data-conflict={summary.conflict ? 'true' : undefined}
            aria-label={`${summary.pendingCount} 项待提交${summary.conflict ? '，存在冲突' : ''}`}
            title={`${summary.pendingCount} 项待提交${summary.conflict ? '，存在冲突' : ''}`}
          >
            {summary.pendingCount}
          </span>
        )}
      </>
    )
  }

  // 列表上的监听问题只针对当前登记项：取消登记后残留的旧健康状态不应继续困扰页面。
  const registeredPaths = new Set((docks ?? []).map((registration) => registration.path))
  const failedWatch =
    watch.docks.find(
      (entry) => entry.health === 'error' && registeredPaths.has(entry.dock),
    ) ?? null
  const listProblem =
    docks === null || docks.length === 0
      ? null
      : describeWatchProblem(watch.connection, failedWatch, failedWatch?.dock)

  if (restorePending && initialReader !== null) {
    const error = listFailure ?? (docks !== null
      ? `Dock ${initialReader.dockId} 已取消登记，无法恢复 HTML 阅读。`
      : null)
    return (
      <section className="inspector" data-testid="reader-recovery">
        <InspectorHeading title="恢复 HTML 阅读" meta={<code>{initialReader.path}</code>} />
        {loading || error === null
          ? <p className="inspector-note" role="status">正在读取 Dock……</p>
          : <p className="inspector-note" role="alert">{error}</p>}
        <div className="inspector-actions">
          <NierButton disabled={loading} onClick={() => setListAttempt(value => value + 1)}>重试</NierButton>
          <NierButton onClick={() => {
            replaceReaderLocation(null)
            setInitialReader(null)
            setRestorePending(false)
          }}>返回 Dock</NierButton>
        </div>
      </section>
    )
  }

  if (openRegistration !== null) {
    const watchEntry =
      watch.docks.find((entry) => entry.dock === openDock) ?? null
    return (
      <section className="docks" data-testid="file-list">
        <DockBrowser
          key={openRegistration.id}
          dock={openRegistration.path}
          dockId={openRegistration.id}
          initialReader={initialReader?.dockId === openRegistration.id ? initialReader : undefined}
          active={active}
          watch={{
            entry: watchEntry,
            connection: watch.connection,
            generation: watchEntry?.generation ?? 0,
          }}
          onBack={() => {
            setOpenDock(null)
            setInitialReader(null)
            void loadOverview()
          }}
        />
      </section>
    )
  }

  const visibleDocks = normalizedQuery
    ? (docks ?? []).filter(registration => `${registration.id} ${registration.path}`.toLocaleLowerCase().includes(normalizedQuery))
    : docks ?? []
  const parent = creation?.available ? creation.parentDirectory : undefined

  return (
    <section className="docks docks--register nier-form" data-testid="file-list" aria-labelledby="dock-title">
      <header className="nier-toolbar">
        <div>
          <h1 id="dock-title"><NierTitleText>Dock</NierTitleText></h1>
          <p className="docks__intro">服务器上的工作目录，连接文件、Git 与 Agent。</p>
        </div>
        <div className="nier-toolbar-actions">
          <NierButton data-testid="register-open" disabled={busy} onClick={() => openDialog({ kind: 'register' })}>
            登记已有目录
          </NierButton>
          <NierButton
            variant="primary"
            data-testid="create-open"
            disabled={busy || !creation?.available}
            onClick={() => openDialog({ kind: 'create', parent })}
          >
            新建 Dock
          </NierButton>
        </div>
      </header>

      {creation && !creation.available && (
        <p className="dock-note" data-testid="create-unavailable" role="note">
          暂时无法新建 Dock 或创建 Worktree。{creation.reason ?? '请在 Config 中检查 docks.create_parent_directory。'}
        </p>
      )}

      {listProblem !== null && (
        <p
          className="watch-warning"
          data-testid={listProblem.kind === 'listener' ? 'watch-error' : 'watch-stale'}
          role="alert"
        >
          {listProblem.text}
        </p>
      )}

      {feedback !== null && (
        <p
          ref={feedbackRef}
          className="dock-feedback"
          data-testid="dock-feedback"
          data-kind={feedback.kind}
          role={feedback.kind === 'error' ? 'alert' : 'status'}
        >
          {feedback.text}
        </p>
      )}

      <div className="nier-sheet docks__catalog">
        <div className="docks__toolbar">
          <h2 className="docks__heading">已登记的目录 <span className="docks__count">{docks === null ? '—' : `${visibleDocks.length} / ${docks.length}`}</span></h2>
          <label className="docks__search">
            <span>查找 Dock</span>
            <input className="dock-form__input" type="search" value={query} disabled={ordering} onChange={event => setQuery(event.target.value)} placeholder="名称、ID 或路径" />
          </label>
        </div>

        {loading && docks === null && (
          <div className="docks__skeleton" data-testid="dock-loading" role="status" aria-label="正在读取 Dock 登记列表……">
            <span />
            <span />
            <span />
          </div>
        )}

        {listFailure !== null && (
          <p className="dock-error" data-testid="dock-list-error" role="alert">
            {listFailure}
          </p>
        )}

        {overview.kind === 'failed' && docks !== null && docks.length > 0 && (
          <p className="dock-error" data-testid="dock-overview-error" role="alert">
            {overview.message}
          </p>
        )}

        {docks !== null &&
          (docks.length === 0 ? (
            <p className="docks__message" data-testid="dock-empty">
              尚未登记 Dock。登记服务器上的已有目录，或新建一个工作目录。
            </p>
          ) : (
            <ul className="dock-list" data-testid="dock-list" aria-busy={ordering}>
              {visibleDocks.length === 0 && <li className="docks__message">没有匹配的目录。<NierButton onClick={() => setQuery('')}>清除搜索</NierButton></li>}
              {visibleDocks.map((registration, index) => {
                const { id, path } = registration
                const summary = overview.summaries?.get(path)
                const linked = summary?.linkedWorktree === true
                const removeLabel = linked ? '删除 Worktree' : '取消登记'
                const highlighted = location?.id === id
                return (
                  <li
                    key={id}
                    ref={highlighted ? locatedRow : undefined}
                    className="dock-item"
                    data-testid="dock-item"
                    data-dock-path={path}
                    data-dock-id={id}
                    data-highlighted={highlighted || undefined}
                  >
                    {!normalizedQuery && (
                      <DockOrderHandle id={id} index={index} disabled={!active || busy || docks.length < 2} onMove={move} />
                    )}
                    <button
                      type="button"
                      className="dock-item__open"
                      aria-label={`浏览 ${path}`}
                      title={path}
                      data-testid="open-dock"
                      disabled={busy}
                      onClick={() => { listScroll.current = window.scrollY; setOpenDock(registration) }}
                    >
                      <span className="dock-item__identity">
                        <span className="dock-item__name">{dockDisplayName(id)}</span>
                        <code>{id}</code>
                        <span className="dock-item__path">{path}</span>
                      </span>
                      <span className="dock-item__status">{badgeFor(summary)}</span>
                    </button>
                    <div className="dock-item__actions">
                      <NierButton
                        data-testid="dock-launch-agent"
                        aria-label={`从 ${path} 发起 Agent`}
                        title={`从 ${path} 发起 Agent`}
                        disabled={busy}
                        onClick={() => setAgentDock(id)}
                      >
                        发起 Agent
                      </NierButton>
                      {summary?.repository && (
                        <NierButton
                          aria-label={`创建 Worktree ${path}`}
                          title={parent ? `从 ${id} 的当前 HEAD 创建 Worktree` : '请先配置 core.roots.dock_parent'}
                          disabled={busy || !parent}
                          onClick={() => parent && openDialog({ kind: 'worktree', source: registration, parent })}
                        >
                          创建 Worktree
                        </NierButton>
                      )}
                      <NierButton
                        variant="danger"
                        aria-label={`${removeLabel} ${path}`}
                        title={`${removeLabel} ${path}`}
                        disabled={busy}
                        onClick={() => openDialog({ kind: 'remove', target: registration, linked })}
                      >
                        {removeLabel}
                      </NierButton>
                    </div>
                  </li>
                )
              })}
            </ul>
          ))}
      </div>

      {dialog && <DockDialog action={dialog} list={list} onClose={() => setDialog(null)} onDone={finishDialog} />}
      {agentDock !== null && (
        <AgentLaunchDialog dock={agentDock} onConsoleLaunched={onConsoleLaunched} onClose={() => setAgentDock(null)} />
      )}
    </section>
  )
}
