import { useMemo, type Dispatch, type ReactNode, type RefObject, type SetStateAction } from 'react'
import type { GitChange } from '../../controllers/dockGitController'
import { changeIdentity } from '../git/useChangeReview'
import {
  ancestorPaths, changeLabels, DirectoryRow, fileName, FileRow, FileSearch, toggleDirectory, TreeIcon, TreeToolbar,
  useTreeNavigation,
} from './ProjectTree'

type ChangeTreeProps = {
  changes: GitChange[]
  selected: GitChange | null
  display: 'tree' | 'list'
  onDisplay: (mode: 'tree' | 'list') => void
  collapsed: Set<string>
  onCollapsed: Dispatch<SetStateAction<Set<string>>>
  onSelect: (change: GitChange, pin?: boolean) => void
  onHide?: () => void
  scrollRef: RefObject<HTMLDivElement | null>
  onScroll: () => void
  conflict: boolean
  empty?: ReactNode
  reveal?: number
}

type ChangeDirectory = {
  path: string
  directories: ChangeDirectory[]
  files: GitChange[]
}

// 只从比较结果建树，不能用当前工作树过滤删除项、历史路径或同路径的不同变更。
function buildChangeTree(changes: GitChange[]) {
  const root: ChangeDirectory = { path: '', directories: [], files: [] }
  const directories = new Map<string, ChangeDirectory>()
  for (const change of changes) {
    let parent = root
    for (const path of ancestorPaths(change.path)) {
      let directory = directories.get(path)
      if (!directory) {
        directory = { path, directories: [], files: [] }
        directories.set(path, directory)
        parent.directories.push(directory)
      }
      parent = directory
    }
    parent.files.push(change)
  }
  function sort(directory: ChangeDirectory) {
    directory.directories.sort((a, b) => a.path.localeCompare(b.path))
    directory.files.sort((a, b) => a.path.localeCompare(b.path))
  }
  sort(root)
  directories.forEach(sort)
  return { root, directories }
}

export function ChangeTree({ changes, selected, display, onDisplay, collapsed, onCollapsed, onSelect, onHide,
  scrollRef, onScroll, conflict, empty, reveal }: ChangeTreeProps) {
  const tree = useMemo(() => display === 'tree' ? buildChangeTree(changes) : null, [changes, display])
  const current = selected && changeIdentity(selected)
  const navigation = useTreeNavigation(current, reveal)
  const searching = navigation.searching && changes.length > 0
  let canExpand = false
  let canCollapse = false
  if (tree) {
    for (const path of tree.directories.keys()) {
      if (collapsed.has(path)) canExpand = true
      else canCollapse = true
      if (canCollapse && (canExpand || !collapsed.size)) break
    }
  }

  function locate({ path }: GitChange) {
    if (tree && collapsed.size) {
      onCollapsed(previous => {
        let next = previous
        for (const parent of ancestorPaths(path)) {
          if (!previous.has(parent)) continue
          if (next === previous) next = new Set(previous)
          next.delete(parent)
        }
        return next
      })
    }
    navigation.locate()
  }

  function changeRow(change: GitChange) {
    const { path, kind, oldPath } = change
    const id = changeIdentity(change)
    return <li key={id}>
      <FileRow path={path} name={tree ? fileName(path) : path} label={path} testId={`change:${path}`} change={kind}
        description={oldPath ? `原路径：${oldPath}` : undefined} selectedRef={current === id ? navigation.selected : undefined}
        onSelect={() => onSelect(change)} onPin={() => onSelect(change, true)}>
        {kind === 'renamed' && <span className="change-tree__note">重命名{oldPath && ` ← ${oldPath}`}</span>}
        {kind === 'conflicted' && <span>冲突</span>}
      </FileRow>
    </li>
  }

  function branch(directory: ChangeDirectory): ReactNode {
    return <>
      {directory.directories.map(child => {
        const { path } = child
        const open = !collapsed.has(path)
        return <li key={path}>
          <DirectoryRow path={path} name={fileName(path)} label={`目录 ${path}`} open={open} changeDescription="包含差异文件"
            onToggle={() => onCollapsed(previous => toggleDirectory(previous, path))} />
          {open && <ul className="project-tree__list">{branch(child)}</ul>}
        </li>
      })}
      {directory.files.map(changeRow)}
    </>
  }

  return <section className="project-tree change-tree" data-testid="changes-view" data-display={display}>
    <TreeToolbar title="变更文件" navigation={navigation} searchDisabled={!changes.length}
      onLocate={selected ? () => locate(selected) : undefined} onHide={onHide} hideLabel="收起变更文件"
      onExpandAll={canExpand ? () => onCollapsed(new Set()) : null}
      onCollapseAll={tree && canCollapse ? () => onCollapsed(new Set(tree.directories.keys())) : undefined}>
      <div role="group" aria-label="变更文件显示方式" className="change-tree__display">
        <button type="button" title="树形" aria-label="树形" aria-pressed={display === 'tree'}
          onClick={() => { navigation.dismiss(); onDisplay('tree') }}><TreeIcon name="tree" /></button>
        <button type="button" title="列表" aria-label="列表" aria-pressed={display === 'list'}
          onClick={() => { navigation.dismiss(); onDisplay('list') }}><TreeIcon name="list" /></button>
      </div>
    </TreeToolbar>
    {conflict && <p className="project-tree__message" data-testid="conflict-warning" role="alert">
      存在冲突文件：冲突不是普通修改，请先在外部工具中解决。
    </p>}
    {searching && <FileSearch files={() => changes} identity={changeIdentity} status={change => changeLabels[change.kind]}
      onClose={navigation.closeSearch} onSelect={change => { locate(change); onSelect(change) }} />}
    <div className="project-tree__scroll" data-testid="changes-list-scroll" ref={scrollRef} onScroll={onScroll} hidden={searching}>
      {changes.length ? <ul className="project-tree__list" data-testid="change-list">
        {tree ? branch(tree.root) : changes.map(changeRow)}
      </ul> : empty}
    </div>
  </section>
}
