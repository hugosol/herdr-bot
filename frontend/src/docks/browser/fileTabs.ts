import type { BrowseEntry } from '../../controllers/dockBrowserController'
import { readRecent, writeRecent } from '../recent'

const storageKey = 'pi-argonauts:docks:browser'

export type FileTabs = {
  paths: string[]
  temporary: string | null
  selected: string | null
}

export type BrowserState = {
  tabs: FileTabs
  expanded: Set<string>
  width: number
  collapsed: boolean
}

function restoredPaths(value: unknown): Set<string> {
  const result = new Set<string>()
  if (Array.isArray(value)) {
    for (const path of value) if (typeof path === 'string' && path) result.add(path)
  }
  return result
}

export function loadBrowser(dockId: string): BrowserState {
  const value = readRecent(storageKey, dockId)
  const saved = value && typeof value === 'object' ? value as Record<string, unknown> : {}
  const pinned = [...restoredPaths(saved.pinned)]
  const selected = typeof saved.selected === 'string' && pinned.includes(saved.selected)
    ? saved.selected : pinned.at(-1) ?? null
  return {
    tabs: { paths: pinned, selected, temporary: null },
    expanded: restoredPaths(saved.expanded),
    width: typeof saved.width === 'number' && saved.width >= 220 ? saved.width : 288,
    collapsed: saved.collapsed === true,
  }
}

export function saveBrowser(dockId: string, { tabs, expanded, width, collapsed }: BrowserState) {
  writeRecent(storageKey, dockId, {
    pinned: tabs.paths.filter(path => path !== tabs.temporary),
    selected: tabs.selected === tabs.temporary ? null : tabs.selected,
    expanded: [...expanded], width, collapsed,
  }, 30)
}

/** 仅根据成功读取的目录快照清理状态；恢复时不直接请求存储中记录的路径。 */
export function reconcile(state: BrowserState, entries: Map<string, BrowseEntry[]>): BrowserState {
  const { tabs } = state
  const kept = tabs.paths.filter(path => {
    const parent = path.slice(0, Math.max(0, path.lastIndexOf('/')))
    return entries.get(parent)?.some(entry => entry.kind === 'file' && entry.path === path)
  })
  return {
    ...state,
    expanded: new Set([...state.expanded].filter(path => entries.has(path))),
    tabs: {
      paths: kept,
      selected: tabs.selected && kept.includes(tabs.selected) ? tabs.selected : kept.at(-1) ?? null,
      temporary: tabs.temporary && kept.includes(tabs.temporary) ? tabs.temporary : null,
    },
  }
}

export function selectTab(tabs: FileTabs, path: string, pin = false): FileTabs {
  if (tabs.paths.includes(path)) {
    const temporary = pin && path === tabs.temporary ? null : tabs.temporary
    return tabs.selected === path && tabs.temporary === temporary ? tabs : { ...tabs, selected: path, temporary }
  }
  const replace = !pin && tabs.temporary !== null
  return {
    paths: replace ? tabs.paths.map(item => item === tabs.temporary ? path : item) : [...tabs.paths, path],
    selected: path,
    temporary: pin ? tabs.temporary : path,
  }
}

export function closeTab(tabs: FileTabs, path: string): FileTabs {
  const index = tabs.paths.indexOf(path)
  const paths = tabs.paths.filter(item => item !== path)
  return {
    paths,
    selected: path === tabs.selected ? paths[index] ?? paths.at(-1) ?? null : tabs.selected,
    temporary: path === tabs.temporary ? null : tabs.temporary,
  }
}
