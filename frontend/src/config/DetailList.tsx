import { useRef, useState, type ReactNode } from 'react'
import { NierButton } from '../app/NierButton'

const startupMark = <span className="config-required" role="img" aria-label="启动必需" title="启动必需">*</span>

export function DetailName({ label, required, children }: { label: string; required: boolean; children?: ReactNode }) {
  return <span className="config-name"><code>{label}</code>{required && startupMark}{children}</span>
}

export function DetailList({ title, count, legend, children }: {
  title: string; count: number; legend?: ReactNode; children: ReactNode
}) {
  const root = useRef<HTMLDetailsElement>(null)
  const [expanded, setExpanded] = useState(false)

  // The browser owns individual disclosures, including keyboard toggles. Bulk
  // collapse only closes leaves, so the names and results stay visible.
  function toggleAll() {
    const list = root.current!
    list.open = true
    for (const row of list.querySelectorAll<HTMLDetailsElement>(expanded ? '.config-detail' : 'details')) {
      row.open = !expanded
    }
    setExpanded(!expanded)
  }

  return <div className="config-list" role="group" aria-label={title}>
    {count > 0 && <NierButton variant="quiet" onClick={toggleAll}>{expanded ? '收起全部' : '展开全部'}</NierButton>}
    <details ref={root} open onToggle={({ currentTarget }) => {
      setExpanded(currentTarget.open && !currentTarget.querySelector('details:not([open])'))
    }}>
      <summary>{title} <span>{count}</span></summary>
      {children}
      {count > 0 && <div className="config-legend">
        {legend}
        <span><span aria-hidden="true">{startupMark}</span>启动必需</span>
      </div>}
    </details>
  </div>
}
