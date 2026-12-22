import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from 'react'

import {
  fetchTree,
  openDockRoot,
  type BrowseResult,
  type DockTree,
} from '../../controllers/dockBrowserController'
import type { ReaderLocation } from '../reader/readerLocation'
import { FileExplorer, Icon } from './FileExplorer'
import { NierButton } from '../../app/NierButton'
import { InspectorHeading } from '../../app/InspectorHeading'
import { dockDisplayName } from '../dockDisplay'
import './dockBrowser.css'
import { GitAheadIndicator } from '../git/GitAheadIndicator'
import { DiffContent } from '../git/DiffContent'
import { ComparisonBar, revisionLabel } from '../git/ComparisonBar'
import { CommitRecords } from '../git/CommitRecords'
import { useChangeReview } from '../git/useChangeReview'
import {
  DEFAULT_COMPARISON,
  type GitComparison,
  type ChangeDiff,
  type DiffSide,
  checkDockRemote,
  commitDock,
  fetchGitStatus,
  syncDock,
  type ChangeKind,
  type GitChange,
  type GitStatus,
} from '../../controllers/dockGitController'
import type { ConnectionStatus } from '../../sessions/sessionFeed'
import {
  describeWatchProblem,
  type DockWatchEntry,
} from '../dockWatch'

/** 窄屏断点：与 dockBrowser.css 的浏览器布局断点保持一致。 */
const NARROW_LAYOUT_MAX_WIDTH = 720

/** 变更视图的 Git 颜色；文件浏览视图独立展示工作树标记。 */
const CHANGE_CLASS: Record<ChangeKind, string> = {
  added: 'change-added',
  modified: 'change-modified',
  deleted: 'change-deleted',
  renamed: 'change-modified',
  conflicted: 'change-conflicted',
}

/** 给颜色补上非视觉文字，供读屏与测试使用；界面不显示 A/M/D 状态字母。 */
const CHANGE_LABEL: Record<ChangeKind, string> = {
  added: '新增',
  modified: '修改',
  deleted: '删除',
  renamed: '重命名',
  conflicted: '冲突',
}

/** 变更项身份：同一路径可能同时出现不同类别，比较时要把类别与旧路径一起纳入。 */
function changeIdentity(change: GitChange): string {
  return `${change.kind}:${change.path}<-${change.oldPath ?? ''}`
}

type ChangeDirectory = {
  name: string
  path: string
  directories: ChangeDirectory[]
  files: GitChange[]
}

function buildChangeTree(changes: GitChange[]): ChangeDirectory {
  const root: ChangeDirectory = { name: '', path: '', directories: [], files: [] }
  const directories = new Map<string, ChangeDirectory>([['', root]])
  for (const change of changes) {
    const parts = change.path.split('/')
    let parent = root
    for (const name of parts.slice(0, -1)) {
      const path = parent.path ?         `${parent.path}/${name}` : name
      let directory = directories.get(path)
      if (directory === undefined) {
        directory = { name, path, directories: [], files: [] }
        directories.set(path, directory)
        parent.directories.push(directory)
      }
      parent = directory
    }
    parent.files.push(change)
  }
  for (const directory of directories.values()) {
    directory.directories.sort((a, b) => a.name.localeCompare(b.name))
    directory.files.sort((a, b) => a.path.localeCompare(b.path))
  }
  return root
}

/** 单侧不能展示完整 diff 的原因；可展示时返回 null。 */
function diffSideProblem(side: DiffSide, label: string): string | null {
  if (side.kind === 'binary') return `${label}不可文本 diff：${side.reason}`
  if (side.kind === 'too-large') {
    return `${label}大小 ${side.size} 字节，超过预览上限 ${side.limit} 字节；未加载完整内容`
  }
  return null
}

