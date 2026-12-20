import { useEffect, useState } from 'react'
import {
  DEFAULT_COMPARISON,
  fetchChangeDiff,
  fetchComparison,
  type ChangeDiff,
  type GitChange,
  type GitComparison,
  type GitResult,
  type GitStatus,
  type ComparedChanges,
} from '../../controllers/zoneGitController'

export function useChangeReview(zone: string, status: GitStatus | null) {
  const [comparison, setComparison] = useState(DEFAULT_COMPARISON)
  const [custom, setCustom] = useState<GitResult<ComparedChanges> | null>(null)
  const [selected, select] = useState<GitChange | null>(null)
  const [preview, setPreview] = useState<GitResult<ChangeDiff> | null>(null)
  const [revision, setRevision] = useState(0)
  const isDefault = comparison.source === 'HEAD' && comparison.target === 'worktree'
  const range = isDefault ? undefined : comparison
  const repository = status?.repository === true
  // 文件事件不能打断两个固定提交间的阅读。手动刷新仍重新检查本地分支可达性。
  const observedHead = comparison.source === 'HEAD' || comparison.target === 'HEAD' ? status?.head : null
  const observedWorktree = comparison.target === 'worktree' ? status?.reviewToken : null

  useEffect(() => {
    if (!range || !repository) return
    const request = new AbortController()
    void fetchComparison(zone, range, request.signal).then(result => {
      if (!request.signal.aborted) setCustom(result)
    })
    return () => request.abort()
  }, [zone, repository, range, observedHead, observedWorktree, revision])

  const changes = isDefault ? status?.changes : custom?.kind === 'ok' ? custom.value.changes : undefined
  const error = !isDefault && custom && custom.kind !== 'ok'
    ? custom.kind === 'rejected' ? custom.message : '无法读取比较结果，请刷新重试。'
    : null
  const selectedChange = selected && changes?.some(change =>
    change.path === selected.path && change.oldPath === selected.oldPath && change.kind === selected.kind,
  ) ? selected : null
  const snapshot = isDefault ? status?.reviewToken : custom
  const expectedHead = custom?.kind === 'ok' ? custom.value.head : null
  const manualRefresh = isDefault ? revision : null

  useEffect(() => {
    if (!selectedChange) {
      select(null)
      setPreview(null)
      return
    }
    let current = true
    const { path, oldPath } = selectedChange
    setPreview(null)
    void fetchChangeDiff(zone, path, oldPath, range, expectedHead).then(result => {
      if (!current) return
      if (range && result.kind === 'rejected' && result.code === 'invalid-revision') {
        setCustom(result)
      } else {
        setPreview(result)
      }
    })
    return () => { current = false }
  }, [zone, range, selectedChange, snapshot, manualRefresh, expectedHead])

  function changeComparison(next: GitComparison) {
    if (next.source === comparison.source && next.target === comparison.target) return
    setComparison(next)
    setCustom(null)
    select(null)
    setPreview(null)
  }

  function selectChange(change: GitChange) {
    if (change === selectedChange) return
    setPreview(null)
    select(change)
  }

  return {
    comparison, isDefault, changeComparison, changes, error,
    selectedChange, selectChange, preview,
    head: expectedHead,
    refreshComparison: () => setRevision(value => value + 1),
  }
}
