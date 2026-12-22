import { createContext, useContext, useLayoutEffect, useRef, useState, type ComponentProps, type ReactNode } from 'react'
import { NierButton } from '../app/NierButton'

const paths = {
  filter: 'M3 5h18l-7 8v6l-4 2v-8z',
  expand: 'm7 9 5-5 5 5M7 15l5 5 5-5',
  collapse: 'm7 4 5 5 5-5M7 20l5-5 5 5',
  environment: 'm3 7 9-4 9 4-9 4zM3 12l9 4 9-4M3 17l9 4 9-4',
  diagnostic: 'M3 12h4l3-8 4 16 3-8h4',
  suite: 'M3 3h7v7H3zM14 3h7v7h-7zM3 14h7v7H3zM14 14h7v7h-7z',
  check: 'M20 12a8 8 0 1 1-5-7.4M9 11l3 3 9-10',
  running: 'M20 12a8 8 0 1 1-8-8',
  warning: 'M12 3 2 21h20zM12 10v4m0 3v.1',
  error: 'M8 3h8l5 5v8l-5 5H8l-5-5V8zM9 9l6 6m0-6-6 6',
  search: 'M17 10a7 7 0 1 1-14 0 7 7 0 0 1 14 0zm-2 5 6 6',
  file: 'M5 3h9l5 5v13H5zM14 3v6h5M9 13h6m-6 4h4',
  locate: 'M6 18 18 6M7 6h11v11',
}

export function Icon({ name }: { name: keyof typeof paths }) {
  return <svg className={`config-icon config-icon--${name}`} aria-hidden="true" width="16" height="16" viewBox="0 0 24 24"
    fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round"><path d={paths[name]} /></svg>
}

export function IssueFilter({ active, onChange }: { active: boolean; onChange: (active: boolean) => void }) {
  return <NierButton variant="quiet" className="config-filter" aria-pressed={active} onClick={() => onChange(!active)}>
    <Icon name="filter" />仅看异常
  </NierButton>
}

// The app owns only navigation state. Never retain snapshots, output or confirmation tokens across visits.
export type ConfigNavigation = {
  open: Map<string, boolean>
  file: string
  pageTop: number
  environmentTop: number
  diagnosticsTop: number
}
export function createConfigSession(): ConfigNavigation {
  return { open: new Map(), file: '', pageTop: 0, environmentTop: 0, diagnosticsTop: 0 }
}
export const ConfigSession = createContext<ConfigNavigation | null>(null)

// Remount the filtered tree with its own native disclosure state. Clearing a filter restores the unfiltered tree.
export function FilterView({ active, children }: { active: boolean; children: ReactNode }) {
  const session = useContext(ConfigSession)
  return <ConfigSession.Provider key={String(active)} value={active ? null : session}>{children}</ConfigSession.Provider>
}

export function Disclosure({ identity, open = false, onToggle, ...props }: ComponentProps<'details'> & { identity: string }) {
  const session = useContext(ConfigSession)
  const [initial] = useState(() => session?.open.get(identity) ?? open)
  return <details {...props} open={initial} onToggle={event => {
    if (event.target !== event.currentTarget) return
    session?.open.set(identity, event.currentTarget.open)
    onToggle?.(event)
  }} />
}

// A list collapses only its leaves; a file tree collapses all levels. Native toggles also update the action.
export function useBulkToggle(selector = '.config-detail') {
  const root = useRef<HTMLDivElement>(null)
  const [expanded, setExpanded] = useState(false)
  function sync() {
    const list = root.current
    if (list) setExpanded(!list.querySelector('details:not([open])'))
  }
  useLayoutEffect(sync)
  function toggle() {
    for (const row of root.current!.querySelectorAll<HTMLDetailsElement>(expanded ? selector : 'details')) {
      row.open = !expanded
    }
    sync()
  }
  return {
    container: { ref: root, onToggleCapture: sync },
    button: <NierButton className="config-bulk" variant="quiet" onClick={toggle}>
      <Icon name={expanded ? 'collapse' : 'expand'} />{expanded ? '收起全部' : '展开全部'}
    </NierButton>,
  }
}

const startupMark = <span className="config-required" role="img" aria-label="启动必需" title="启动必需">*</span>

export function DetailName({ label, required, children }: { label: string; required: boolean; children?: ReactNode }) {
  return <span className="config-name"><code>{label}</code>{required && startupMark}{children}</span>
}

export function DetailList({ title, count, legend, children }: {
  title: string; count: number; legend?: ReactNode; children: ReactNode
}) {
  const bulk = useBulkToggle()
  return <div className="config-list" role="group" aria-label={title} {...bulk.container}>
    {count > 0 && bulk.button}
    <Disclosure identity={title} open>
      <summary>{title} <span>{count}</span><Icon name="warning" /></summary>
      {children}
      {count > 0 && <div className="config-legend">
        {legend}
        <span><span aria-hidden="true">{startupMark}</span>启动必需</span>
      </div>}
    </Disclosure>
  </div>
}
