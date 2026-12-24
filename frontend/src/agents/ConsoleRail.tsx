import { type ReactNode, useLayoutEffect, useRef, useState } from 'react'

type Side = 'left' | 'right'
type Preferences = { left?: number; right?: number; listClosed?: boolean; detailsClosed?: boolean }
const key = 'console.sidebars'

function load(): Preferences {
  try {
    const saved = JSON.parse(localStorage.getItem(key) ?? 'null')
    return {
      left: Number.isSafeInteger(saved?.left) ? saved.left : undefined,
      right: Number.isSafeInteger(saved?.right) ? saved.right : undefined,
      listClosed: saved?.listClosed === true,
      detailsClosed: typeof saved?.detailsClosed === 'boolean' ? saved.detailsClosed : undefined,
    }
  } catch { return {} }
}

export function useConsoleRails() {
  const [preferences, setPreferences] = useState(load)
  function save(changes: Preferences) {
    const next = { ...preferences, ...changes }
    setPreferences(next)
    try { localStorage.setItem(key, JSON.stringify(next)) } catch { /* Keep in-page preferences. */ }
  }
  return { preferences, save }
}

export function ConsoleRail({ side, id, width, closed, onResize, children }: {
  side: Side; id: string; width?: number; closed: boolean; onResize: (width: number) => void; children: ReactNode
}) {
  const panel = useRef<HTMLDivElement>(null)
  const handle = useRef<HTMLDivElement>(null)
  const drag = useRef<{ pointer: number; start: number; width: number } | null>(null)
  const direction = side === 'left' ? 1 : -1
  useLayoutEffect(() => {
    const area = panel.current!
    const separator = handle.current!
    if (closed) return
    const observer = new ResizeObserver(() => {
      const total = area.closest('.console-workspace')!.clientWidth
      if (total) separator.setAttribute('aria-valuenow', String(Math.round(100 * area.offsetWidth / total)))
    })
    observer.observe(area)
    observer.observe(area.closest('.console-workspace')!)
    return () => observer.disconnect()
  }, [closed])

  // CSS clamps the width against available space. Only commit a user resize, not a window resize.
  function resize(delta: number, commit: boolean) {
    const area = panel.current!
    area.style.width = `${Math.max(0, (drag.current?.width ?? area.offsetWidth) + direction * delta)}px`
    if (commit) {
      drag.current = null
      const actual = area.offsetWidth
      area.style.width = `${actual}px`
      onResize(actual)
    }
  }
  return <div className="console-rail" data-side={side} id={id} hidden={closed} ref={panel} style={{ width }}>
    {children}
    <div ref={handle} role="separator" tabIndex={0} className="console-resize" aria-orientation="vertical"
      aria-label={side === 'left' ? '调整会话列表宽度' : '调整执行详情宽度'} aria-controls={id}
      title="拖动或按左右方向键调整宽度"
      onPointerDown={event => {
        if (event.button !== 0 || !event.isPrimary) return
        event.currentTarget.setPointerCapture(event.pointerId)
        drag.current = { pointer: event.pointerId, start: event.clientX, width: panel.current!.offsetWidth }
      }}
      onPointerMove={event => {
        if (drag.current?.pointer === event.pointerId) resize(event.clientX - drag.current.start, false)
      }}
      onPointerUp={event => {
        if (drag.current?.pointer === event.pointerId) resize(event.clientX - drag.current.start, true)
      }}
      onLostPointerCapture={() => {
        if (!drag.current) return
        drag.current = null
        panel.current!.style.width = width === undefined ? '' : `${width}px`
      }}
      onKeyDown={event => {
        if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return
        event.preventDefault()
        resize(event.key === 'ArrowRight' ? 16 : -16, true)
      }} />
  </div>
}
