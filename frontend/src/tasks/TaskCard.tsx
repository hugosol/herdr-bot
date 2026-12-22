/* From Uiverse.io by ElSombrero2 - https://uiverse.io/ElSombrero2/tricky-robin-67
 * MIT License, Copyright (c) ElSombrero2 (Rakotondrasoa Nirilala)
 */
import { useState, type ReactNode } from 'react'
import type { Task } from '../controllers/taskController'
import './task-card.css'
import './card-styles/default.css'
import './card-styles/starfield.css'
import './card-styles/lights.css'

export const cardStyles = [
  { id: 'default', label: '默认' },
  { id: 'starfield', label: '星空' },
  { id: 'lights', label: '浮光' },
] as const

export const defaultCardStyle = {
  front: 'default',
  back: 'lights',
} as const satisfies Record<'front' | 'back', typeof cardStyles[number]['id']>
const unavailableCardStyle = { front: undefined, back: defaultCardStyle.back }

type FaceProps = {
  task: Pick<Task, 'name' | 'cardStyle'>
  model: string
  thinking: string
  face: 'front' | 'back'
}

type TaskCardProps = Omit<FaceProps, 'face'> & {
  task: Task
  onLaunch?: () => void
  children: ReactNode
}

const visibleCards = new Set<Element>()

function syncMotion() {
  for (const card of visibleCards) card.toggleAttribute('data-playing', !document.hidden)
}

const viewport = typeof IntersectionObserver === 'undefined' ? null : new IntersectionObserver(entries => {
  for (const { target, isIntersecting } of entries) {
    if (isIntersecting) visibleCards.add(target)
    else visibleCards.delete(target)
    target.toggleAttribute('data-playing', isIntersecting && !document.hidden)
  }
})

let observedCards = 0

function observeCard(card: HTMLElement | null) {
  if (!viewport || !card) return
  if (++observedCards === 1) document.addEventListener('visibilitychange', syncMotion)
  viewport.observe(card)
  return () => {
    viewport.unobserve(card)
    visibleCards.delete(card)
    if (--observedCards === 0) document.removeEventListener('visibilitychange', syncMotion)
  }
}

function CardFace({ task, model, thinking, face, children, disabled }: FaceProps & { children?: ReactNode; disabled?: boolean }) {
  const style = disabled
    ? unavailableCardStyle[face]
    : cardStyles.find(option => option.id === task.cardStyle?.[face])?.id ?? defaultCardStyle[face]
  return <div className={`task-card__${face}`} data-style={style}>
    {style && style !== 'default' && <div className="task-card__art" aria-hidden="true"><span /></div>}
    {face === 'front' ? <h2>{task.name || 'Task'}</h2> : <>
      <strong aria-hidden="true">{task.name || 'Task'}</strong>
      <div className="task-card__info">
        <div>{model}</div>
        <div>思考：{thinking}</div>
      </div>
      <div className="task-card__actions">{children}</div>
    </>}
  </div>
}

export function TaskCardPreview(props: FaceProps) {
  return <div ref={observeCard} className="task-card task-card--preview" aria-hidden="true">
    <CardFace {...props} />
  </div>
}

export function TaskCard({ task, model, thinking, onLaunch, children }: TaskCardProps) {
  const [flipped, setFlipped] = useState(false)

  return <li ref={observeCard} className="task-card" data-testid="task-item" data-task-id={task.id} title={task.name}>
    {onLaunch && <button type="button" className="task-card__launch" data-testid="task-launch-agent"
      aria-label={`发起 Agent：${task.name}`} aria-haspopup="dialog" onClick={onLaunch} />}
    <button type="button" className="task-card__flip" aria-label={`翻转卡片：${task.name}`}
      aria-pressed={flipped} onClick={() => setFlipped(!flipped)}>
      <svg aria-hidden="true" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8">
        <path d="M20 10a8 8 0 0 0-14-3L3 10m0-6v6h6m-5 4a8 8 0 0 0 14 3l3-3m0 6v-6h-6" />
      </svg>
    </button>
    <div className="task-card__content">
      <CardFace face="front" task={task} disabled={!onLaunch} model={model} thinking={thinking} />
      <CardFace face="back" task={task} disabled={!onLaunch} model={model} thinking={thinking}>{children}</CardFace>
    </div>
  </li>
}
