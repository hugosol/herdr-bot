import { useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import type { DockTree } from '../../controllers/dockBrowserController'
import type { ChangeDiff, DiffSide, GitComparison, GitStatus } from '../../controllers/dockGitController'
import { ComparisonBar, revisionLabel } from '../git/ComparisonBar'
import { CommitRecords } from '../git/CommitRecords'
import { DiffContent } from '../git/DiffContent'
import type { useChangeReview } from '../git/useChangeReview'
import { EditorTabs, Icon, SidebarSplitter } from './ExplorerControls'
import { ChangeTree } from './ChangeTree'

type Review = ReturnType<typeof useChangeReview>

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

type WorkspaceProps = {
  dock: string
  tree: DockTree | null
  status: GitStatus
  review: Review
  visible: boolean
  narrow: boolean
  busy: boolean
  commit: ReactNode
  sync: ReactNode
  onCompare: (next: GitComparison) => void
  onOpen: (path: string) => void
}

export function ChangeWorkspace({ dock, tree, status, review, visible, narrow, busy, commit, sync, onCompare, onOpen }: WorkspaceProps) {
  const { comparison, single, isDefault, changes, selectedChange, position, tabs, byId, preview } = review
  const [width, setWidth] = useState(288)
  const [hiddenAt, setHiddenAt] = useState<number | null>(null)
  const hidden = hiddenAt === review.reveal
  const [display, setDisplay] = useState<'tree' | 'list'>('tree')
  const [operationsAt, setOperationsAt] = useState<number | null>(null)
  const [desktopUnified, setDesktopUnified] = useState(false)
  const [mobileUnified, setMobileUnified] = useState(true)
  const [wrap, setWrap] = useState(true)
  const sidebar = useRef<HTMLElement>(null)
  const list = useRef<HTMLDivElement>(null)
  const detail = useRef<HTMLDivElement>(null)
  const mobilePanel = narrow && isDefault && operationsAt === review.reveal
  const showDetail = !narrow || (selectedChange && review.changesShowingDiff)
  const showList = narrow ? !showDetail : !hidden
  const selected = tabs.selected
  const path = selectedChange?.path
  const canOpen = useMemo(() => {
    if (!tree || !path || selectedChange?.kind === 'deleted') return false
    const parent = path.slice(0, Math.max(0, path.lastIndexOf('/')))
    return tree.directories.find(dir => dir.path === parent)?.entries.some(entry => entry.kind === 'file' && entry.path === path)
  }, [tree, path, selectedChange?.kind])

  const lastReveal = useRef(review.reveal)
  useLayoutEffect(() => {
    if (visible && showList && list.current && lastReveal.current === review.reveal) {
      list.current.scrollTop = position.current.list
    }
    lastReveal.current = review.reveal
  }, [visible, showList, mobilePanel, changes, position, review.reveal])
  useLayoutEffect(() => {
    if (visible && selected && preview && detail.current) {
      const saved = position.current.details.get(selected)
      detail.current.scrollTop = saved?.top ?? 0
      detail.current.scrollLeft = saved?.left ?? 0
    }
  }, [visible, showDetail, mobilePanel, selected, preview, position])

  function diffPane() {
    if (!selectedChange) return <div className="explorer-empty" data-testid="diff-placeholder">
      <Icon name="tree" /><p>{changes?.length ? '选择文件以查看差异' : isDefault ? '没有待提交变更' : '两个版本没有差异'}</p>
    </div>
    if (!preview) return <p className="browser-loading" data-testid="diff-loading" role="status">正在读取 diff……</p>
    if (preview.kind !== 'ok') return <p className="browser-error" data-testid="diff-error" role="alert">
      {preview.kind === 'rejected' ? preview.message : `无法确认变更 ${selectedChange.path} 的 diff 的读取结果：请求没有得到可用响应。`}
    </p>
    const diff = preview.value
    const basis = single ?? comparison
    const open = canOpen && <button type="button" className="review-action" title="在文件浏览中打开当前工作树文件"
      onClick={() => onOpen(selectedChange.path)}>{isDefault ? '打开文件' : '打开工作树文件'}</button>
    return <section className="diff" data-testid="diff-pane">
      <header className="file-view__header diff-heading">
        <code className="file-view__path" data-testid="diff-path" title={diff.oldPath ? diff.oldPath + ' → ' + diff.path : diff.path}>
          {diff.oldPath && <><s>{diff.oldPath}</s> → </>}{diff.path}
        </code>
        <span className="diff-basis" data-testid="diff-basis">
          {isDefault ? '最新本地提交 → 最终本地内容' : revisionLabel(basis.source) + ' → ' + revisionLabel(basis.target)}
        </span>
        {!diff.complete && open}
      </header>
      {diff.complete ? <DiffContent key={selected} diff={diff} narrow={narrow} actions={open}
        context={basis.target === 'worktree' ? undefined : review.context}
        options={{ unified: narrow ? mobileUnified : desktopUnified, onUnified: narrow ? setMobileUnified : setDesktopUnified, wrap, onWrap: setWrap }} />
        : <p className="file-view__limited" data-testid="diff-unavailable" role="note">{diffUnavailableReason(diff)}</p>}
    </section>
  }

  return <div className="browser-pane review-workspace" hidden={!visible}>
    <ComparisonBar dock={dock} comparison={comparison} head={status.head ?? null} onChange={onCompare} disabled={busy} />
    {single && <div className="commit-preview">
      <span>正在预览　<code>{revisionLabel(single.source)} → {revisionLabel(single.target)}</code></span>
      <button type="button" className="review-action" onClick={review.returnToComparison}>返回整体比较</button>
    </div>}
    {review.error ? <p className="browser-error" role="alert">{review.error}</p>
      : !changes ? <p className="browser-loading" role="status">正在比较版本……</p>
      : <div className="file-explorer review-layout" hidden={mobilePanel} data-testid={narrow ? 'changes-mobile' : 'changes-layout'}>
        {showList && <aside ref={sidebar} className="explorer-sidebar review-sidebar" aria-label="变更文件" style={narrow ? undefined : { width }}>
          <ChangeTree reveal={review.reveal} changes={changes} selected={selectedChange} display={display} onDisplay={setDisplay}
            collapsed={review.collapsedChanges} onCollapsed={review.setCollapsedChanges}
            onSelect={review.selectChange} onHide={narrow ? undefined : () => setHiddenAt(review.reveal)}
            scrollRef={list} onScroll={() => { if (list.current) position.current.list = list.current.scrollTop }}
            conflict={isDefault && status.conflict}
            empty={<p className="browser-empty" data-testid="changes-empty">{isDefault ? '没有待提交变更。' : '两个版本没有差异。'}</p>} />
          {!narrow && <>
            {commit}
            <SidebarSplitter sidebar={sidebar} width={width} onWidth={setWidth} label="调整变更文件栏宽度" />
          </>}
        </aside>}
        {showDetail && <div className="explorer-editor">
          {(narrow || hidden || tabs.paths.length > 0) && <div className="explorer-bar">
            {narrow ? <button type="button" title="返回变更列表" aria-label="返回变更列表" data-testid="back-to-changes-list"
              onClick={() => review.setChangesShowingDiff(false)}><Icon name="back" /></button>
              : hidden && <button type="button" title="展开变更文件栏" aria-label="展开变更文件栏" onClick={() => setHiddenAt(null)}><Icon name="tree" /></button>}
            <EditorTabs tabs={tabs} label="打开的差异" pathFor={key => byId.get(key)!.path}
              onSelect={(key, pin) => review.selectChange(byId.get(key)!, pin)} onClose={review.closeChange} />
          </div>}
          <div className="changes-detail" data-testid="changes-detail" ref={detail}
            onScroll={event => {
              if (selected && preview && visible && !mobilePanel) {
                const { scrollTop: top, scrollLeft: left } = event.currentTarget
                position.current.details.set(selected, { top, left })
              }
            }}>{diffPane()}</div>
        </div>}
      </div>}
    <CommitRecords dock={dock} comparison={comparison} narrow={narrow} previewId={single?.target ?? null} onPreview={review.previewCommit} />
    {isDefault && (narrow ? <>
      <div className="review-operations" hidden={!mobilePanel}>
        <button className="review-action" type="button" onClick={() => setOperationsAt(null)}><Icon name="back" />返回审查</button>
        {commit}{sync}
      </div>
      {!mobilePanel && <div className="review-mobile-footer">
        <span>{status.sync?.upstream?.short ?? '未配置 upstream'}</span>
        <button type="button" className="review-action" onClick={() => setOperationsAt(review.reveal)}>提交与同步</button>
      </div>}
    </> : sync)}
  </div>
}
