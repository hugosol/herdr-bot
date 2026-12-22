import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { fetchFile, type BrowseEntry, type BrowseResult, type DockTree, type FileView } from '../../controllers/dockBrowserController'
import type { GitChange } from '../../controllers/dockGitController'
import { HtmlPreview, HtmlReaderView } from '../reader/HtmlReaderView'
import type { ReaderLocation } from '../reader/readerLocation'
import { isHtmlPath } from '../reader/htmlReader'
import { addAncestors, FileIcon, ProjectTree } from './ProjectTree'
import { CodePreview } from './CodePreview'
import { closeTab, loadBrowser, reconcile, saveBrowser, selectTab } from './fileTabs'
import './fileExplorer.css'

const icons = {
  back: 'M20 12H4m7-7-7 7 7 7',
  branch: 'M6 3v12m0 0c0-6 12-1 12-9M6 15a3 3 0 1 0 .01 0M18 2a2 2 0 1 0 .01 0',
  folder: 'M3 19V5h7l2 3h8v3M3 19l3-8h16l-3 8H3Z',
  refresh: 'M20 11a8 8 0 1 0-2 6M20 4v7h-7',
  tree: 'M3 4h18v16H3zM9 4v16M5.5 8h1M5.5 12h1',
  pin: 'm15 3 6 6-3 1-5 5-1 5-8-8 5-1 5-5 1-3ZM8 16l-5 5',
  close: 'M6 6l12 12M18 6 6 18',
  expand: 'M9 4H4v5m11-5h5v5M4 15v5h5m6 0h5v-5',
}

export function Icon({ name }: { name: keyof typeof icons }) {
  return <svg width="17" height="17" viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor"
    strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round"><path d={icons[name]} /></svg>
}

type Reader = { path: string; source?: string; scrollY?: number }
type Destination = { path: string; fragment: string }

type ExplorerProps = {
  dock: string
  dockId: string
  tree: DockTree | null
  treeError: string | null
  changes: GitChange[]
  narrow: boolean
  initialReader?: ReaderLocation
}

