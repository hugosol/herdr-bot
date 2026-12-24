import { useContext, useId, useMemo, useRef, useState, type ReactNode } from 'react'
import { NierButton } from '../app/NierButton'
import type { ConfigSnapshot } from '../controllers/configController'
import { configLabel, type ConfigNodes } from './configTree'
import { ConfigSession, Disclosure, FilterView, Icon, useBulkToggle } from './DetailList'

// A match can cross a dot or an array index. Highlight the part belonging to each visible segment.
function highlighted(label: string, offset: number, match: number, length: number) {
  const start = Math.max(0, match - offset)
  const end = Math.min(label.length, match + length - offset)
  if (start >= end) return label
  return <>{label.slice(0, start)}<mark>{label.slice(start, end)}</mark>{label.slice(end)}</>
}

function fileTree(nodes: ConfigNodes, file: string, query: string, prefix = ''): {
  rows: ReactNode[]; count: number; firstMatch: number; hasGroups: boolean
} {
  const rows: ReactNode[] = []
  let count = 0
  let firstMatch = -1
  let hasGroups = false
  for (const [key, node] of nodes) {
    const label = configLabel(key)
    const quoted = label.startsWith('"')
    const path = prefix + (quoted ? `[${label}]` : prefix && typeof key === 'string' ? `.${label}` : label)
    const children = node.kind === 'group' ? fileTree(node.children, file, query, path) : null
    const match = children ? children.firstMatch : query ? path.toLowerCase().indexOf(query) : -1
    if (query && match < 0) continue
    if (firstMatch < 0) firstMatch = match
    const text = query ? highlighted(label, path.length - label.length - Number(quoted), match, query.length) : label
    if (node.kind === 'value') {
      count++
      rows.push(<dl key={path} className="config-panel__value">
        <dt>{text}</dt>
        <dd>{typeof node.value === 'string' ? node.value : JSON.stringify(node.value)}</dd>
      </dl>)
    } else if (children) {
      count += children.count
      hasGroups = true
      rows.push(<Disclosure key={path} identity={`file:${file}:${path}`} className="config-panel__group" open>
        <summary>{text}</summary>
        <div className="config-panel__tree inspector-branch">{children.rows}</div>
      </Disclosure>)
    }
  }
  return { rows, count, firstMatch, hasGroups }
}

function FileContents({ file }: { file: ConfigSnapshot['files'][number] }) {
  const [search, setSearch] = useState('')
  const query = search.trim().toLowerCase()
  const tree = useMemo(() => fileTree(file.nodes, file.path, query), [file, query])
  const bulk = useBulkToggle('details')
  return <>
    {file.error !== null && <p className="inspector-note" role="alert">{file.error}</p>}
    {file.nodes.size > 0 ? <>
      <div className="config-tools">
        <label className="config-search"><Icon name="search" />
          <input type="search" aria-label="搜索配置键" placeholder="搜索配置键" value={search}
            onChange={event => setSearch(event.target.value)} />
        </label>
        {query && <span role="status">{tree.count ? `匹配 ${tree.count} 项` : '没有匹配的配置键。'}</span>}
        {tree.hasGroups && bulk.button}
      </div>
      <div className="config-panel__tree" {...bulk.container}>
        <FilterView key={query} active={!!query}>{tree.rows}</FilterView>
      </div>
    </> : file.error === null && <p className="inspector-note">此文件没有配置项。</p>}
  </>
}

export function ConfigBrowser({ files }: { files: ConfigSnapshot['files'] }) {
  const session = useContext(ConfigSession)!
  const heading = useId()
  const title = useRef<HTMLHeadingElement>(null)
  const [opened, setOpened] = useState(() => session.open.get('browser') ?? false)
  const [selected, setSelected] = useState(session.file)
  const file = files.find(item => item.path === selected) ?? files[0]
  return <Disclosure identity="browser" className="inspector-sheet config-browser" aria-label="配置浏览"
    onToggle={event => { if (event.currentTarget.open) setOpened(true) }}>
    <summary><Icon name="file" />配置浏览 <span>{files.length} 个文件</span></summary>
    {opened && (!file ? <p className="inspector-note">尚无配置文件。</p> : <>
      {files.length > 1 && <nav className="config-index" aria-label="定位配置文件">
        {files.map(item => <NierButton key={item.path} title={item.path} aria-pressed={item === file}
          onClick={() => {
            session.file = item.path
            setSelected(item.path)
            title.current?.focus()
          }}>
          {item.path.split(/[\\/]/).at(-1)}
        </NierButton>)}
      </nav>}
      <section className="config-panel__file" aria-labelledby={heading}>
        <h2 id={heading} ref={title} className="config-panel__path" tabIndex={-1}>{file.path}</h2>
        <FileContents key={file.path} file={file} />
      </section>
    </>)}
  </Disclosure>
}
