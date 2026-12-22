import { useId, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'
import type { BrowseEntry } from '../../controllers/dockBrowserController'
import type { ChangeKind, GitChange } from '../../controllers/dockGitController'
import './projectTree.css'

type ProjectTreeProps = {
  entries: Map<string, BrowseEntry[]>
  directoryErrors: Map<string, string>
  ignoredHidden: boolean
  expanded: Set<string>
  onExpanded: (next: Set<string>) => void
  selectedPath: string | null
  changes: GitChange[]
  onSelect: (path: string) => void
  onPin: (path: string) => void
  onCollapse: () => void
  narrow: boolean
  reveal: number
}

const icons = {
  search: 'M16.5 10a6.5 6.5 0 1 1-13 0 6.5 6.5 0 0 1 13 0z M15 15l6 6',
  locate: 'M19 12a7 7 0 1 1-14 0 7 7 0 1 1 14 0z M12 2v5m0 10v5M2 12h5m10 0h5 M12 11v2',
  collapse: 'M6 3l6 6 6-6M6 21l6-6 6 6',
  hide: 'M3 4h18v16H3z M9 4v16 M16 9l-3 3 3 3',
  arrow: 'M9 5l7 7-7 7',
  folder: 'M2 5h7l3 3h10v12H2z',
  open: 'M2 19V5h7l3 3h9v3 M2 19l3-8h18l-3 8z',
  link: 'M9 15l6-6 M8 10l-3 3a4.25 4.25 0 0 0 6 6l3-3 M10 8l3-3a4.25 4.25 0 0 1 6 6l-3 3',
  file: 'M5 2h9l5 5v15H5z M14 2v6h5 M8 12h8m-8 4h6',
  code: 'M7 7l-5 5 5 5 M17 7l5 5-5 5 M14 4l-4 16',
  html: 'M2 4h20v16H2z M2 8h20 M10 11l-3 3 3 3 M14 11l3 3-3 3',
  config: 'M9 3H8q-2 0-2 2v5l-3 2 3 2v5q0 2 2 2h1 M15 3h1q2 0 2 2v5l3 2-3 2v5q0 2-2 2h-1',
  markdown: 'M1 5h22v14H1z M5 15V9l3 4 3-4v6 M17 9v6m-2-2 2 2 2-2',
  image: 'M3 3h18v18H3z M3 18l6-6 4 4 3-3 5 5 M15 8a1.5 1.5 0 1 1 3 0 1.5 1.5 0 1 1-3 0',
}

function Icon({ name }: { name: keyof typeof icons }) {
  return <svg aria-hidden="true" className={`project-icon project-icon--${name}`} width="16" height="16"
    viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round"
    strokeLinejoin="round"><path d={icons[name]} /></svg>
}

function fileType(path: string) {
  if (/\.html?$/i.test(path)) return 'html'
  if (/\.(md|mdx|markdown)$/i.test(path)) return 'markdown'
  if (/\.(jsonc?|ya?ml|toml|ini|xml|env|lock)$/i.test(path)) return 'config'
  if (/\.(png|jpe?g|svg|webp|gif|ico|bmp|avif)$/i.test(path)) return 'image'
  if (/\.([mc]?[jt]sx?|css|scss|vue|svelte|rs|py|go|rb|java|c|cpp|h|cs|sh|ps1|sql)$/i.test(path)) return 'code'
  return 'file'
}

export function FileIcon({ path }: { path: string }) {
  return <Icon name={fileType(path)} />
}

const changeLabels: Record<ChangeKind, string> = {
  added: '新增', modified: '修改', renamed: '重命名', deleted: '删除', conflicted: '冲突',
}

export function addAncestors(paths: Set<string>, path: string) {
  for (let slash = path.indexOf('/'); slash !== -1; slash = path.indexOf('/', slash + 1)) {
    paths.add(path.slice(0, slash))
  }
}

function indexChanges(changes: GitChange[]) {
  const files = new Map<string, ChangeKind>()
  const directories = new Set<string>()
  for (const { path, kind, oldPath } of changes) {
    // 已暂存删除后又在原路径新增时，着色以现存文件为准。
    if (!files.has(path) || files.get(path) === 'deleted') files.set(path, kind)
    directories.add(path)
    addAncestors(directories, path)
    if (kind === 'renamed' && oldPath !== undefined) {
      directories.add(oldPath)
      addAncestors(directories, oldPath)
    }
  }
  return { files, directories }
}

function matchesInOrder(name: string, query: string) {
  let from = 0
  for (const character of query) {
    const index = name.indexOf(character, from)
    if (index === -1) return false
    from = index + character.length
  }
  return true
}

function searchFiles(entries: ProjectTreeProps['entries'], query: string) {
  const exact: BrowseEntry[] = []
  const partial: BrowseEntry[] = []
  const fuzzy: BrowseEntry[] = []
  for (const directory of entries.values()) {
    for (const entry of directory) {
      if (entry.kind !== 'file') continue
      if (!query) {
        exact.push(entry)
        continue
      }
      const name = entry.name.toLowerCase()
      if (name === query) exact.push(entry)
      else if (name.includes(query)) partial.push(entry)
      else if (matchesInOrder(name, query)) fuzzy.push(entry)
    }
  }
  if (!partial.length && !fuzzy.length) return exact
  return exact.concat(partial, fuzzy)
}

const resultBatch = 50

function FileSearch({ entries, onSelect, onClose }: Pick<ProjectTreeProps, 'entries' | 'onSelect'> & { onClose: () => void }) {
  const id = useId()
  const [query, setQuery] = useState('')
  const [cursor, setCursor] = useState(0)
  const [limit, setLimit] = useState(resultBatch)
  const results = useMemo(() => searchFiles(entries, query.toLowerCase()), [entries, query])
  const active = Math.min(cursor, results.length - 1)
  const activeId = active >= 0 ? `${id}-${active}` : undefined

  useLayoutEffect(() => {
    if (activeId) document.getElementById(activeId)?.scrollIntoView?.({ block: 'nearest' })
  }, [activeId, query])

  function navigate(event: KeyboardEvent<HTMLInputElement>) {
    if (event.nativeEvent.isComposing) return
    if (event.key === 'Escape') onClose()
    else if (event.key === 'Enter') {
      if (active >= 0) onSelect(results[active].path)
    } else if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      const next = Math.max(0, Math.min(active + (event.key === 'ArrowDown' ? 1 : -1), results.length - 1))
      if (next >= limit) setLimit(limit + resultBatch)
      setCursor(next)
    } else return
    event.preventDefault()
    event.stopPropagation()
  }

  return <>
    <input autoFocus type="search" role="combobox" aria-label="搜索文件名" placeholder="搜索文件名"
      aria-autocomplete="list" aria-expanded="true" aria-controls={id} aria-activedescendant={activeId}
      className="project-tree__search" value={query} onKeyDown={navigate}
      onChange={event => { setQuery(event.target.value); setCursor(0); setLimit(resultBatch) }} />
    <div className="project-tree__scroll">
      <div role="listbox" aria-label="文件搜索结果" id={id}>
        {results.slice(0, limit).map(({ name, path }, index) => (
          <div role="option" key={path} id={`${id}-${index}`} aria-label={path} aria-selected={active === index}
            className="project-tree__result" onClick={() => onSelect(path)}>
            <FileIcon path={path} /><span>{name}</span>
            {path !== name && <small>{path}</small>}
          </div>
        ))}
      </div>
      {results.length === 0 && <p className="project-tree__message" role="status">没有匹配的文件。</p>}
      {limit < results.length && <button type="button" className="project-tree__more"
        onClick={() => setLimit(limit + resultBatch)}>显示更多（{limit} / {results.length}）</button>}
    </div>
  </>
}

