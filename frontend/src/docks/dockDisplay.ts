/** 与 Agent 发起名称一致，取 Dock ID 的最后一个非空段。 */
export function dockDisplayName(dockId: string): string {
  const id = dockId.trim()
  const trimmed = id.replace(/[\\/]+$/, '')
  if (!trimmed) return id
  return trimmed.slice(Math.max(trimmed.lastIndexOf('/'), trimmed.lastIndexOf('\\')) + 1)
}
