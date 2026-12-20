/* From Uiverse.io by ElSombrero2 - https://uiverse.io/ElSombrero2/tricky-robin-67
 * MIT License, Copyright (c) ElSombrero2 (Rakotondrasoa Nirilala)
 */
import { useState, type ReactNode } from 'react'
import type { Task } from '../controllers/taskController'
import './task-card.css'

type TaskCardProps = {
  task: Task
  model: string
  thinking: string
  onLaunch?: () => void
  children: ReactNode
}

export function TaskCard({ task, model, thinking, onLaunch, children }: TaskCardProps) {
  const [flipped, setFlipped] = useState(false)

  return <li className="task-card" data-testid="task-item" data-task-id={task.id} title={task.name}>
    {onLaunch && <button type="button" className="task-card__launch" data-testid="task-create-chat"
      aria-label={`发起 Chat：${task.name}`} aria-haspopup="dialog" onClick={onLaunch} />}
    <button type="button" className="task-card__flip" aria-label={`翻转卡片：${task.name}`}
      aria-pressed={flipped} onClick={() => setFlipped(!flipped)}>
      <svg aria-hidden="true" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8">
        <path d="M20 10a8 8 0 0 0-14-3L3 10m0-6v6h6m-5 4a8 8 0 0 0 14 3l3-3m0 6v-6h-6" />
      </svg>
    </button>
    <div className="task-card__content">
      <div className="task-card__front"><h2>{task.name}</h2></div>
      <div className="task-card__back">
        <div className="task-card__lights" aria-hidden="true"><span /></div>
        <strong aria-hidden="true">{task.name}</strong>
        <div className="task-card__info">
          <div>{model}</div>
          <div>思考：{thinking}</div>
        </div>
        <div className="task-card__actions">{children}</div>
      </div>
    </div>
  </li>
}
