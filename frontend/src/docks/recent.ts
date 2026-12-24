// Keep each list in recency order. IDs are data, not object keys (Dock IDs and paths are user supplied).
type Entry = [string, unknown]

function recent(key: string): Entry[] {
  try {
    const items: unknown = JSON.parse(localStorage.getItem(key) ?? '[]')
    return Array.isArray(items)
      ? items.filter((item): item is Entry => Array.isArray(item) && typeof item[0] === 'string')
      : []
  } catch {
    return []
  }
}

export function readRecent(key: string, id: string): unknown {
  return recent(key).find(([candidate]) => candidate === id)?.[1]
}

export function writeRecent(key: string, id: string, value: unknown, limit: number): void {
  const items = recent(key)
  const previous = items.findIndex(([candidate]) => candidate === id)
  if (previous !== -1) items.splice(previous, 1)
  items.unshift([id, value])
  if (items.length > limit) items.length = limit
  try {
    localStorage.setItem(key, JSON.stringify(items))
  } catch {
    // Storage can be disabled or full. Browsing must still work in memory.
  }
}
