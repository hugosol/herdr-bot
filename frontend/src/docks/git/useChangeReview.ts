import { useEffect, useMemo, useRef, useState } from 'react'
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
} from '../../controllers/dockGitController'
import { closeTab, selectTab, type FileTabs } from '../browser/fileTabs'

// 同路径删除再新增是两个变更项；文件名不能包含 NUL。
export function changeIdentity(change: GitChange): string {
  return `${change.kind}\0${change.path}\0${change.oldPath ?? ''}`
}

const emptyTabs: FileTabs = { paths: [], selected: null, temporary: null }

// 整体比较与单次预览各保留一套标签和阅读位置。连续预览只替换后一套。
export function useChangeReview(dock: string, status: GitStatus | null) {
  const overall = useReviewRange(dock, status, DEFAULT_COMPARISON)
  const single = useReviewRange<GitComparison | null>(dock, status, null)
  const active = single.comparison ? single : overall
  const [reveal, setReveal] = useState(0)

  return {
    ...active, reveal,
    comparison: overall.comparison,
    single: single.comparison,
    changeComparison(next: GitComparison, file?: GitChange) {
      single.open(null)
      overall.open(next, file)
      if (file) setReveal(count => count + 1)
    },
    previewCommit(record: CommitRecord) {
      if (record.id !== single.comparison?.target) {
        single.open({ source: record.parents[0] ?? 'empty', target: record.id })
      }
    },
    returnToComparison: () => single.open(null),
    refreshComparison() {
      overall.refresh()
      if (single.comparison) single.refresh()
    },
  }
}

function useReviewRange<T extends GitComparison | null>(dock: string, status: GitStatus | null, initial: T) {
  const [comparison, setComparison] = useState(initial)
  const [custom, setCustom] = useState<GitResult<ComparedChanges> | null>(null)
  const [tabs, setTabs] = useState(emptyTabs)
  const [preview, setPreview] = useState<GitResult<ChangeDiff> | null>(null)
  const [revision, setRevision] = useState(0)
  const [changesShowingDiff, setChangesShowingDiff] = useState(false)
  const [collapsedChanges, setCollapsedChanges] = useState<Set<string>>(() => new Set())
  const context = useState<Set<number>>(() => new Set())
  const position = useRef({ list: 0, details: new Map<string, { top: number; left: number }>() })
  const isDefault = comparison === DEFAULT_COMPARISON
  const range = isDefault ? null : comparison
  const repository = status?.repository === true
  const observedWorktree = range?.target === 'worktree' ? status?.reviewToken : null

  useEffect(() => {
    if (!range || !repository) return
    const request = new AbortController()
    void fetchComparison(dock, range, request.signal).then(result => {
      if (!request.signal.aborted) setCustom(result)
    })
    return () => request.abort()
  }, [dock, repository, range, observedWorktree, revision])

  const changes = isDefault ? status?.changes : custom?.kind === 'ok' ? custom.value.changes : undefined
  const error = custom && custom.kind !== 'ok'
    ? custom.kind === 'rejected' ? custom.message : '无法读取比较结果，请刷新重试。'
    : null
  const byId = useMemo(() => {
    const index = new Map<string, GitChange>()
    if (changes) for (const change of changes) index.set(changeIdentity(change), change)
    return index
  }, [changes])
  const selectedChange = tabs.selected ? byId.get(tabs.selected) ?? null : null
  const path = selectedChange?.path
  const oldPath = selectedChange?.oldPath
  const snapshot = isDefault ? status?.reviewToken : custom
  const manualRefresh = isDefault ? revision : null

  // 只有成功读取的新集合可以淘汰标签。选中项消失时不擅自打开其他文件。
  if (changes && tabs.paths.some(key => !byId.has(key))) {
    setTabs({
      paths: tabs.paths.filter(key => byId.has(key)),
      selected: selectedChange ? tabs.selected : null,
      temporary: tabs.temporary && byId.has(tabs.temporary) ? tabs.temporary : null,
    })
    if (!selectedChange) {
      setChangesShowingDiff(false)
      setPreview(null)
    }
  }
  useEffect(() => {
    const saved = position.current.details
    for (const key of saved.keys()) if (!tabs.paths.includes(key)) saved.delete(key)
  }, [tabs.paths])

  useEffect(() => {
    if (!path) {
      setPreview(null)
      return
    }
    const request = new AbortController()
    setPreview(null)
    void fetchChangeDiff(dock, path, oldPath, range ?? undefined, request.signal).then(result => {
      if (request.signal.aborted) return
      if (range && result.kind === 'rejected' && result.code === 'invalid-revision') {
        setCustom(result)
      } else {
        setPreview(result)
      }
    })
    return () => request.abort()
  }, [dock, range, path, oldPath, tabs.selected, snapshot, manualRefresh])

  function switchTabs(next: FileTabs) {
    setTabs(next)
    setChangesShowingDiff(next.selected !== null)
    if (tabs.selected !== next.selected) {
      context[1](new Set())
      setPreview(null)
    }
  }

  function open(next: T, file?: GitChange) {
    const reset = next !== comparison
    if (reset) {
      setComparison(next)
      setCustom(null)
      setPreview(null)
      setCollapsedChanges(new Set())
      position.current = { list: 0, details: new Map() }
    }
    if (file) {
      switchTabs(selectTab(reset ? emptyTabs : tabs, changeIdentity(file)))
      if (!reset && collapsedChanges.size) {
        const collapsed = new Set(collapsedChanges)
        for (const dir of collapsedChanges) if (file.path.startsWith(dir + '/')) collapsed.delete(dir)
        setCollapsedChanges(collapsed)
      }
    } else if (reset) switchTabs(emptyTabs)
  }

  return {
    comparison, isDefault, open, changes, error, selectedChange, preview, tabs, byId,
    selectChange: (change: GitChange, pin = false) => switchTabs(selectTab(tabs, changeIdentity(change), pin)),
    closeChange: (key: string) => switchTabs(closeTab(tabs, key)),
    changesShowingDiff, setChangesShowingDiff, collapsedChanges, setCollapsedChanges, position, context,
    refresh: () => setRevision(value => value + 1),
  }
}
