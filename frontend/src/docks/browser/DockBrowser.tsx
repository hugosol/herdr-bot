import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from 'react'

import {
  fetchTree,
  openDockRoot,
  type BrowseResult,
  type DockTree,
} from '../../controllers/dockBrowserController'
import type { ReaderLocation } from '../reader/readerLocation'
import { FileExplorer, type FileNavigation } from './FileExplorer'
import { Icon } from './ExplorerControls'
import { ChangeWorkspace } from './ChangeWorkspace'
import { NierButton } from '../../app/NierButton'
import { dockDisplayName } from '../dockDisplay'
import './dockBrowser.css'
import { GitAheadIndicator } from '../git/GitAheadIndicator'
import { useChangeReview } from '../git/useChangeReview'
import {
  DEFAULT_COMPARISON,
  type GitComparison,
  checkDockRemote,
  commitDock,
  fetchGitStatus,
  syncDock,
  type GitStatus,
} from '../../controllers/dockGitController'
import type { ConnectionStatus } from '../../sessions/sessionFeed'
import {
  describeWatchProblem,
  type DockWatchEntry,
} from '../dockWatch'

/** 窄屏断点：与 dockBrowser.css 的浏览器布局断点保持一致。 */
const NARROW_LAYOUT_MAX_WIDTH = 720

function useNarrowLayout(): boolean {
  const [narrow, setNarrow] = useState(() => window.innerWidth <= NARROW_LAYOUT_MAX_WIDTH)
  useEffect(() => {
    const update = () => setNarrow(window.innerWidth <= NARROW_LAYOUT_MAX_WIDTH)
    update()
    window.addEventListener('resize', update)
    return () => window.removeEventListener('resize', update)
  }, [])
  return narrow
}

type GitAction = 'commit' | 'sync'

function GitConfirmation({ action, disabled, onCancel, onConfirm }: {
  action: GitAction
  disabled: boolean
  onCancel: () => void
  onConfirm: () => void
}) {
  const dialog = useRef<HTMLDialogElement>(null)
  const label = action === 'commit' ? '确认提交' : '确认同步'
  useLayoutEffect(() => {
    const element = dialog.current!
    element.showModal()
    return () => element.close()
  }, [])

  return (
    <dialog ref={dialog} className="dock-modal--native nier-sheet git-confirm"
      data-testid={`${action}-confirm-dialog`} aria-label={label} aria-describedby="git-confirm-question"
      onCancel={event => { event.preventDefault(); onCancel() }}>
      <p id="git-confirm-question">{action === 'commit'
        ? '确认提交当前审查版本中的全部待提交变更？'
        : '确认按当前分支的既有 upstream 检查远端、拉取并在需要时推送？'}</p>
      <div className="dock-dialog__actions">
        <NierButton data-testid={`${action}-cancel`} onClick={onCancel}>取消</NierButton>
        <NierButton variant="primary" data-testid={`${action}-confirm`} disabled={disabled} onClick={onConfirm}>
          {label}
        </NierButton>
      </div>
    </dialog>
  )
}

