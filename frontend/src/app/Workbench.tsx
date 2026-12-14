import type { ReactNode, Ref } from 'react'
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

export function VisibilityFilter({ entity, pressed, onToggle }: {
  entity: 'Task' | 'Bot'; pressed: boolean; onToggle: () => void
}) {
  return <NierButton className="work-visibility" aria-label={`仅显示 visible ${entity}`} aria-pressed={pressed} onClick={onToggle}>
    <span aria-hidden="true" />visible
  </NierButton>
}
