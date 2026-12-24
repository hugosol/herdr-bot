/* From Uiverse.io by Novaxlo - https://uiverse.io/Novaxlo/young-bird-76
 * MIT License, Copyright (c) Novaxlo (Novaxlo)
 */
import { useEffect, type RefObject } from 'react'

/** The shared controls render adjacent labels and inputs, not fixed-height rows. */
export function useAgentFieldHighlight(body: RefObject<HTMLDivElement | null>, enabled: boolean) {
  useEffect(() => {
    if (!enabled) return
    const panel = body.current!
    let active: HTMLElement | null = null
    let label: HTMLElement | null = null

    function measure() {
      if (!active || !panel.contains(active) || active.matches(':disabled')) {
        panel.removeAttribute('data-highlight')
        return
      }
      const first = label ?? active
      const top = Math.min(first.offsetTop, active.offsetTop)
      const bottom = Math.max(first.offsetTop + first.offsetHeight, active.offsetTop + active.offsetHeight)
      // Clip a full-size backdrop so rapid moves between columns cannot create scrollbars.
      const right = panel.clientWidth - active.offsetLeft - active.offsetWidth
      const inset = [top - 6, right - 8, panel.clientHeight - bottom - 6, first.offsetLeft - 8]
      panel.style.setProperty('--field-band', `inset(${inset.join('px ')}px round var(--nier-inset-radius))`)
      panel.dataset.highlight = ''
    }

    const observer = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(measure)
    function highlight(target: EventTarget | null) {
      let field = target instanceof Element && panel.contains(target)
        ? target.closest<HTMLElement>('.launch-picker, label, select, textarea, input')
        : null
      if (field instanceof HTMLLabelElement) field = field.control
      if (field?.matches(':disabled')) field = null
      if (field === active) return
      observer?.disconnect()
      active?.removeAttribute('data-active-field')
      label?.removeAttribute('data-active-field')
      active = field
      label = field instanceof HTMLButtonElement || field instanceof HTMLSelectElement || field instanceof HTMLTextAreaElement || field instanceof HTMLInputElement
        ? field.labels?.[0] ?? null : null
      if (field instanceof HTMLInputElement && label) active = label
      if (active) {
        active.dataset.activeField = ''
        if (label) label.dataset.activeField = ''
        observer?.observe(panel)
        observer?.observe(active)
      }
      measure()
    }

    function hover(event: PointerEvent) {
      if (event.pointerType !== 'mouse' || event.target === panel || event.target === active) return
      highlight(event.target)
    }
    function focus(event: FocusEvent) { highlight(event.target) }
    function blur(event: FocusEvent) { highlight(event.relatedTarget) }
    function leave() { highlight(document.activeElement) }
    panel.addEventListener('pointermove', hover)
    panel.addEventListener('pointerleave', leave)
    panel.addEventListener('focusin', focus)
    panel.addEventListener('focusout', blur)
    return () => {
      observer?.disconnect()
      panel.removeEventListener('pointermove', hover)
      panel.removeEventListener('pointerleave', leave)
      panel.removeEventListener('focusin', focus)
      panel.removeEventListener('focusout', blur)
    }
  }, [body, enabled])
}