export function FileExplorer({ dock, dockId, tree, treeError, changes, narrow, initialReader }: ExplorerProps) {
  const [state, setState] = useState(() => loadBrowser(dockId))
  const [reader, setReader] = useState<Reader | null>(initialReader ?? null)
  const [drawer, setDrawer] = useState(() => !state.tabs.selected && !initialReader)
  const [reveal, setReveal] = useState(0)
  const [trail, setTrail] = useState<Destination[]>([])
  const [fragment, setFragment] = useState('')
  const sidebar = useRef<HTMLElement>(null)
  const current = useRef<HTMLButtonElement>(null)
  const showTree = useRef<HTMLButtonElement>(null)
  const { tabs, expanded, width, collapsed } = state
  const { selected, temporary } = tabs
  const visible = !treeError && (narrow ? drawer : !collapsed)
  const { entries, directoryErrors } = useMemo(() => {
    const entries = new Map<string, BrowseEntry[]>()
    const directoryErrors = new Map<string, string>()
    for (const directory of tree?.directories ?? []) {
      entries.set(directory.path, directory.entries)
      if (directory.error) directoryErrors.set(directory.path, directory.error.message)
    }
    return { entries, directoryErrors }
  }, [tree])

  const [previousTree, setPreviousTree] = useState<DockTree | null>(null)
  if (tree !== previousTree) {
    setPreviousTree(tree)
    if (tree) {
      const next = reconcile(state, entries)
      setState(next)
      if (next.tabs.selected !== selected) {
        setTrail([])
        setFragment('')
        if (!next.tabs.selected) setDrawer(true)
      }
    }
  }
  useEffect(() => {
    if (tree) saveBrowser(dockId, state)
  }, [dockId, tree, state])

  useLayoutEffect(() => {
    current.current?.scrollIntoView?.({ block: 'nearest', inline: 'nearest' })
  }, [selected, narrow])

  function open(path: string, pin = false, locate = false) {
    setState(prev => {
      const tabs = selectTab(prev.tabs, path, pin)
      if (!locate) return tabs === prev.tabs ? prev : { ...prev, tabs }
      const expanded = new Set(prev.expanded)
      addAncestors(expanded, path)
      return { ...prev, tabs, expanded }
    })
    if (locate) setReveal(count => count + 1)
    else if (path !== selected) {
      setTrail([])
      setFragment('')
    }
    setDrawer(false)
  }

  function hideTree() {
    if (narrow) setDrawer(false)
    else setState(prev => ({ ...prev, collapsed: true }))
  }

  const wasVisible = useRef(visible)
  useLayoutEffect(() => {
    if (visible && !wasVisible.current) sidebar.current?.querySelector('button')?.focus()
    else if (!visible && wasVisible.current) showTree.current?.focus({ preventScroll: true })
    wasVisible.current = visible
  }, [visible])

  function resize(pixels: number, commit: boolean) {
    const pane = sidebar.current!
    const available = pane.parentElement!.clientWidth
    const width = Math.max(220, Math.min(Math.round(pixels), Math.floor(available * .65)))
    pane.style.width = `${width}px`
    if (commit) setState(prev => ({ ...prev, width }))
  }

  const previous = trail.at(-1)
  const fromLink = reader !== null && reader.source === undefined
  return <>
    <div className="file-explorer" data-testid={narrow ? 'browser-mobile' : 'browser-layout'}
      onKeyDown={event => {
        if (event.key === 'Escape' && narrow && drawer && !event.defaultPrevented) hideTree()
      }}>
      {narrow && visible && <div className="explorer-shade" aria-hidden="true" onClick={hideTree} />}
      <aside className="explorer-sidebar" aria-label="目录树" hidden={!visible} ref={sidebar}
        style={narrow ? undefined : { width }}>
        <ProjectTree entries={entries} directoryErrors={directoryErrors} ignoredHidden={tree?.ignoredHidden ?? false}
          expanded={expanded} onExpanded={expanded => setState(prev => ({ ...prev, expanded }))}
          selectedPath={selected} changes={changes} narrow={narrow} reveal={reveal}
          onSelect={path => open(path)} onPin={path => open(path, true)} onCollapse={hideTree} />
        {!narrow && <div className="explorer-splitter" role="separator" aria-orientation="vertical" aria-label="调整目录树宽度"
          tabIndex={0} aria-valuenow={width} aria-valuemin={220} aria-valuemax={Math.max(width, Math.round(window.innerWidth * .65))}
          onPointerDown={event => {
            if (event.button === 0) {
              event.preventDefault()
              event.currentTarget.setPointerCapture(event.pointerId)
            }
          }}
          onPointerMove={event => {
            if (event.currentTarget.hasPointerCapture(event.pointerId)) resize(event.clientX - sidebar.current!.getBoundingClientRect().left, false)
          }}
          onLostPointerCapture={() => resize(sidebar.current!.offsetWidth, true)}
          onKeyDown={event => {
            if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return
            event.preventDefault()
            resize(sidebar.current!.offsetWidth + (event.key === 'ArrowRight' ? 20 : -20), true)
          }} />}
      </aside>
      <div className="explorer-editor" inert={narrow && visible}>
        <div className="explorer-bar">
          <button type="button" title="展开目录树" aria-label="展开目录树" ref={showTree} hidden={!!treeError || (!narrow && visible)}
            onClick={() => {
              if (narrow) setDrawer(true)
              else setState(prev => ({ ...prev, collapsed: false }))
            }}><Icon name="tree" /></button>
          <div className="file-tabs" role="tablist" aria-label="打开的文件">
            {tabs.paths.map(path => <div key={path} className="file-tab" data-current={selected === path} data-temporary={temporary === path}>
              <button type="button" role="tab" title={path} aria-label={path} aria-selected={selected === path}
                ref={selected === path ? current : undefined} tabIndex={selected === path ? 0 : -1}
                onClick={() => open(path)} onDoubleClick={() => open(path, true)}
                onKeyDown={event => {
                  if (event.key !== 'ArrowRight' && event.key !== 'ArrowLeft') return
                  event.preventDefault()
                  const count = tabs.paths.length
                  const next = (tabs.paths.indexOf(path) + (event.key === 'ArrowRight' ? 1 : -1) + count) % count
                  open(tabs.paths[next])
                  event.currentTarget.closest('.file-tabs')?.querySelectorAll<HTMLButtonElement>('[role=tab]')[next].focus()
                }}>
                <FileIcon path={path} /><span>{path.slice(path.lastIndexOf('/') + 1)}</span>
              </button>
              {temporary === path && <button type="button" aria-label={`固定 ${path}`} title="固定标签" onClick={() => open(path, true)}><Icon name="pin" /></button>}
              <button type="button" title="关闭标签" aria-label={`关闭 ${path}`} onClick={() => {
                if (path === selected) {
                  setTrail([])
                  setFragment('')
                }
                setState(prev => ({ ...prev, tabs: closeTab(prev.tabs, path) }))
              }}><Icon name="close" /></button>
            </div>)}
          </div>
        </div>
        {treeError ? <p className="browser-error" data-testid="directory-error" role="alert">{treeError}</p>
          : !tree || fromLink ? null
          : !selected ? <div className="explorer-empty" data-testid="file-placeholder">
            <Icon name="tree" /><p>选择文件以只读查看内容。</p>
          </div>
          : <FilePane key={selected} path={selected} dock={dock} tree={tree} fragment={fragment}
              onRead={setReader} onNavigate={(path, hash) => {
                setTrail(prev => [...prev, { path: selected, fragment }])
                setFragment(hash)
                open(path, false, true)
              }}
              onBack={previous && (() => {
                setTrail(prev => prev.slice(0, -1))
                setFragment(previous.fragment)
                open(previous.path, false, true)
              })} />}
      </div>
    </div>
    {reader && <HtmlReaderView dock={dock} dockId={dockId} initialPath={reader.path} initialScrollY={reader.scrollY}
      initialSource={reader.source} onClose={() => {
        if (fromLink) open(reader.path, false, true)
        setReader(null)
      }} />}
  </>
}

