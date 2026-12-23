import { useEffect, useRef, type PointerEvent } from 'react'

// Pointer capture keeps the handle active even after it scrolls out of view.
// Look up the row by height, independent of horizontal finger drift.
function rowAt(rows: HTMLCollection, y: number) {
  let first = 0
  let last = rows.length - 1
  while (first < last) {
    const mid = (first + last) >>> 1
    if (rows[mid].getBoundingClientRect().bottom > y) last = mid
    else first = mid + 1
  }
  return first
}

// A fast touch drag can start a browser fling that consumes the next tap, even with touch-action: none.
function bindTouchDrag(handle: HTMLButtonElement | null) {
  if (!handle) return
  const start = (event: TouchEvent) => {
    if (!handle.disabled && event.cancelable) event.preventDefault()
  }
  handle.addEventListener('touchstart', start, { passive: false })
  return () => handle.removeEventListener('touchstart', start)
}

type Drag = {
  pointerId: number
  startY: number
  y: number
  rows: HTMLCollection
  destination: number
  frame: number | null
}

function clearDrag(drag: Drag) {
  if (drag.frame !== null) cancelAnimationFrame(drag.frame)
  drag.rows[drag.destination]?.removeAttribute('data-drop')
}

type Props = {
  id: string
  index: number
  disabled: boolean
  onMove: (from: number, to: number) => void
}

export function DockOrderHandle({ id, index, disabled, onMove }: Props) {
  const current = useRef<Drag | null>(null)

  function cancel() {
    if (current.current) clearDrag(current.current)
    current.current = null
  }
  useEffect(() => cancel, [index, disabled])

  function start(event: PointerEvent<HTMLButtonElement>) {
    if (!event.isPrimary || event.button !== 0 || current.current) return
    const handle = event.currentTarget
    handle.setPointerCapture(event.pointerId)
    current.current = {
      pointerId: event.pointerId,
      startY: event.clientY,
      y: event.clientY,
      rows: handle.closest('ul')!.children,
      destination: index,
      frame: null,
    }
  }

  function update(drag: Drag) {
    const destination = rowAt(drag.rows, drag.y)
    if (drag.destination !== destination) {
      drag.rows[drag.destination].removeAttribute('data-drop')
      drag.destination = destination
      if (destination !== index) drag.rows[destination].setAttribute('data-drop', destination < index ? 'before' : 'after')
    }
  }

  function scroll(drag: Drag) {
    const edge = Math.min(72, window.innerHeight / 5)
    const distance = drag.y < edge ? drag.y - edge : Math.max(0, drag.y - window.innerHeight + edge)
    if (!distance) return
    const previous = window.scrollY
    window.scrollBy(0, Math.max(-20, Math.min(20, distance / 3)))
    if (window.scrollY === previous) return
    update(drag)
    drag.frame = requestAnimationFrame(() => {
      drag.frame = null
      scroll(drag)
    })
  }

  function move(event: PointerEvent<HTMLButtonElement>) {
    const drag = current.current
    if (!drag || drag.pointerId !== event.pointerId) return
    drag.y = event.clientY
    if (drag.destination === index && Math.abs(drag.y - drag.startY) < 5) return
    update(drag)
    if (drag.frame === null) scroll(drag)
  }

  function finish(event: PointerEvent<HTMLButtonElement>) {
    const drag = current.current
    if (!drag || drag.pointerId !== event.pointerId) return
    cancel()
    if (drag.destination !== index) onMove(index, drag.destination)
  }

  return (
    <button
      type="button"
      ref={bindTouchDrag}
      className="dock-item__handle"
      disabled={disabled}
      aria-label={`排序 ${id}`}
      aria-keyshortcuts="ArrowUp ArrowDown"
      title="拖动排序，或按上下方向键移动"
      onPointerDown={start}
      onPointerMove={move}
      onPointerUp={finish}
      onPointerCancel={cancel}
      onLostPointerCapture={cancel}
      onKeyDown={event => {
        if (event.key === 'Escape') cancel()
        if (current.current || (event.key !== 'ArrowUp' && event.key !== 'ArrowDown')) return
        event.preventDefault()
        onMove(index, index + (event.key === 'ArrowUp' ? -1 : 1))
      }}
    />
  )
}
