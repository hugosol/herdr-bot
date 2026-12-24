import { useEffect, useMemo, useRef, useState, type ReactNode, type Ref } from 'react'
import { NierTitleText } from '../../app/NierTitleText'
import { VisibilityFilter } from '../../app/Workbench'
import { BOT_TARGETS, botKind, type Bot, type BotKind } from '../../controllers/botController'

const targets = [...BOT_TARGETS, { kind: 'unbound', name: '未绑定' }] as const
type Target = BotKind | 'unbound'
type Group = string | null
type Filters = { search: string; visibleOnly: boolean; exclude: boolean; groups: ReadonlySet<Group> }
const defaults: Filters = { search: '', visibleOnly: true, exclude: false, groups: new Set() }

type DirectoryState = {
  filters: Filters
  setFilters: (filters: Filters) => void
  collapsed: ReadonlySet<Target>
  setCollapsed: (collapsed: ReadonlySet<Target>) => void
  reset: () => void
}

// The scheduler stays mounted across tabs; the directory itself does not.
export function useBotDirectory() {
  const [filters, setFilters] = useState(defaults)
  const [collapsed, setCollapsed] = useState<ReadonlySet<Target>>(new Set())
  function reset() {
    setFilters({ ...defaults, visibleOnly: false })
    setCollapsed(new Set())
  }
  return { filters, setFilters, collapsed, setCollapsed, reset }
}

function toggle<T>(items: ReadonlySet<T>, item: T) {
  const next = new Set(items)
  if (!next.delete(item)) next.add(item)
  return next
}

function filterBots(bots: Bot[], { search, groups, exclude, visibleOnly }: Filters) {
  const sections: Record<Target, Bot[]> = { task: [], map: [], script: [], unbound: [] }
  const query = search.toLocaleLowerCase()
  let matched = 0
  for (const item of bots) {
    if (visibleOnly && !item.visible) continue
    if (groups.size && groups.has(item.group ?? null) === exclude) continue
    if (query && !`${item.name} ${item.id} ${item.group ?? '未分组'}`.toLocaleLowerCase().includes(query)) continue
    sections[botKind(item) ?? 'unbound'].push(item)
    matched++
  }
  return { sections, matched }
}

function GroupFilter({ bots, filters, setFilters }: { bots: Bot[] } & Pick<DirectoryState, 'filters' | 'setFilters'>) {
  const { groups, exclude } = filters
  const [open, setOpen] = useState(false)
  const panel = useRef<HTMLDivElement>(null)
  const trigger = useRef<HTMLButtonElement>(null)
  useEffect(() => {
    if (!open) return
    function dismiss(event: Event) {
      if (!panel.current?.contains(event.target as Node)) setOpen(false)
    }
    document.addEventListener('pointerdown', dismiss)
    document.addEventListener('focusin', dismiss)
    return () => {
      document.removeEventListener('pointerdown', dismiss)
      document.removeEventListener('focusin', dismiss)
    }
  }, [open])
  const counts = useMemo(() => {
    const counts = new Map<Group, number>()
    for (const item of bots) {
      const name = item.group ?? null
      counts.set(name, (counts.get(name) ?? 0) + 1)
    }
    return counts
  }, [bots])
  // Keep a checked group removable even after its last member has moved.
  const names = open ? [...new Set([...counts.keys(), ...groups])].sort((a, b) =>
    a === null ? 1 : b === null ? -1 : a < b ? -1 : a > b ? 1 : 0) : []
  const label = !groups.size ? '全部分组' : `${exclude ? '排除' : '仅显示'}：${Array.from(groups, name => name ?? '未分组').join('、')}`
  return <div className="bot-group-filter" ref={panel} onKeyDown={event => {
    if (open && event.key === 'Escape') {
      event.preventDefault()
      event.stopPropagation()
      setOpen(false)
      trigger.current?.focus()
    }
  }}>
    <button ref={trigger} type="button" aria-label={`分组筛选：${label}`} title={label} aria-expanded={open} onClick={() => setOpen(!open)}>
      <span>{label}</span><span aria-hidden="true">▾</span>
    </button>
    {open && <div className="bot-group-options" role="group" aria-label="筛选分组">
      <div className="bot-group-mode">
        <button type="button" aria-pressed={!exclude} onClick={() => setFilters({ ...filters, exclude: false })}>仅显示</button>
        <button type="button" aria-pressed={exclude} onClick={() => setFilters({ ...filters, exclude: true })}>排除</button>
      </div>
      <div className="bot-group-choices">
        {names.map(name => <label key={name === null ? 'ungrouped' : `group:${name}`}>
          <input type="checkbox" checked={groups.has(name)} onChange={() => setFilters({ ...filters, groups: toggle(groups, name) })} />
          <span>{name === '未分组' ? '组：未分组' : name ?? '未分组'}</span><span aria-hidden="true">{counts.get(name) ?? 0}</span>
        </label>)}
      </div>
      <button type="button" onClick={() => setFilters({ ...filters, groups: defaults.groups, exclude: false })}>清除分组筛选</button>
    </div>}
  </div>
}

