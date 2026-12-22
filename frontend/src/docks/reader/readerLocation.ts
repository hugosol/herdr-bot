import { readRecent, writeRecent } from '../recent'

export type ReaderLocation = {
  dockId: string
  path: string
  scrollY: number
}

const PROGRESS_KEY = 'dock.reader.progress'

export function readerProgress(dockId: string, path: string): number {
  const value = readRecent(PROGRESS_KEY, JSON.stringify([dockId, path]))
  return typeof value === 'number' && Number.isFinite(value) && value >= 0 ? value : 0
}

export function saveReaderProgress({ dockId, path, scrollY }: ReaderLocation): void {
  writeRecent(PROGRESS_KEY, JSON.stringify([dockId, path]), scrollY, 500)
}

export function selectedReaderLocation(): ReaderLocation | null {
  const params = new URL(window.location.href).searchParams
  const dockId = params.get('readerDock')
  const path = params.get('readerFile')
  if (!dockId || !path) return null
  const scrollY = Number(params.get('readerScroll') || NaN)
  return { dockId, path, scrollY: Number.isFinite(scrollY) && scrollY >= 0 ? scrollY : readerProgress(dockId, path) }
}

function readerUrl(location: ReaderLocation | null): URL {
  const url = new URL(window.location.href)
  if (location === null) {
    url.searchParams.delete('readerDock')
    url.searchParams.delete('readerFile')
    url.searchParams.delete('readerScroll')
  } else {
    url.searchParams.set('readerDock', location.dockId)
    url.searchParams.set('readerFile', location.path)
    url.searchParams.set('readerScroll', String(Math.max(0, Math.round(location.scrollY))))
  }
  return url
}

/** 只计算本次阅读中新开的文档，刷新保留层数，复制链接打开则从零开始。 */
export function readerDepth(): number {
  return window.history.state?.htmlReaderDepth ?? 0
}

export function pushReaderLocation(location: ReaderLocation): void {
  window.history.pushState({ ...window.history.state, htmlReaderDepth: readerDepth() + 1 }, '', readerUrl(location))
}

export function replaceReaderLocation(location: ReaderLocation | null): void {
  let state = window.history.state
  if (location === null && state?.htmlReaderDepth !== undefined) {
    state = { ...state }
    delete state.htmlReaderDepth
  }
  window.history.replaceState(state, '', readerUrl(location))
}