/** 任一侧超限或二进制都不渲染完整 diff，而是明确说明限制发生在哪一侧。 */
function diffUnavailableReason(diff: ChangeDiff): string {
  const problems = [
    diffSideProblem(diff.old, '旧侧'),
    diffSideProblem(diff.new, '新侧'),
  ].filter((problem): problem is string => problem !== null)
  const detail =
    problems.length > 0
      ? problems.map((problem) => problem.replace(/。$/, '')).join('；')
      : '没有可渲染的文本内容'
  return `不可展示完整 diff：${detail}。`
}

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

/** 把非成功结果翻译成页面上的明确说明；未得到响应时不能冒充空目录或空内容。 */
function failureMessage(result: BrowseResult<unknown>, target: string): string {
  return result.kind === 'rejected'
    ? result.message
    : `无法确认 ${target} 的读取结果：请求没有得到可用响应。`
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
  const {
    changes, selectedChange, isDefault, comparison, single, position,
    changesShowingDiff, setChangesShowingDiff, collapsedChanges, setCollapsedChanges,
  } = review
  const [changesDisplay, setChangesDisplay] = useState<'tree' | 'list'>('tree')
  const changeTree = useMemo(() => buildChangeTree(changes ?? []), [changes])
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
  const changesListRef = useRef<HTMLDivElement>(null)
  const detailRef = useRef<HTMLDivElement>(null)
  const overallPageScroll = useRef<number | null>(null)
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
    setChangesDisplay('tree')
    setCollapsedChanges(new Set())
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

  // 变更列表在内部视图或窄屏 diff 往返后恢复滚动位置；列表本身不是当前事实的缓存。
  useLayoutEffect(() => {
    if (view !== 'changes') return
    if (narrow && changesShowingDiff) return
    const list = changesListRef.current
    if (list !== null) list.scrollTop = position.current.list
  }, [view, narrow, changesShowingDiff, changes, position])

  useLayoutEffect(() => {
    if (view !== 'changes') return
    if (detailRef.current) detailRef.current.scrollTop = position.current.detail
    if (!single && overallPageScroll.current !== null) {
      document.scrollingElement?.scrollTo(0, overallPageScroll.current)
      overallPageScroll.current = null
    }
  }, [view, single, position, review.preview])

  function changeComparison(next: GitComparison) {
    overallPageScroll.current = null
    review.changeComparison(next)
    setConfirmation(null)
    if (next === DEFAULT_COMPARISON) void loadGitStatus()
  }

  function rememberChangesScroll() {
    const list = changesListRef.current
    if (list) position.current.list = list.scrollTop
  }

  function selectChange(change: GitChange) {
    rememberChangesScroll()
    review.selectChange(change)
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

  function commitBar(): ReactNode {
    if (!isDefault || gitStatus === null || !gitStatus.repository) return null
    return (
      <form
        className="inspector-sheet commit-bar"
        data-testid="commit-bar"
        onSubmit={(event) => {
          event.preventDefault()
          if (commitMessage.trim() === '') {
            setCommitFeedback({ tone: 'error', text: '提交信息不能为空。' })
            return
          }
          if (canSubmitCommit) setConfirmation('commit')
        }}
      >
        <label className="commit-bar__label" htmlFor="commit-message">
          提交信息
        </label>
        <div className="commit-bar__row">
          <input
            id="commit-message"
            className="commit-bar__input"
            data-testid="commit-message"
            type="text"
            value={commitMessage}
            onChange={(event) => setCommitMessage(event.target.value)}
            autoComplete="off"
            spellCheck={false}
            disabled={commitRunning || syncRunning}
          />
          <NierButton variant="primary"
            type="submit"
            data-testid="commit-button"
            disabled={!canSubmitCommit}
          >
            {commitRunning ? '提交中……' : 'Commit'}
          </NierButton>
        </div>
        <div className="sync-bar" data-testid="sync-bar">
          <div className="sync-bar__row">
            <span className="sync-bar__upstream" data-testid="sync-upstream">
              {upstream === null ? 'upstream：未配置' : `upstream：${upstream.short}`}
            </span>
            <span
              className="sync-bar__checked"
              data-testid="remote-checked-at"
              data-checked-at={remoteCheckedAt ?? undefined}
            >
              {remoteCheckedAt === null
                ? '最近检查：尚未检查'
                : `最近检查：${new Date(remoteCheckedAt).toLocaleString()}`}
            </span>
            <NierButton
              data-testid="check-remote-button"
              disabled={!checkAvailable}
              onClick={() => void runCheckRemote()}
            >
              {remoteChecking ? '检查中……' : '检查远端'}
            </NierButton>
            {worktreeClean && (
              <NierButton variant="primary"
                data-testid="sync-button"
                data-state={syncButtonState}
                disabled={!syncAvailable}
                onClick={() => setConfirmation('sync')}
              >
                {syncRunning ? '同步中……' : syncButtonLabel}
              </NierButton>
            )}
          </div>
          <p className="sync-bar__state" data-testid="sync-state">
            {syncStateHint}
          </p>
          {syncFeedback !== null && (
            <p
              className="commit-bar__feedback"
              data-testid="sync-feedback"
              data-tone={syncFeedback.tone}
              role={syncFeedback.tone === 'success' ? 'status' : 'alert'}
            >
              {syncFeedback.text}
            </p>
          )}
        </div>
        {blockedReason !== null && (
          <p
            className="commit-bar__blocked"
            data-testid="git-blocked-reason"
            role="alert"
          >
            {blockedReason}
          </p>
        )}
        {commitAvailable && commitMessage.trim() === '' && !commitRunning && (
          <p className="commit-bar__hint" data-testid="commit-message-required">
            请输入提交信息后即可 Commit。
          </p>
        )}
        {!commitAvailable && blockedReason === null && (
          <p className="commit-bar__hint" data-testid="commit-unavailable">
            {gitStatus.pendingCount === 0
              ? '当前没有待提交变更。'
              : '当前没有可用的审查版本，无法提交。'}
          </p>
        )}
        {commitFeedback !== null && (
          <p
            className="commit-bar__feedback"
            data-testid="commit-feedback"
            data-tone={commitFeedback.tone}
            role={commitFeedback.tone === 'success' ? 'status' : 'alert'}
          >
            {commitFeedback.text}
          </p>
        )}
      </form>
    )
  }

  function changeRow(change: GitChange): ReactNode {
    const selected = selectedChange !== null &&
      changeIdentity(selectedChange) === changeIdentity(change)
    const name = changesDisplay === 'tree' ? change.path.split('/').pop() : change.path
    return (
      <li key={changeIdentity(change)} className="change-item">
        <button
          type="button"
          className={['change-row', CHANGE_CLASS[change.kind], selected ? 'is-selected' : ''].filter(Boolean).join(' ')}
          data-testid={`change:${change.path}`}
          data-change={change.kind}
          aria-current={selected ? 'true' : undefined}
          aria-label={`${change.path}：${CHANGE_LABEL[change.kind]}`}
          title={change.path}
          onClick={() => selectChange(change)}
        >
          <code className="change-row__path">
            {change.kind === 'renamed' && change.oldPath !== undefined ? (
              <>
                <span className="change-row__old">{change.oldPath}</span>
                <span aria-hidden="true"> → </span>
                <span>{name}</span>
              </>
            ) : name}
          </code>
          {change.kind === 'renamed' && <span className="change-row__note">重命名</span>}
          {change.kind === 'conflicted' && <span className="change-row__warning">冲突</span>}
        </button>
      </li>
    )
  }

  function changeTreeRows(directory: ChangeDirectory): ReactNode {
    return (
      <>
        {directory.directories.map((child) => {
          const expanded = !collapsedChanges.has(child.path)
          return (
            <li key={child.path} className="change-item">
              <button
                type="button"
                className="change-row change-directory"
                aria-label={`目录 ${child.path}`}
                aria-expanded={expanded}
                onClick={() => setCollapsedChanges((current) => {
                  const next = new Set(current)
                  if (next.has(child.path)) next.delete(child.path)
                  else next.add(child.path)
                  return next
                })}
              >
                <span aria-hidden="true">{expanded ? '▾' : '▸'}</span>
                <span className="change-row__path">{child.name}</span>
              </button>
              {expanded && <ul className="change-list inspector-branch">{changeTreeRows(child)}</ul>}
            </li>
          )
        })}
        {directory.files.map(changeRow)}
      </>
    )
  }

  function changesList(): ReactNode {
    if (!gitStatus || !changes) return null
    return (
      <section className="changes" data-testid="changes-view">
        <div className="changes-display" role="group" aria-label="变更文件显示方式">
          <NierButton aria-pressed={changesDisplay === 'tree'} onClick={() => setChangesDisplay('tree')}>树形</NierButton>
          <NierButton aria-pressed={changesDisplay === 'list'} onClick={() => setChangesDisplay('list')}>列表</NierButton>
        </div>
        {isDefault && gitStatus.conflict && (
          <p className="change-conflict-warning" data-testid="conflict-warning" role="alert">
            存在冲突文件：冲突不是普通修改，请先在外部工具中解决。
          </p>
        )}
        {changes.length === 0 ? (
          <p className="browser-empty" data-testid="changes-empty">
            {isDefault ? '没有待提交变更。' : '两个版本没有差异。'}
          </p>
        ) : (
          <ul className="change-list" data-testid="change-list">
            {changesDisplay === 'tree' ? changeTreeRows(changeTree) : changes.map(changeRow)}
          </ul>
        )}
      </section>
    )
  }

  function diffBody(diff: ChangeDiff): ReactNode {
    // 固定版本的上下文随阅读位置保留，工作树的内容则可能随时变化。
    return <DiffContent key={diff.path} diff={diff} narrow={narrow}
      context={comparison.target === 'worktree' ? undefined : review.context} />
  }

  function diffPane(): ReactNode {
    if (selectedChange === null) {
      return (
        <p className="browser-placeholder" data-testid="diff-placeholder">
          {isDefault ? '选择变更以审查从最新本地提交到最终本地内容的差异。' : '选择文件以审查两个版本的差异。'}
        </p>
      )
    }
    const { preview } = review
    if (!preview) {
      return (
        <p className="browser-loading" data-testid="diff-loading" role="status">
          正在读取 diff……
        </p>
      )
    }
    if (preview.kind !== 'ok') {
      return (
        <p className="browser-error" data-testid="diff-error" role="alert">
          {failureMessage(preview, `变更 ${selectedChange.path} 的 diff`)}
        </p>
      )
    }
    const changeDiff = preview.value
    const basis = single ?? comparison

    return (
      <section className="diff" data-testid="diff-pane">
        <header className="inspector-bar file-view__header">
          <code className="file-view__path" data-testid="diff-path">
            {changeDiff.oldPath !== undefined ? (
              <>
                <span className="change-row__old">{changeDiff.oldPath}</span>
                <span aria-hidden="true"> → </span>
                <span>{changeDiff.path}</span>
              </>
            ) : (
              changeDiff.path
            )}
          </code>
          <span className="file-view__size" data-testid="diff-basis">
            {isDefault ? '最新本地提交 → 最终本地内容' : revisionLabel(basis.source) + ' → ' + revisionLabel(basis.target)}
          </span>
        </header>
        {changeDiff.complete ? (
          diffBody(changeDiff)
        ) : (
          <p className="file-view__limited" data-testid="diff-unavailable" role="note">
            {diffUnavailableReason(changeDiff)}
          </p>
        )}
      </section>
    )
  }

  function changesView(): ReactNode {
    if (gitStatus === null) {
      return (
        <p className="browser-loading" data-testid="git-status-loading" role="status">
          正在读取 Git 状态……
        </p>
      )
    }
    if (!gitStatus.repository) return null
    if (review.error) return <p className="browser-error" role="alert">{review.error}</p>
    if (!changes) return <p className="browser-loading" role="status">正在比较版本……</p>

    if (narrow) {
      if (changesShowingDiff && selectedChange !== null) {
        return (
          <div className="browser-mobile" data-testid="changes-mobile">
            <NierButton
              className="browser-mobile__back"
              data-testid="back-to-changes-list"
              onClick={() => setChangesShowingDiff(false)}
            >
              <span aria-hidden="true">←</span> 返回变更列表
            </NierButton>
            {diffPane()}
            {commitBar()}
          </div>
        )
      }
      return (
        <div className="browser-mobile" data-testid="changes-mobile">
          {commitBar()}
          <div
            className="inspector-sheet browser-mobile__list"
            data-testid="changes-list-scroll"
            ref={changesListRef}
            onScroll={rememberChangesScroll}
          >
            {changesList()}
          </div>
        </div>
      )
    }

    return (
      <>
        {commitBar()}
        <div className="inspector-sheet changes-layout" data-testid="changes-layout">
          <div
            className="changes-list"
            data-testid="changes-list-scroll"
            ref={changesListRef}
            onScroll={rememberChangesScroll}
          >
            {changesList()}
          </div>
          <div className="changes-detail" data-testid="changes-detail" ref={detailRef}
            onScroll={event => { position.current.detail = event.currentTarget.scrollTop }}>
            {diffPane()}
          </div>
        </div>
      </>
    )
  }

  return (
    <section className="inspector browser" data-testid="dock-browser" data-view={view}>
      {view === 'browse' ? (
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
      ) : <InspectorHeading title={dockDisplayName(dockId)} meta={<>
        <code data-testid="browser-dock">{dock}</code>
        {gitStatus?.repository && (
          <span className="browser-branch" data-testid="browser-branch">
            分支：{gitStatus.branch ?? (gitStatus.detached ? 'HEAD（已分离）' : '未知')}{' '}
            <GitAheadIndicator sync={gitStatus.sync} />
          </span>
        )}
      </>}>
        <NierButton data-testid="back-to-docks" onClick={onBack}>
          <span aria-hidden="true">←</span> 返回 Dock 列表
        </NierButton>
        <NierButton data-testid="browser-refresh" onClick={() => void refresh()} disabled={refreshing}>
          {refreshing ? '刷新中……' : '刷新'}
        </NierButton>
      </InspectorHeading>}
      {view === 'browse' && openError && <p role="alert" className="browser-error">{openError}</p>}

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
          treeError={tree && tree.kind !== 'ok' ? failureMessage(tree, '完整目录树') : null}
          changes={gitStatus?.changes ?? []} />
      </div>

      {gitStatus?.repository && (
        <div className="browser-pane" hidden={view !== 'changes'}>
          <ComparisonBar dock={dock} comparison={comparison} head={gitStatus.head ?? null} onChange={changeComparison}
            disabled={commitRunning || syncRunning || confirmation !== null} />
          <CommitRecords dock={dock} comparison={comparison} previewId={single?.target ?? null}
            onPreview={record => {
              if (!single) {
                rememberChangesScroll()
                if (detailRef.current) position.current.detail = detailRef.current.scrollTop
                overallPageScroll.current = document.scrollingElement?.scrollTop ?? null
              }
              review.previewCommit(record)
            }} />
          {single && (
            <div className="commit-preview">
              <span>正在预览　<code>{revisionLabel(single.source)} → {revisionLabel(single.target)}</code></span>
              <NierButton variant="quiet" onClick={review.returnToComparison}>返回整体比较</NierButton>
            </div>
          )}
          {changesView()}
        </div>
      )}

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
