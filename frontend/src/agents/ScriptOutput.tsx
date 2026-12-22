import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from 'react'
import { fetchScriptOutputPreviews, type OrchestrateTool, type ScriptOutputObservation } from '../controllers/agentController'

type PreviewRead = { observation?: ScriptOutputObservation; unavailable?: boolean }
const emptyPreviewReads = new Map<string, PreviewRead>()

function samePreview(left?: ScriptOutputObservation, right?: ScriptOutputObservation) {
  if (left === right) return true
  if (!left || !right || left.state !== right.state || left.saveFailed !== right.saveFailed) return false
  const a = left.preview
  const b = right.preview
  if (!a || !b) return a === b
  return a.lastOutputAt === b.lastOutputAt && a.lines.length === b.lines.length && a.lines.every((line, index) => line === b.lines[index])
}

const Reads = createContext<ReadonlyMap<string, PreviewRead>>(emptyPreviewReads)
const WatchNode = createContext<((id: string) => () => void) | undefined>(undefined)

export function ScriptPreviews({ agentId, tools, active, historical = false, nodesVisible = false, children }: {
  agentId: string
  tools?: OrchestrateTool[]
  active: boolean
  historical?: boolean
  nodesVisible?: boolean
  children: ReactNode
}) {
  const [expanded, setExpanded] = useState(() => new Set<string>())
  const watch = useCallback((id: string) => {
    setExpanded(current => new Set(current).add(id))
    return () => setExpanded(current => {
      const next = new Set(current)
      next.delete(id)
      return next
    })
  }, [])
  // A second view of the same attempt must not restart its in-flight read or timer.
  const attempts = useMemo(() => {
    const pending = new Map<string, boolean>()
    for (const tool of tools ?? []) {
      if (tool.dispatchAttempt) pending.set(tool.dispatchAttempt.attemptId, !historical && tool.status !== 'done')
    }
    if (nodesVisible) {
      for (const id of expanded) if (!pending.has(id)) pending.set(id, false)
    }
    return JSON.stringify([...pending])
  }, [tools, historical, expanded, nodesVisible])
  const reads = useScriptOutputPreviews(agentId, attempts, active)
  return <WatchNode.Provider value={watch}><Reads.Provider value={reads}>{children}</Reads.Provider></WatchNode.Provider>
}

function useScriptOutputPreviews(agentId: string, attempts: string, active: boolean) {
  const [read, setRead] = useState<{ agentId: string; attempts: Map<string, PreviewRead> }>()
  useEffect(() => {
    if (!active) return
    const pending = new Map<string, boolean>(JSON.parse(attempts))
    if (!pending.size) return
    const controller = new AbortController()
    let timer: number | undefined
    async function refresh(ids: string[]) {
      const updates = new Map<string, PreviewRead>()
      const refreshIds: string[] = []
      for (let start = 0; start < ids.length; start += 128) {
        const batch = ids.slice(start, start + 128)
        const result = await fetchScriptOutputPreviews(agentId, batch, controller.signal)
        if (controller.signal.aborted) return
        for (const attempt of batch) {
          const observation = result.kind === 'ok' && Object.hasOwn(result.value.previews, attempt) ? result.value.previews[attempt] : undefined
          const unavailable = result.kind !== 'ok' || observation?.state === 'unavailable'
          updates.set(attempt, { observation, unavailable })
          if (observation?.state === 'tracking' || (!observation && pending.get(attempt)) || unavailable) refreshIds.push(attempt)
        }
      }
      setRead(previous => {
        const old = previous?.agentId === agentId ? previous.attempts : emptyPreviewReads
        let next: Map<string, PreviewRead> | undefined
        for (const [attempt, update] of updates) {
          const before = old.get(attempt)
          const current = update.unavailable && before?.observation?.preview ? { ...update, observation: before.observation } : update
          if (before && before.unavailable === current.unavailable && samePreview(before.observation, current.observation)) continue
          next ??= new Map(old)
          next.set(attempt, current)
        }
        return next ? { agentId, attempts: next } : previous
      })
      if (refreshIds.length) timer = window.setTimeout(() => void refresh(refreshIds), 500)
    }
    void refresh([...pending.keys()])
    return () => { controller.abort(); window.clearTimeout(timer) }
  }, [active, attempts, agentId])
  return read?.agentId === agentId ? read?.attempts ?? emptyPreviewReads : emptyPreviewReads
}

export function ScriptOutput({ attemptId, known, node = false }: { attemptId: string; known: boolean; node?: boolean }) {
  const watch = useContext(WatchNode)
  useEffect(() => {
    if (node) return watch?.(attemptId)
  }, [watch, attemptId, node])
  const read = useContext(Reads).get(attemptId)
  const { observation, unavailable } = read ?? {}
  if (!known && !observation) return null
  const preview = observation?.preview
  const status = unavailable || observation?.state === 'unavailable' ? '无法读取脚本输出预览'
    : observation?.state === 'tracking' ? (preview ? '正在跟踪 · 最近已保存' : '正在跟踪，等待输出')
    : observation?.state === 'finished' ? '执行已结束 · 最后保存'
    : observation?.state === 'interrupted' ? '跟踪已中断 · 最后保存'
    : read ? '无已保存的输出预览' : '正在读取脚本输出预览…'
  return <section className="orchestrate-script-preview" aria-label="脚本输出预览">
    <p>脚本输出预览 · {status}{observation?.saveFailed && ' · 最新输出未能保存'}</p>
    {preview && <pre tabIndex={0}>{preview.lines.join('\n')}</pre>}
  </section>
}