export function ProjectTree({ entries, directoryErrors, ignoredHidden, expanded, onExpanded, selectedPath,
  changes, onSelect, onPin, onCollapse, narrow, reveal }: ProjectTreeProps) {
  const { files, directories } = useMemo(() => indexChanges(changes), [changes])
  const [searchAt, setSearchAt] = useState<number | null>(null)
  const searching = searchAt === reveal && !directoryErrors.has('')
  const searchButton = useRef<HTMLButtonElement>(null)
  const selected = useRef<HTMLButtonElement>(null)
  const [locateRequest, setLocateRequest] = useState(0)
  const focusLocated = useRef(false)

  useLayoutEffect(() => {
    if (focusLocated.current) {
      selected.current?.focus({ preventScroll: true })
      focusLocated.current = false
    }
    selected.current?.querySelector('.project-tree__name')?.scrollIntoView?.({ block: 'nearest', inline: 'nearest' })
  }, [selectedPath, reveal, locateRequest, entries])

  function locate(path: string) {
    setSearchAt(null)
    const next = new Set(expanded)
    addAncestors(next, path)
    if (next.size !== expanded.size) onExpanded(next)
    focusLocated.current = true
    setLocateRequest(request => request + 1)
  }

  function toggle(path: string) {
    const next = new Set(expanded)
    if (!next.delete(path)) next.add(path)
    onExpanded(next)
  }

  function branch(path: string): ReactNode {
    const error = directoryErrors.get(path)
    const children = entries.get(path)
    if (error !== undefined || children?.length === 0) {
      const testId = error !== undefined ? 'directory-error' : 'directory-empty'
      return <p className="project-tree__message" role={error !== undefined ? 'alert' : undefined}
        data-testid={path ? `${testId}:${path}` : testId}>
        {error ?? (ignoredHidden ? '此目录没有未忽略的内容。' : '此目录为空。')}
      </p>
    }
    if (!children) return null
    return <ul className="project-tree__list">
      {children.map(entry => <li key={entry.path}>{row(entry)}</li>)}
    </ul>
  }

  function row({ path, name, kind, linkTarget, linkReason }: BrowseEntry) {
    if (kind === 'directory') {
      const open = expanded.has(path)
      const changed = directories.has(path)
      return <>
        <button type="button" className={`project-tree__row${changed ? ' change-directory' : ''}`}
          data-testid={`entry:${path}`} data-change={changed ? 'directory' : undefined}
          aria-expanded={open} aria-description={changed ? '包含待提交变更' : undefined} title={path} onClick={() => toggle(path)}>
          <Icon name="arrow" /><Icon name={open ? 'open' : 'folder'} />{name}
          {changed && <span className="project-tree__dot" aria-hidden="true" />}
        </button>
        {open && branch(path)}
      </>
    }
    if (kind === 'link') {
      return <div className="project-tree__row project-tree__link" data-testid={`entry:${path}`}>
        <Icon name="link" />{name}
        <span data-testid={`link-target:${path}`}>→ {linkTarget ?? '目标不可读取'}</span>
        {linkReason ?? '链接不会被跟随。'}
      </div>
    }
    const current = selectedPath === path
    const change = files.get(path)
    const style = change === 'renamed' ? 'modified' : change
    return <button type="button" className={`project-tree__row${style ? ` change-${style}` : ''}`}
      data-testid={`entry:${path}`} data-change={change} title={path} ref={current ? selected : undefined}
      aria-current={current ? 'true' : undefined} aria-label={change ? `${name}：${changeLabels[change]}` : undefined}
      onClick={event => { if (event.detail <= 1) onSelect(path) }} onDoubleClick={() => onPin(path)}>
      <FileIcon path={path} /><span className="project-tree__name">{name}</span>
    </button>
  }

  return <div className="project-tree" data-narrow={narrow}>
    <div className="project-tree__bar">
      <h2>Project</h2>
      <button type="button" ref={searchButton} title="搜索文件" aria-label="搜索文件" aria-expanded={searching}
        disabled={directoryErrors.has('')} onClick={() => setSearchAt(searching ? null : reveal)}><Icon name="search" /></button>
      <button type="button" title="定位当前文件" aria-label="定位当前文件" disabled={!selectedPath}
        onClick={() => selectedPath && locate(selectedPath)}><Icon name="locate" /></button>
      <button type="button" title="折叠全部" aria-label="折叠全部" disabled={!expanded.size}
        onClick={() => { setSearchAt(null); onExpanded(new Set()) }}><Icon name="collapse" /></button>
      <button type="button" title="收起目录树" aria-label="收起目录树" onClick={onCollapse}><Icon name="hide" /></button>
    </div>
    {searching && <FileSearch entries={entries} onClose={() => { setSearchAt(null); searchButton.current?.focus() }}
      onSelect={path => { locate(path); onSelect(path) }} />}
    <div className="project-tree__scroll" data-testid="browser-tree" hidden={searching}>{branch('')}</div>
    {ignoredHidden && <div className="project-tree__notice" data-testid="ignored-hidden-notice">
      已按 Git 忽略规则隐藏被忽略的文件和目录。
    </div>}
  </div>
}
