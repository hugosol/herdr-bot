import { useEffect, useRef, useState } from 'react'
import { listBots, type Bot } from '../controllers/botController'
import type { WorkflowMap } from '../controllers/schedulerController'
import { fetchTasks, type Task } from '../controllers/taskController'
import { listRuns, loadRun, loadRunMap, type RunDetail, type RunEntry } from '../controllers/workflowController'

export type CurrentDefinition = { map: WorkflowMap | null; mapError: string | null; bots: Bot[]; tasks: Task[]; catalogErrors: string[] }
type Snapshot = { id: string | null; entries: RunEntry[]; detail: RunDetail | null; current: CurrentDefinition | null; at: number | null; definitionsPending?: boolean }

// These reads belong to the same refresh cycle as the Run facts. Keeping them
// here prevents a slow definition/catalog read overlapping the next poll.
async function currentDefinition(detail: RunDetail, visible: () => boolean): Promise<CurrentDefinition | null> {
  if (detail.kind === 'execution' && !detail.run) return null
  const current: CurrentDefinition = { map: null, mapError: null, bots: [], tasks: [], catalogErrors: [] }
  try {
    current.map = await loadRunMap(detail.id)
  } catch (error) { current.mapError = error instanceof Error ? error.message : 'Map 无法读取。' }
  if (detail.kind === 'prepared' || !visible()) return current
  try {
    const catalog = await listBots()
    current.bots = catalog.bots
    current.catalogErrors.push(...(catalog.problems ?? []).map(problem => problem.message))
  } catch (error) { current.catalogErrors.push(`Bot 名称不可读：${String(error)}`) }
  if (!visible()) return current
  const tasks = await fetchTasks()
  if (tasks.kind === 'ok') current.tasks = tasks.tasks
  else current.catalogErrors.push('Task 目录不可读；显示保存标识。')
  return current
}

export function useWorkflowRefresh(id: string | null, active: boolean) {
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null)
  const [error, setError] = useState<string | null>(null)
  const inFlight = useRef<Promise<void> | null>(null)
  const interval = useRef(5000)
  const revision = useRef(0)
  const refresh = useRef(() => {})
  useEffect(() => {
    let valid = true
    let waiting = false
    let polling = true
    let timer: number | undefined
    const visible = () => valid && active && document.visibilityState === 'visible'
    const clear = () => { clearTimeout(timer); timer = undefined }
    const query = (waitForCurrent = false) => {
      clear()
      if (!visible()) return
      if (inFlight.current) {
        // Returning to this page must query immediately after the old request
        // settles; repeated manual clicks during that request are coalesced.
        if (waitForCurrent && !waiting) {
          waiting = true
          void inFlight.current.then(() => { waiting = false; if (visible()) query() })
        }
        return
      }
      const requestRevision = revision.current
      const request = async () => {
        try {
          const listing = await listRuns()
          interval.current = listing.pollIntervalSeconds * 1000
          if (!visible()) return
          const detail = id ? await loadRun(id) : null
          if (!visible()) return
          polling = detail?.kind !== 'prepared'
          // A script may be reading a real definition file while its execution
          // facts are already available. Do not hide those facts behind catalogs.
          if (detail && requestRevision === revision.current) {
            setSnapshot(previous => ({ id, entries: listing.runs, detail, at: previous?.id === id ? previous.at : null, definitionsPending: true,
              current: previous?.id === id && previous.detail?.kind === detail.kind && previous.current ? previous.current : { map: null, mapError: null, bots: [], tasks: [], catalogErrors: [] },
            }))
          }
          const current = detail ? await currentDefinition(detail, visible) : null
          if (visible() && requestRevision === revision.current) {
            setSnapshot({ id, entries: listing.runs, detail, current, at: Date.now() })
            setError(null)
          }
        } catch (failure) {
          if (valid && requestRevision === revision.current) setError(failure instanceof Error ? failure.message : '查询未取得有效响应。')
        }
      }
      inFlight.current = request().finally(() => {
        inFlight.current = null
        if (polling && visible() && !waiting) {
          const due = Date.now() + interval.current
          const tick = () => {
            const remaining = due - Date.now()
            if (remaining <= 0) query()
            else timer = window.setTimeout(tick, Math.min(remaining, 2_147_483_647))
          }
          tick()
        }
      })
    }
    refresh.current = () => query(true)
    const visibility = () => { clear(); if (visible()) query(true) }
    document.addEventListener('visibilitychange', visibility)
    setError(null)
    query(true)
    return () => {
      valid = false
      clear()
      document.removeEventListener('visibilitychange', visibility)
    }
  }, [id, active])
  const updateRun = (detail: RunDetail) => {
    revision.current += 1
    setSnapshot(previous => previous?.id === detail.id ? {
      ...previous, detail,
      current: previous.detail?.kind === detail.kind ? previous.current : null,
      entries: previous.entries.map(entry => entry.id === detail.id ? detail : entry),
    } : previous)
  }
  return { snapshot, error, refresh: () => refresh.current(), updateRun }
}