type Props = {
  bots?: Bot[]
  directory: DirectoryState
  headingRef: Ref<HTMLHeadingElement>
  actions: ReactNode
  selected: string | null
  disabled: boolean
  onSelect: (id: string, button: HTMLButtonElement) => void
  showEmpty: boolean
}

export function BotDirectory({ bots, directory, headingRef, actions, selected, disabled, onSelect, showEmpty }: Props) {
  const { filters, setFilters, collapsed, setCollapsed, reset } = directory
  const results = useMemo(() => bots && filterBots(bots, filters), [bots, filters])
  return <section aria-label="共享 Bot 列表" className="scheduler-bot-directory">
    <header className="nier-toolbar bot-toolbar">
      <h1 ref={headingRef} tabIndex={-1}><NierTitleText>Bot</NierTitleText></h1>
      <div className="bot-filters">
        <input type="search" aria-label="筛选 Bot" value={filters.search} placeholder="搜索名称、ID 或组名" onChange={event => setFilters({ ...filters, search: event.target.value })} />
        {bots && results && <>
          <GroupFilter bots={bots} filters={filters} setFilters={setFilters} />
          <VisibilityFilter entity="Bot" matched={results.matched} total={bots.length} visibleOnly={filters.visibleOnly}
            onVisibilityChange={visibleOnly => setFilters({ ...filters, visibleOnly })}
            hasOtherFilters={!!filters.search || filters.groups.size > 0 || collapsed.size > 0} clearOtherFilters={reset} />
        </>}
      </div>
      <div className="work-actions">{actions}</div>
    </header>
    {showEmpty && <p data-testid="scheduler-bot-empty">共享 Bot 目录没有 Bot JSON 文件。</p>}
    {bots && bots.length > 0 && results?.matched === 0 && <p>没有匹配的 Bot。清除筛选可查看全部。</p>}
    {results && targets.map(({ kind, name }) => {
      const items = results.sections[kind]
      if (!items.length) return null
      return <details key={kind} className="scheduler-bot-category entity-group" open={!collapsed.has(kind)}>
        <summary className="work-option" onClick={event => { event.preventDefault(); setCollapsed(toggle(collapsed, kind)) }}>
          <span aria-hidden="true" />{name}<span className="entity-group__count">（{items.length}）</span>
        </summary>
        <ul className="bot-names">
          {items.map(item => <li key={item.id}>
            <button type="button" title={item.name || item.id} disabled={disabled} aria-pressed={selected === item.id}
              aria-label={`${item.name} · ${item.id}`} onClick={event => onSelect(item.id, event.currentTarget)}><span>{item.name || item.id}</span></button>
          </li>)}
        </ul>
      </details>
    })}
  </section>
}
