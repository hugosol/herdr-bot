import { useEffect, useRef, useState } from 'react'
import {
  DEFAULT_COMPARISON,
  fetchChangeDiff,
  fetchComparison,
  type ChangeDiff,
  type CommitRecord,
  type GitChange,
  type GitComparison,
  type GitResult,
  type GitStatus,
  type ComparedChanges,
} from '../../controllers/zoneGitController'

// 整体比较与单次预览各保留一份阅读位置。连续预览只替换后一份。
export function useChangeReview(zone: string, status: GitStatus | null) {
  const overall = useReviewRange(zone, status, DEFAULT_COMPARISON)
  const single = useReviewRange<GitComparison | null>(zone, status, null)
  const active = single.comparison ? single : overall

  function changeComparison(next: GitComparison) {
    single.open(null)
    overall.open(next)
  }

  function previewCommit(record: CommitRecord) {
    if (record.id !== single.comparison?.target) {
      single.open({ source: record.parents[0] ?? 'empty', target: record.id })
    }
  }

  return {
    ...active,
    comparison: overall.comparison,
    single: single.comparison,
    changeComparison,
    previewCommit,
    returnToComparison: () => single.open(null),
    refreshComparison() {
      overall.refresh()
      if (single.comparison) single.refresh()
    },
  }
}

function useReviewRange<T extends GitComparison | null>(zone: string, status: GitStatus | null, initial: T) {
  const [comparison, setComparison] = useState(initial)
  const [custom, setCustom] = useState<GitResult<ComparedChanges> | null>(null)
  const [selected, select] = useState<GitChange | null>(null)
  const [preview, setPreview] = useState<GitResult<ChangeDiff> | null>(null)
  const [revision, setRevision] = useState(0)
  const [changesShowingDiff, setChangesShowingDiff] = useState(false)
  const [collapsedChanges, setCollapsedChanges] = useState<Set<string>>(() => new Set())
  const context = useState<Set<number>>(() => new Set())
  const position = useRef({ list: 0, detail: 0 })
  const isDefault = comparison === DEFAULT_COMPARISON
  const range = isDefault ? null : comparison
  const repository = status?.repository === true
  const observedWorktree = range?.target === 'worktree' ? status?.reviewToken : null

  useEffect(() => {
    if (!range || !repository) return
    const request = new AbortController()
    void fetchComparison(zone, range, request.signal).then(result => {
      if (!request.signal.aborted) setCustom(result)
    })
    return () => request.abort()
  }, [zone, repository, range, observedWorktree, revision])

  const changes = isDefault ? status?.changes : custom?.kind === 'ok' ? custom.value.changes : undefined
  const error = custom && custom.kind !== 'ok'
    ? custom.kind === 'rejected' ? custom.message : '无法读取比较结果，请刷新重试。'
    : null
  const selectedChange = selected && changes?.some(change =>
    change.path === selected.path && change.oldPath === selected.oldPath && change.kind === selected.kind,
  ) ? selected : null
  const snapshot = isDefault ? status?.reviewToken : custom
  const manualRefresh = isDefault ? revision : null

  useEffect(() => {
    if (!selectedChange) {
      select(null)
      setPreview(null)
      return
    }
    const request = new AbortController()
    const { path, oldPath } = selectedChange
    setPreview(null)
    void fetchChangeDiff(zone, path, oldPath, range ?? undefined, request.signal).then(result => {
      if (request.signal.aborted) return
      if (range && result.kind === 'rejected' && result.code === 'invalid-revision') {
        setCustom(result)
      } else {
        setPreview(result)
      }
    })
    return () => request.abort()
  }, [zone, range, selectedChange, snapshot, manualRefresh])

  function open(next: T) {
    if (next === comparison) return
    setComparison(next)
    setCustom(null)
    select(null)
    setPreview(null)
    setChangesShowingDiff(false)
    setCollapsedChanges(new Set())
    position.current = { list: 0, detail: 0 }
  }

  function selectChange(change: GitChange) {
    setChangesShowingDiff(true)
    if (change === selectedChange) return
    position.current.detail = 0
    context[1](new Set())
    select(change)
    setPreview(null)
  }

  return {
    comparison, isDefault, open, changes, error, selectedChange, selectChange, preview,
    changesShowingDiff, setChangesShowingDiff, collapsedChanges, setCollapsedChanges, position, context,
    refresh: () => setRevision(value => value + 1),
  }
}
