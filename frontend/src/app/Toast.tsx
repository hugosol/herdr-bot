import { useCallback, useEffect, useRef, useState } from 'react'
import './toast.css'

const durations = { success: 2000, info: 3000, error: 5000 }
type Message = { kind: keyof typeof durations; text: string }

/** Render the slot inside the active modal, if any, so it isn't behind the backdrop. */
export function useToast(active: boolean, testId?: string) {
  const [current, setCurrent] = useState<(Message & { id: number }) | null>(null)
  const sequence = useRef(0)
  const setToast = useCallback((message: Message | null) => {
    setCurrent(message && { ...message, id: ++sequence.current })
  }, [])
  const dismiss = useCallback(() => setCurrent(null), [])

  // Hidden tabs stay mounted and may still receive an outstanding request's result.
  useEffect(() => {
    if (!active && current) dismiss()
  }, [active, current, dismiss])

  const toast = active && current && (
    <Toast key={current.id} message={current} onDismiss={dismiss} testId={testId} />
  )
  return { toast, setToast }
}

function Toast({ message, onDismiss, testId }: { message: Message; onDismiss: () => void; testId?: string }) {
  const duration = durations[message.kind]
  const remaining = useRef(duration)
  const [hovered, setHovered] = useState(false)
  const [focused, setFocused] = useState(false)
  const paused = hovered || focused

  useEffect(() => {
    if (paused) return
    const start = performance.now()
    const timer = window.setTimeout(onDismiss, remaining.current)
    return () => {
      window.clearTimeout(timer)
      remaining.current -= performance.now() - start
    }
  }, [paused, onDismiss])

  return (
    <div className="toast" data-kind={message.kind} data-testid={testId}
      style={{ animationDuration: `${duration}ms`, animationPlayState: paused ? 'paused' : 'running' }}
      onPointerEnter={event => { if (event.pointerType !== 'touch') setHovered(true) }}
      onPointerLeave={() => setHovered(false)}>
      <span role={message.kind === 'error' ? 'alert' : 'status'}>{message.text}</span>
      <button type="button" aria-label="关闭提示" onClick={onDismiss}
        onFocus={() => setFocused(true)} onBlur={() => setFocused(false)}>
        <svg aria-hidden="true" width="16" height="16" viewBox="0 0 16 16" stroke="currentColor" strokeWidth="1.5">
          <path d="M3 3l10 10M13 3L3 13" />
        </svg>
      </button>
    </div>
  )
}
