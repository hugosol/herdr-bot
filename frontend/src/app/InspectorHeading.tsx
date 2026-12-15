import type { ReactNode } from 'react'
import { NierTitleText } from './NierTitleText'
import './inspector.css'

export function InspectorHeading({ title, meta, children }: { title: string; meta?: ReactNode; children?: ReactNode }) {
  return <header className="nier-toolbar inspector-heading">
    <h1><NierTitleText>{title}</NierTitleText></h1>
    {meta && <div className="inspector-meta">{meta}</div>}
    {children && <div className="inspector-actions">{children}</div>}
  </header>
}
