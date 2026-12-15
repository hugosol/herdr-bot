import { useRef, type ReactNode, type Ref } from 'react'
import { NierButton } from './NierButton'
import { NierTitleText } from './NierTitleText'

type HeadingProps = {
  title: string
  description: string
  id?: string
  headingRef?: Ref<HTMLHeadingElement>
  children: ReactNode
}

export function WorkbenchHeading({ title, description, id, headingRef, children }: HeadingProps) {
  return <header className="nier-toolbar work-heading">
    <h1 id={id} ref={headingRef} tabIndex={headingRef ? -1 : undefined}><NierTitleText>{title}</NierTitleText></h1>
    <p>{description}</p>
    <div className="work-actions">{children}</div>
  </header>
}

type VisibilityFilterProps = {
  entity: 'Task' | 'Bot'
  matched: number
  total: number
  visibleOnly: boolean
  onVisibilityChange: (visibleOnly: boolean) => void
  hasOtherFilters: boolean
  clearOtherFilters: () => void
}

export function VisibilityFilter({ entity, matched, total, visibleOnly, onVisibilityChange, hasOtherFilters, clearOtherFilters }: VisibilityFilterProps) {
  const toggle = useRef<HTMLButtonElement>(null)
  function clear() {
    onVisibilityChange(false)
    clearOtherFilters()
    // The reset button disappears. Keep keyboard focus in the filter row.
    toggle.current?.focus()
  }
  return <div className="work-results">
    <NierButton ref={toggle} className="work-visibility" aria-label={`仅显示 visible ${entity}`}
      aria-pressed={visibleOnly} onClick={() => onVisibilityChange(!visibleOnly)}>
      <span aria-hidden="true" />visible
    </NierButton>
    <p role="status">显示 {matched} / {total} 个 {entity}</p>
    {(visibleOnly || hasOtherFilters) && <NierButton variant="quiet" onClick={clear}>清除筛选</NierButton>}
  </div>
}