/** 文件浏览与变更审查共用 Dock 和 Git 状态，文件快照只在打开和手动刷新时重读。 */
export function DockBrowser({
  dock,
  dockId,
  initialReader,
  active,
  watch,
  onBack,
}: {
  dock: string
  dockId: string
  initialReader?: ReaderLocation
  active: boolean
  watch?: {
    entry: DockWatchEntry | null
    connection: ConnectionStatus
    generation: number
  }
  onBack: () => void
}) {
  const [tree, setTree] = useState<BrowseResult<DockTree> | null>(null)
  const [opening, setOpening] = useState(false)
  const [openError, setOpenError] = useState<string | null>(null)
  const [refreshing, setRefreshing] = useState(false)
  // 进入 Dock 时预读整棵目录树；展开目录只切换显示，不再等待网络。
  const [treeLoading, setTreeLoading] = useState(false)
  // Git 状态与内部视图：普通目录只有浏览，不会出现变更视图或分支信息。
  const [gitStatus, setGitStatus] = useState<GitStatus | null>(null)
  const [gitError, setGitError] = useState<string | null>(null)
  const [view, setView] = useState<'browse' | 'changes'>('browse')
  const review = useChangeReview(dock, gitStatus)
  const { changes, isDefault, setChangesShowingDiff } = review
  const navigation = useRef<FileNavigation>(null)
  const [commitCollapsed, setCommitCollapsed] = useState(false)
  // 提交信息属于当前页面：内部视图与顶层 tab 往返都保持，整页刷新才丢弃。
  const [commitMessage, setCommitMessage] = useState('')
  const [confirmation, setConfirmation] = useState<GitAction | null>(null)
  const [commitRunning, setCommitRunning] = useState(false)
  // 提交反馈只描述这一次请求的归宿；成功、明确拒绝与观察中断必须分开。
  const [commitFeedback, setCommitFeedback] = useState<
    { tone: 'success' | 'error' | 'unconfirmed'; text: string } | null
  >(null)
  // 远端检查与同步：检查是可重复的显式读取；同步只发送一次写请求，确认后才能发起。
  const [manualRemoteChecking, setRemoteChecking] = useState(false)
  const remoteChecking = manualRemoteChecking || (gitStatus?.sync?.remoteChecking ?? false)
  const [syncRunning, setSyncRunning] = useState(false)
  const [syncFeedback, setSyncFeedback] = useState<
    { tone: 'success' | 'error' | 'unconfirmed'; text: string } | null
  >(null)

  const narrow = useNarrowLayout()
  const watchGeneration = watch?.generation ?? 0
  const watchProblem = describeWatchProblem(
    watch?.connection ?? 'live',
    watch?.entry ?? null,
  )
  const gitSequence = useRef(0)
  // 整树预读的代际：切换 Dock 时，旧请求返回后不得补写新树。
  const treeRun = useRef(0)
  // 同一时刻只跑一轮整树扫描；扫描期间的刷新合并为结束后的一次补跑，避免反复从头开始。
  const treeInFlight = useRef<Promise<void> | null>(null)
  const treeReloadRequested = useRef(false)
  const activePreviously = useRef(active)
  const seenWatchGeneration = useRef(watchGeneration)
  // 异步写操作返回时只更新仍属于同一个 Dock 的页面；切换 Dock 不能把旧结果贴到新目录。
  const dockRef = useRef(dock)
  dockRef.current = dock

  /**
   * 一次读取完整目录树。
   *
   * 后端在 Git Dock 中已经按 Git 原生忽略规则过滤；这里只替换前端快照。
   * 同一时间只跑一次请求，扫描期间收到的刷新合并为结束后的一次补跑。
   */
  const loadEntireTree = useCallback(async () => {
    if (treeInFlight.current !== null) {
      treeReloadRequested.current = true
      return treeInFlight.current
    }

    const scanTree = async (run: number) => {
      const result = await fetchTree(dock)
      if (treeRun.current !== run || dockRef.current !== dock) return

      setTree(result)
    }

    const promise = (async () => {
      setTreeLoading(true)
      while (true) {
        treeReloadRequested.current = false
        const run = treeRun.current + 1
        treeRun.current = run
        await scanTree(run)
        if (treeRun.current !== run) break
        if (!treeReloadRequested.current) break
      }
    })()

    treeInFlight.current = promise
    const settle = () => {
      if (treeInFlight.current !== promise) return
      treeInFlight.current = null
      setTreeLoading(false)
    }
    void promise.then(settle, settle)
    return promise
  }, [dock])

  async function showRoot() {
    setOpening(true)
    setOpenError(null)
    const result = await openDockRoot(dockId)
    setOpening(false)
    if (result.kind !== 'ok') {
      setOpenError(result.kind === 'rejected' ? result.message : '无法确认是否已打开本地目录。')
    }
  }

  const loadGitStatus = useCallback(async (forceRefresh = false) => {
    const sequence = gitSequence.current + 1
    gitSequence.current = sequence
    const result = await fetchGitStatus(dock, forceRefresh)
    if (gitSequence.current !== sequence) return
    if (result.kind === 'ok') {
      setGitStatus(result.value)
      setGitError(null)
      if (!result.value.repository) {
        setView('browse')
        setChangesShowingDiff(false)
      }
    } else {
      // 读取失败时清除旧状态：不能把上一次的分支或「没有变更」继续显示成当前事实。
      setGitStatus(null)
      setGitError(
        result.kind === 'rejected'
          ? result.message
          : '无法确认 Git 状态：请求没有得到可用响应。',
      )
      setView('browse')
      setChangesShowingDiff(false)
    }
  }, [dock])

  async function refresh(forceRefresh = true) {
    setRefreshing(true)
    await Promise.all([loadEntireTree(), loadGitStatus(forceRefresh)])
    review.refreshComparison()
    setRefreshing(false)
  }

  // 打开 Dock（或切换 Dock）时读取一次完整目录树，并清空上一份临时浏览状态。
  useEffect(() => {
    // 切换 Dock 时立即作废旧代际；新 Dock 另起一轮，不复用旧树的尾随刷新。
    treeRun.current += 1
    treeInFlight.current = null
    treeReloadRequested.current = false
    setTree(null)
    setOpenError(null)
    setGitStatus(null)
    setGitError(null)
    setView('browse')
    setChangesShowingDiff(false)
    setCommitCollapsed(false)
    setCommitMessage('')
    setConfirmation(null)
    setCommitRunning(false)
    setCommitFeedback(null)
    setRemoteChecking(false)
    setSyncRunning(false)
    setSyncFeedback(null)
    void loadEntireTree()
    void loadGitStatus()
  }, [dock, loadEntireTree, loadGitStatus])

  // 从其他顶层 tab 回到 Dock 入口时只更新 Git 状态；完整目录树仅由手动刷新重读。
  useEffect(() => {
    if (active && !activePreviously.current) {
      void loadGitStatus()
    }
    activePreviously.current = active
  }, [active, loadGitStatus])

  // 文件事件只更新 Git 状态，不自动重读目录树；需要新的目录快照时由用户按刷新。
  useEffect(() => {
    if (watchGeneration === seenWatchGeneration.current) return
    seenWatchGeneration.current = watchGeneration
    void loadGitStatus()
  }, [watchGeneration, loadGitStatus])

  function changeComparison(next: GitComparison) {
    review.changeComparison(next)
    setConfirmation(null)
    if (next === DEFAULT_COMPARISON) void loadGitStatus()
  }

  const blockedReason =
    gitStatus?.blockedReason ??
    (gitStatus?.detached
      ? '当前处于 detached HEAD：普通 Commit 不可用。'
      : gitStatus?.conflict
        ? '存在未解决的冲突文件：请在外部工具解决冲突后再试。'
        : null)
  const commitAvailable =
    isDefault &&
    gitStatus !== null &&
    gitStatus.repository &&
    !gitStatus.detached &&
    !blockedReason &&
    gitStatus.pendingCount > 0 &&
    gitStatus.reviewToken !== undefined
  const canSubmitCommit =
    commitAvailable &&
    commitMessage.trim() !== '' &&
    !commitRunning &&
    !remoteChecking &&
    !syncRunning

  // 远端事实只来自后端返回的最近已知状态；未检查、未知 ahead/behind 分别给出原因，不把缓存说成实时。
  const sync = gitStatus?.sync
  const upstream = sync?.upstream ?? null
  const remoteCheckedAt = sync?.remoteCheckedAt ?? null
  const syncCounts =
    sync !== undefined && sync.ahead !== null && sync.behind !== null
      ? { ahead: sync.ahead, behind: sync.behind }
      : null
  const worktreeClean =
    gitStatus !== null && gitStatus.repository && gitStatus.pendingCount === 0
  const checkAvailable =
    isDefault &&
    gitStatus !== null &&
    gitStatus.repository &&
    upstream !== null &&
    !remoteChecking &&
    !syncRunning
  let syncButtonLabel = 'Sync'
  let syncStateHint: string
  if (blockedReason !== null) {
    syncStateHint = blockedReason
  } else if (!worktreeClean) {
    syncStateHint = '工作树有未提交变更：Sync 只对干净工作树可用。'
  } else if (upstream === null) {
    syncStateHint =
      '当前分支没有 upstream：Sync 不可用；本功能不会配置 upstream 或发布分支。'
  } else if (remoteCheckedAt === null || syncCounts === null) {
    syncStateHint = '远端尚未检查：请先检查远端；Sync 前必定重新检查。'
  } else if (syncCounts.ahead === 0 && syncCounts.behind === 0) {
    syncButtonLabel = '已同步'
    syncStateHint = '最近已知远端状态与本地一致，当前没有需要同步的提交。'
  } else {
    syncStateHint = `待拉取 ${syncCounts.behind} 个提交，待推送 ${syncCounts.ahead} 个提交。`
  }
  const syncAvailable =
    isDefault &&
    worktreeClean &&
    upstream !== null &&
    remoteCheckedAt !== null &&
    syncCounts !== null &&
    (syncCounts.ahead > 0 || syncCounts.behind > 0) &&
    blockedReason === null &&
    !remoteChecking &&
    !syncRunning
  const syncButtonState =
    remoteChecking ||
    !worktreeClean ||
    upstream === null ||
    remoteCheckedAt === null ||
    syncCounts === null ||
    blockedReason !== null
      ? 'disabled'
      : syncCounts.ahead === 0 && syncCounts.behind === 0
        ? 'synced'
        : 'ready'

  /**
   * 确认后只发送一次提交请求。
   *
   * 成功、明确拒绝与观察中断分别呈现；每一种归宿结束后都重新读取当前事实，但绝不自动重发写入。
   */
  async function runCommit() {
    setConfirmation(null)
    const token = gitStatus?.reviewToken
    if (!commitAvailable || token === undefined || commitMessage.trim() === '') {
      setCommitFeedback({ tone: 'error', text: '提交信息不能为空。' })
      return
    }

    setCommitRunning(true)
    setCommitFeedback(null)
    const submitted = commitMessage
    const result = await commitDock(dock, submitted, token)
    setCommitRunning(false)

    if (result.kind === 'ok') {
      setCommitFeedback({
        tone: 'success',
        text: `已提交 ${result.value.commit.slice(0, 8)}：${result.value.message}`,
      })
    } else if (result.kind === 'rejected') {
      setCommitFeedback({
        tone: 'error',
        text:
          result.code === 'review-invalid'
            ? `${result.message} 提交信息已保留，请重新审查后再次确认。`
            : result.message,
      })
    } else {
      setCommitFeedback({
        tone: 'unconfirmed',
        text:
          '未确认：没有收到提交响应，提交可能已经执行；页面不会自动重试，已按实际仓库状态刷新。',
      })
    }
    // 拒绝、失败或断线后都用当前事实刷新；不能把旧审查状态继续当成结果。
    await refresh(false)
  }

  /**
   * 主动检查远端：只发送一次请求。成功时用服务端刚读取的事实替换当前状态，并显示真实检查时间；
   * 明确拒绝原样显示 Git 诊断；观察中断显示未确认并重新读取实际状态，绝不自动重试。
   */
  async function runCheckRemote() {
    if (!checkAvailable) return
    const target = dock
    setRemoteChecking(true)
    setSyncFeedback(null)
    const result = await checkDockRemote(target)
    if (dockRef.current !== target) return
    setRemoteChecking(false)

    if (result.kind === 'ok') {
      setGitStatus(result.value)
      setGitError(null)
      const facts = result.value.sync
      setSyncFeedback({
        tone: 'success',
        text: `远端已检查：待拉取 ${facts?.behind ?? 0} 个提交，待推送 ${facts?.ahead ?? 0} 个提交。`,
      })
      return
    }
    if (result.kind === 'rejected') {
      setSyncFeedback({ tone: 'error', text: result.message })
    } else {
      setSyncFeedback({
        tone: 'unconfirmed',
        text:
          '未确认：没有收到远端检查结果；页面不会自动重试，已重新读取本地可见的实际状态。',
      })
    }
    await loadGitStatus()
  }

  /**
   * 确认后只发送一次同步请求。
   *
   * 成功、明确拒绝与观察中断分别呈现；每一种归宿结束后都重新读取当前事实，但绝不自动重发写入。
   */
  async function runSync() {
    setConfirmation(null)
    if (!syncAvailable) return
    const target = dock
    setSyncRunning(true)
    setSyncFeedback(null)
    const result = await syncDock(target)
    if (dockRef.current !== target) return
    setSyncRunning(false)

    if (result.kind === 'ok') {
      setSyncFeedback({
        tone: 'success',
        text: `已同步（${result.value.upstream.short}）：拉取 ${result.value.pulled} 个提交，推送 ${result.value.pushed} 个提交。`,
      })
    } else if (result.kind === 'rejected') {
      setSyncFeedback({ tone: 'error', text: result.message })
    } else {
      setSyncFeedback({
        tone: 'unconfirmed',
        text:
          '未确认：没有收到同步响应，同步可能已经执行；页面不会自动重试，已按实际仓库状态刷新。',
      })
    }
    // 拒绝、失败或断线后都用当前事实刷新；不能把确认前的状态继续当成结果。
    await refresh(false)
  }

  function commitPanel() {
    if (!isDefault || !gitStatus?.repository) return null
    return <form className="commit-bar" data-testid="commit-bar" onSubmit={event => {
      event.preventDefault()
      if (canSubmitCommit) setConfirmation('commit')
    }}>
      {!worktreeClean && <button type="button" className="review-action commit-toggle" aria-expanded={!commitCollapsed}
        onClick={() => setCommitCollapsed(value => !value)}>
        提交信息 <span aria-hidden="true">{commitCollapsed ? '▸' : '▾'}</span>
      </button>}
      <div className="commit-editor" hidden={worktreeClean || commitCollapsed}>
        <textarea aria-label="提交信息" data-testid="commit-message" rows={3} value={commitMessage}
          placeholder="输入提交信息…" onChange={event => setCommitMessage(event.target.value)}
          autoComplete="off" spellCheck={false} disabled={commitRunning || syncRunning || worktreeClean} />
        <button className="review-action review-primary" type="submit" data-testid="commit-button" disabled={!canSubmitCommit}>
          {commitRunning ? '提交中……' : '提交全部变更（' + gitStatus.pendingCount + '）'}
        </button>
        {commitAvailable && !commitMessage.trim() && !commitRunning &&
          <p data-testid="commit-message-required">请输入提交信息后即可提交。</p>}
      </div>
      {!commitAvailable && !blockedReason && <p className="commit-bar__hint" data-testid="commit-unavailable">
        {worktreeClean ? '当前没有待提交变更。' : '当前没有可用的审查版本，无法提交。'}
      </p>}
      {commitFeedback && <p className="commit-bar__feedback" data-testid="commit-feedback" data-tone={commitFeedback.tone}
        role={commitFeedback.tone === 'success' ? 'status' : 'alert'}>{commitFeedback.text}</p>}
    </form>
  }

  function syncPanel() {
    if (!isDefault || !gitStatus?.repository) return null
    return <footer className="sync-bar" data-testid="sync-bar">
      <div className="sync-bar__row">
        <span data-testid="sync-upstream" title={upstream?.short}><Icon name="branch" /> {upstream?.short ?? 'upstream：未配置'}</span>
        {syncCounts && <span className="sync-counts">↑ {syncCounts.ahead}　↓ {syncCounts.behind}</span>}
        <button type="button" className="review-action" data-testid="check-remote-button" disabled={!checkAvailable} onClick={runCheckRemote}>
          {remoteChecking ? '检查中……' : '检查远端'}
        </button>
        {worktreeClean && <button type="button" className="review-action review-primary" data-testid="sync-button"
          data-state={syncButtonState} disabled={!syncAvailable} onClick={() => setConfirmation('sync')}>
          {syncRunning ? '同步中……' : syncButtonLabel}
        </button>}
        <span className="sync-bar__state" data-testid="sync-state" title={syncStateHint}>
          {blockedReason ? <span data-testid="git-blocked-reason">{blockedReason}</span> : syncStateHint}
        </span>
        <time data-testid="remote-checked-at" data-checked-at={remoteCheckedAt ?? undefined}>
          最近检查：{remoteCheckedAt === null ? '尚未检查' : new Date(remoteCheckedAt).toLocaleString()}
        </time>
      </div>
      {syncFeedback && <p className="commit-bar__feedback" data-testid="sync-feedback" data-tone={syncFeedback.tone}
        role={syncFeedback.tone === 'success' ? 'status' : 'alert'}>{syncFeedback.text}</p>}
    </footer>
  }

  return (
    <section className="inspector browser" data-testid="dock-browser" data-view={view}>
      <header className="explorer-heading">
          <button type="button" data-testid="back-to-docks" title="返回 Dock 列表" aria-label="返回 Dock 列表" onClick={onBack}>
            <Icon name="back" />
          </button>
          <div className="explorer-heading__title">
            <h1 title={dockId}>{dockDisplayName(dockId)}</h1>
            <code title={dock} data-testid="browser-dock">{dock}</code>
          </div>
          {gitStatus?.repository && (
            <span className="browser-branch" data-testid="browser-branch">
              <Icon name="branch" /><span>分支：{gitStatus.branch ?? (gitStatus.detached ? 'HEAD（已分离）' : '未知')}</span>
              <GitAheadIndicator sync={gitStatus.sync} />
            </span>
          )}
          <div className="explorer-heading__actions">
            {tree?.kind === 'ok' && tree.value.canOpenRoot === true && (
              <button type="button" aria-label="打开本地目录" title="打开本地目录" onClick={showRoot} disabled={opening}>
                <Icon name="folder" /><span>打开本地目录</span>
              </button>
            )}
            <button type="button" data-testid="browser-refresh" title="刷新" aria-label="刷新" onClick={() => void refresh()} disabled={refreshing}>
              <Icon name="refresh" /><span>{refreshing ? '刷新中……' : '刷新'}</span>
            </button>
          </div>
        </header>
      {openError && <p role="alert" className="browser-error">{openError}</p>}

      {(view === 'browse' || isDefault) && remoteChecking && (
        <p className="sync-bar__state" data-testid="remote-checking" role="status">
          正在后台检查远端；可以离开此页面，检查结果会自动更新。
        </p>
      )}
      {(view === 'browse' || isDefault) && !remoteChecking && sync?.remoteCheckError != null && (
        <p
          className="commit-bar__feedback"
          data-testid="remote-check-error"
          data-tone="error"
          role="alert"
        >
          远端检查失败：{sync.remoteCheckError}；提交数量仍为本地已知状态。
        </p>
      )}

      {watchProblem !== null && (
        <p
          className="watch-warning"
          data-testid={watchProblem.kind === 'listener' ? 'watch-error' : 'watch-stale'}
          role="alert"
        >
          {watchProblem.text}
        </p>
      )}

      {gitError !== null && (
        <p className="browser-error" data-testid="git-status-error" role="alert">
          {gitError}
        </p>
      )}

      {gitStatus?.repository && (view === 'browse' || isDefault) && blockedReason !== null && (
        <p
          className="browser-error"
          data-testid="git-blocked-reason-summary"
          role="alert"
        >
          {blockedReason}
        </p>
      )}

      {/* Git Dock 才有的内部子 tab；普通目录只保留浏览，不出现空的变更入口。 */}
      {gitStatus?.repository && (
        <div className="browser-views" role="tablist" aria-label="Dock 视图">
          <button
            type="button"
            role="tab"
            className={view === 'browse' ? 'browser-view is-active' : 'browser-view'}
            aria-selected={view === 'browse'}
            data-testid="browser-view-browse"
            onClick={() => setView('browse')}
          >
            文件浏览
          </button>
          <button
            type="button"
            role="tab"
            className={view === 'changes' ? 'browser-view is-active' : 'browser-view'}
            aria-selected={view === 'changes'}
            data-testid="browser-view-changes"
            onClick={() => {
              if (view !== 'changes' && isDefault) void loadGitStatus()
              setView('changes')
            }}
          >
            变更{changes ? `（${changes.length}）` : ''}
          </button>
        </div>
      )}

      {/* 浏览与变更两个内部视图都保持挂载，只切换可见性：切走再切回时选择、展开与滚动位置
          仍由同一个组件实例持有，不因重新挂载而丢失。 */}
      <div className="browser-pane file-workspace" hidden={view !== 'browse'}>
        {treeLoading && <p className="browser-loading" data-testid="tree-loading" role="status">正在加载完整目录树……</p>}
        <FileExplorer key={dock} dock={dock} dockId={dockId} narrow={narrow} initialReader={initialReader}
          tree={tree?.kind === 'ok' ? tree.value : null}
          treeError={!tree || tree.kind === 'ok' ? null : tree.kind === 'rejected'
            ? tree.message : '无法确认完整目录树的读取结果：请求没有得到可用响应。'}
          changes={gitStatus?.changes ?? []} navigation={navigation} onReview={change => {
            review.changeComparison(DEFAULT_COMPARISON, change)
            setView('changes')
            void loadGitStatus()
          }} />
      </div>

      {gitStatus?.repository && <ChangeWorkspace
        visible={view === 'changes'} narrow={narrow} dock={dock} status={gitStatus} review={review}
        tree={tree?.kind === 'ok' ? tree.value : null} busy={commitRunning || syncRunning || confirmation !== null}
        onCompare={changeComparison} commit={commitPanel()} sync={syncPanel()}
        onOpen={path => {
          navigation.current?.open(path)
          setView('browse')
        }} />}

      {isDefault && confirmation && (
        <GitConfirmation
          action={confirmation}
          disabled={confirmation === 'sync' && !syncAvailable}
          onCancel={() => setConfirmation(null)}
          onConfirm={confirmation === 'commit' ? runCommit : runSync}
        />
      )}

    </section>
  )
}
