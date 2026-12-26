import { useEffect, useEffectEvent, useRef, useState } from 'react'

import { describeDockFailure, fetchDocks, type DockList } from '../controllers/dockController'
import { fetchDockOverview, type DockSummary } from '../controllers/dockGitController'

type Progress =
  | { kind: 'registry' }
  | { kind: 'loading'; loaded: number }
  | { kind: 'ready' }
  | { kind: 'failed'; source: 'list' | 'overview'; message: string }

type Load = { controller: AbortController; queued: boolean }

export function useDockCatalog(active: boolean, editing: boolean, watchRevision: number) {
  const [list, setList] = useState<DockList | null>(null)
  const [summaries, setSummaries] = useState<ReadonlyMap<string, DockSummary>>(() => new Map())
  const [progress, setProgress] = useState<Progress>({ kind: 'registry' })
  const running = useRef<Load | null>(null)

  async function refresh(registry?: DockList) {
    if (running.current) {
      running.current.queued = true
      return
    }
    const load: Load = { controller: new AbortController(), queued: false }
    running.current = load
    const { signal } = load.controller
    try {
      do {
        load.queued = false
        if (!registry) {
          setProgress({ kind: 'registry' })
          const result = await fetchDocks()
          if (signal.aborted) return
          if (result.kind !== 'ok') {
            setProgress({ kind: 'failed', source: 'list', message: describeDockFailure(result, '列表读取') })
            return
          }
          registry = result
        }
        setList(registry)
        const { docks } = registry
        setSummaries(previous => {
          if (!previous.size || (previous.size === docks.length && docks.every(dock => previous.has(dock.path)))) return previous
          const retained = new Map<string, DockSummary>()
          for (const { path } of docks) {
            const summary = previous.get(path)
            if (summary) retained.set(path, summary)
          }
          return retained
        })
        let offset = 0
        while (offset < docks.length) {
          setProgress({ kind: 'loading', loaded: offset })
          const result = await fetchDockOverview(offset, signal)
          if (signal.aborted) return
          if (result.kind !== 'ok') {
            setProgress({ kind: 'failed', source: 'overview', message: result.kind === 'rejected'
              ? result.message : '无法读取 Dock 状态，请刷新页面。' })
            return
          }
          const batch = result.value
          // 另一台设备可能在两批之间改动登记顺序，不能把错位的结果拼进当前列表。
          if (!batch.length || batch.some((summary, i) => summary.path !== docks[offset + i]?.path)) {
            setProgress({ kind: 'failed', source: 'overview', message: 'Dock 登记列表已变化，请刷新页面。' })
            return
          }
          setSummaries(previous => {
            const next = new Map(previous)
            for (const summary of batch) next.set(summary.path, summary)
            return next
          })
          offset += batch.length
        }
        registry = undefined
      } while (load.queued)
      setProgress({ kind: 'ready' })
    } finally {
      if (running.current === load) running.current = null
    }
  }

  const enter = useEffectEvent(() => {
    if (!editing) void refresh()
  })
  useEffect(() => {
    if (!active) return
    enter()
    return () => {
      running.current?.controller.abort()
      running.current = null
    }
  }, [active])

  const onChange = useEffectEvent(() => {
    if (active && !editing && progress.kind !== 'failed') void refresh()
  })
  useEffect(() => {
    if (watchRevision > 0) onChange()
  }, [watchRevision])

  return { list, setList, summaries, progress, refresh }
}
