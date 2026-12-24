import { replaceReaderLocation, saveReaderProgress, selectedReaderLocation } from './readerLocation'

export type ReaderScroll = {
  flush: () => number
  stop: () => void
}

/** WebKit 不向禁脚本的 sandbox 文档交付 scroll 事件；从父页面采样，不放宽 sandbox。 */
export function trackReaderScroll(scroller: Element, dockId: string, path: string): ReaderScroll {
  let scrollY: number | undefined
  let saved: number | undefined
  let timer: number | undefined
  const save = (updateUrl: boolean) => {
    window.clearTimeout(timer)
    scrollY = Math.max(0, Math.round(scroller.scrollTop))
    if (saved === scrollY) return scrollY
    saved = scrollY
    const location = { dockId, path, scrollY }
    saveReaderProgress(location)
    // 回退时地址栏已经切到目标，旧文档仍可见，不能把旧位置写到新条目。
    if (updateUrl) {
      const selected = selectedReaderLocation()
      if (selected?.dockId === dockId && selected.path === path && selected.scrollY !== scrollY) {
        replaceReaderLocation(location)
      }
    }
    return scrollY
  }
  const flush = () => save(true)
  const onVisibility = () => {
    if (document.visibilityState === 'hidden') flush()
  }
  const poll = window.setInterval(() => {
    const next = Math.max(0, Math.round(scroller.scrollTop))
    if (next === scrollY) return
    scrollY = next
    window.clearTimeout(timer)
    timer = window.setTimeout(flush, 200)
  }, 100)
  window.addEventListener('pagehide', flush)
  document.addEventListener('visibilitychange', onVisibility)
  flush()
  return {
    flush,
    stop() {
      window.clearInterval(poll)
      window.removeEventListener('pagehide', flush)
      document.removeEventListener('visibilitychange', onVisibility)
      save(false)
    },
  }
}