function FilePane({ dock, path, tree, fragment, onNavigate, onBack, onRead }: {
  dock: string
  path: string
  tree: DockTree
  fragment: string
  onNavigate: (path: string, fragment: string) => void
  onBack?: () => void
  onRead: (reader: Reader) => void
}) {
  const [result, setResult] = useState<BrowseResult<FileView> | null>(null)
  useEffect(() => {
    let cancelled = false
    setResult(null)
    void fetchFile(dock, path).then(next => { if (!cancelled) setResult(next) })
    return () => { cancelled = true }
  }, [dock, path, tree])

  const file = result?.kind === 'ok' ? result.value : null
  const preview = file?.preview
  const html = preview?.kind === 'text' && isHtmlPath(path) ? preview.content : null
  return <article className="file-view" data-testid="file-view">
    <header className="file-view__header">
      {onBack && <button type="button" title="返回上一份文档" aria-label="返回上一份文档" onClick={onBack}><Icon name="back" /></button>}
      <code className="file-view__path" data-testid="file-path" title={path}>{path}</code>
      {file && <span className="file-view__size" data-testid="file-size">{file.size} 字节</span>}
      {html !== null && <button type="button" data-testid="read-html" onClick={() => onRead({ path, source: html })}>
        <Icon name="expand" />全屏
      </button>}
    </header>
    <div className="browser-content" data-testid="browser-content">
      {!result && <p className="browser-loading" data-testid="file-loading" role="status">正在读取文件……</p>}
      {result && result.kind !== 'ok' && <p className="browser-error" data-testid="file-error" role="alert">
        {result.kind === 'rejected' ? result.message : `无法确认文件 ${path} 的读取结果：请求没有得到可用响应。`}
      </p>}
      {preview?.kind === 'text' && (html === null
        ? <CodePreview path={path} content={preview.content} />
        : <HtmlPreview path={path} dock={dock} source={html} onNavigate={onNavigate} fragment={fragment} />)}
      {preview?.kind === 'binary' && <p className="file-view__limited" data-testid="file-unavailable" role="note">不可文本预览：{preview.reason}</p>}
      {preview?.kind === 'too-large' && <p className="file-view__limited" data-testid="file-unavailable" role="note">
        文件大小 {preview.size} 字节，超过预览上限 {preview.limit} 字节；未加载完整内容。
      </p>}
    </div>
  </article>
}
