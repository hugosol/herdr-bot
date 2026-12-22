export type ConfigEntry = { key: string; value: unknown }
type ConfigKey = string | number
export type ConfigNodes = Map<ConfigKey, ConfigNode>
export type ConfigNode =
  | { kind: 'value'; value: unknown }
  | { kind: 'group'; children: ConfigNodes }

export function pathSegments(path: string): ConfigKey[] {
  const tokens = /(?:^|\.)([A-Za-z0-9_-]+)|\[(\d+|"(?:[^"\\]|\\.)*")\]/g
  const segments: ConfigKey[] = []
  let end = 0
  if (path.startsWith('.')) throw new Error('配置键格式无效。')
  for (const match of path.matchAll(tokens)) {
    if (match.index !== end) throw new Error('配置键格式无效。')
    try {
      segments.push(match[1] ?? JSON.parse(match[2]))
    } catch {
      throw new Error('配置键格式无效。')
    }
    end = match.index + match[0].length
  }
  if (end !== path.length || segments.length === 0) throw new Error('配置键格式无效。')
  return segments
}

function valueNode(value: unknown): ConfigNode {
  if (value !== null && typeof value === 'object') {
    const entries: [ConfigKey, unknown][] = Array.isArray(value)
      ? value.map((item, index) => [index, item])
      : Object.entries(value)
    if (entries.length > 0) {
      return { kind: 'group', children: new Map(entries.map(([key, item]) => [key, valueNode(item)])) }
    }
  }
  return { kind: 'value', value }
}

export function configTree(entries: ConfigEntry[]): ConfigNodes {
  const root = new Map<ConfigKey, ConfigNode>()
  for (const entry of entries) {
    const segments = pathSegments(entry.key)
    let children = root
    for (const [index, segment] of segments.entries()) {
      if (index === segments.length - 1) {
        if (children.has(segment)) throw new Error('配置键重复或层级冲突。')
        children.set(segment, valueNode(entry.value))
      } else {
        let node = children.get(segment)
        if (!node) {
          node = { kind: 'group', children: new Map() }
          children.set(segment, node)
        }
        if (node.kind !== 'group') throw new Error('配置键层级冲突。')
        children = node.children
      }
    }
  }
  const groups: [ConfigKey, ConfigNode][] = []
  for (const [key, node] of root) {
    if (node.kind !== 'group') continue
    groups.push([key, node])
    root.delete(key)
  }
  for (const [key, node] of groups) root.set(key, node)
  return root
}

export function configLabel(key: ConfigKey): string {
  if (typeof key === 'number') return `[${key}]`
  return /^[A-Za-z0-9_-]+$/.test(key) ? key : JSON.stringify(key)
}
