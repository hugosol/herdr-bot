import { useSyncExternalStore } from 'react'

// Component sizing and touch-target queries are independent of the page layout.
const MOBILE_QUERY = '(max-width: 900px)'
let media: MediaQueryList | undefined
const listeners = new Set<() => void>()

function isMobile() {
  media ??= window.matchMedia?.(MOBILE_QUERY)
  return media?.matches ?? false
}

function notifyAll() {
  for (const notify of listeners) notify()
}

function subscribe(notify: () => void) {
  if (!listeners.size) media?.addEventListener('change', notifyAll)
  listeners.add(notify)
  return () => {
    listeners.delete(notify)
    if (!listeners.size) {
      media?.removeEventListener('change', notifyAll)
      media = undefined
    }
  }
}

// Register CSS first so layout effects always measure the matching stylesheet.
export function bindViewport() {
  const sync = () => { document.documentElement.dataset.viewport = isMobile() ? 'mobile' : 'desktop' }
  sync()
  return subscribe(sync)
}

export function useIsMobile() {
  return useSyncExternalStore(subscribe, isMobile)
}
