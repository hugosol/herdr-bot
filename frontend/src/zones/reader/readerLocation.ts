export type ReaderLocation = {
  zoneId: string
  path: string
  scrollY: number
}

export function selectedReaderLocation(): ReaderLocation | null {
  const params = new URL(window.location.href).searchParams
  const zoneId = params.get('readerZone')
  const path = params.get('readerFile')
  if (!zoneId || !path) return null
  const scrollY = Number(params.get('readerScroll') ?? 0)
  return { zoneId, path, scrollY: Number.isFinite(scrollY) && scrollY >= 0 ? scrollY : 0 }
}

export function replaceReaderLocation(location: ReaderLocation | null): void {
  const url = new URL(window.location.href)
  if (location === null) {
    url.searchParams.delete('readerZone')
    url.searchParams.delete('readerFile')
    url.searchParams.delete('readerScroll')
  } else {
    url.searchParams.set('readerZone', location.zoneId)
    url.searchParams.set('readerFile', location.path)
    url.searchParams.set('readerScroll', String(Math.max(0, Math.round(location.scrollY))))
  }
  window.history.replaceState(window.history.state, '', url)
}
