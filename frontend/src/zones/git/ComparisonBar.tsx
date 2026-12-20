import { useEffect, useLayoutEffect, useRef, useState } from 'react'

import { NierButton } from '../../app/NierButton'
import {
  DEFAULT_COMPARISON,
  fetchGitHistory,
  fetchGitRevision,
  type GitComparison,
  type GitHistory,
} from '../../controllers/zoneGitController'
import './comparisonBar.css'

const labels = { source: '源', target: '目标' }

export function revisionLabel(value: string) {
  if (value === 'empty') return '空树'
  return value === 'worktree' ? '当前工作树' : value.slice(0, 8)
}

export function ComparisonBar({ zone, comparison, head, onChange, disabled }: {
  zone: string
  head: string | null
  comparison: GitComparison
  onChange: (value: GitComparison) => void
  disabled: boolean
}) {
  const [side, setSide] = useState<keyof GitComparison | null>(null)
  const isDefault = comparison === DEFAULT_COMPARISON
  const source = isDefault ? head ?? 'empty' : comparison.source
  const { target } = comparison

  return (
    <div className="comparison-bar" role="group" aria-label="比较版本">
      <NierButton aria-haspopup="dialog" disabled={disabled} onClick={() => setSide('source')}
        title={source === 'empty' ? '空树' : source}>
        源 <strong>{revisionLabel(source)}</strong>
      </NierButton>
      <span className="comparison-bar__arrow" aria-hidden="true">→</span>
      <NierButton className="comparison-bar__target" variant="primary" aria-haspopup="dialog" disabled={disabled}
        title={target === 'worktree' ? '当前工作树' : target} onClick={() => setSide('target')}>
        目标 <strong>{revisionLabel(target)}</strong>
      </NierButton>
      <NierButton className="comparison-bar__reset" variant="quiet" disabled={disabled || isDefault}
        onClick={() => onChange(DEFAULT_COMPARISON)}>恢复默认</NierButton>
      {side !== null && (
        <RevisionPicker key={zone} zone={zone} side={side} comparison={comparison} hasHead={head !== null} disabled={disabled}
          onCancel={() => setSide(null)}
          onSelect={next => {
            setSide(null)
            onChange(next)
          }} />
      )}
    </div>
  )
}

type HistoryRequest = { branch: string | undefined; query: string; offset: number }

function RevisionPicker({ zone, side, comparison, hasHead, disabled, onCancel, onSelect }: {
  zone: string
  side: keyof GitComparison
  comparison: GitComparison
  hasHead: boolean
  disabled: boolean
  onCancel: () => void
  onSelect: (value: GitComparison) => void
}) {
  const selected = comparison[side]
  const dialog = useRef<HTMLDialogElement>(null)
  const resolution = useRef<AbortController | null>(null)
  const [resolving, setResolving] = useState(false)
  const [problem, setProblem] = useState('')

  async function choose(value: string) {
    if (value === 'worktree' || (side === 'source' && value === 'HEAD' && comparison.target === 'worktree')) {
      onSelect(DEFAULT_COMPARISON)
      return
    }
    if (side === 'source' && value !== 'HEAD') {
      onSelect({ source: value, target: comparison.target })
      return
    }
    const controller = new AbortController()
    resolution.current = controller
    setProblem('')
    setResolving(true)
    const result = await fetchGitRevision(zone, value, controller.signal)
    if (controller.signal.aborted) return
    setResolving(false)
    if (result.kind !== 'ok') {
      setProblem(result.kind === 'rejected' ? result.message : '无法读取所选提交，请重试。')
      return
    }
    const { id, parent } = result.value
    onSelect(side === 'target'
      ? { source: parent ?? 'empty', target: id }
      : { source: id, target: comparison.target })
  }

  const [request, setRequest] = useState<HistoryRequest>({ branch: undefined, query: '', offset: 0 })
  const [history, setHistory] = useState<GitHistory>()
  const [status, setStatus] = useState<'loading' | 'ready' | { error: string }>('loading')
  const branch = request.branch ?? history?.branch ?? undefined
  const title = `选择${labels[side]}版本`

  useLayoutEffect(() => {
    const element = dialog.current!
    element.showModal()
    return () => {
      resolution.current?.abort()
      element.close()
    }
  }, [])

  function load(branch: string | undefined, query: string, offset = 0) {
    setStatus('loading')
    setRequest({ branch, query, offset })
  }

  useEffect(() => {
    const controller = new AbortController()
    const { branch, query, offset } = request
    const timer = window.setTimeout(async () => {
      const result = await fetchGitHistory(zone, branch, query.trim(), offset, controller.signal)
      if (controller.signal.aborted) return
      if (result.kind !== 'ok') {
        setStatus({ error: result.kind === 'rejected' ? result.message : '无法读取本地提交历史。' })
        return
      }
      const page = result.value
      setHistory(previous => offset && previous
        ? { ...page, commits: previous.commits.concat(page.commits) }
        : page)
      setStatus('ready')
    }, query && !offset ? 250 : 0)
    return () => {
      window.clearTimeout(timer)
      controller.abort()
    }
  }, [zone, request])

  return (
    <dialog ref={dialog} className="zone-modal--native nier-sheet revision-picker" aria-label={title}
      onCancel={event => { event.preventDefault(); onCancel() }}>
      <div className="revision-picker__header">
        <h2 className="zone-dialog__title">{title}</h2>
        <NierButton variant="quiet" onClick={onCancel}>取消</NierButton>
      </div>
      <div className="revision-picker__choices">
        <NierButton aria-current={selected === 'HEAD'} disabled={disabled || resolving || !hasHead}
          onClick={() => void choose('HEAD')}>HEAD</NierButton>
        {side === 'target' && (
          <NierButton aria-current={selected === 'worktree'} disabled={disabled || resolving}
            onClick={() => void choose('worktree')}>当前工作树</NierButton>
        )}
      </div>
      {resolving && <p className="browser-loading" role="status">正在读取所选提交……</p>}
      {problem && <p className="browser-error" role="alert">{problem}</p>}
      <div className="revision-picker__filters nier-form">
        <select className="zone-form__select" aria-label="本地分支" value={branch ?? ''}
          disabled={!history?.branches.length} onChange={event => load(event.target.value, request.query)}>
          {branch === undefined && <option value="">本地分支</option>}
          {history?.branches.map(name => <option key={name} value={name}>{name}</option>)}
        </select>
        <input className="zone-form__input" aria-label="搜索提交信息或提交 ID" placeholder="搜索提交信息或提交 ID"
          inputMode="search" value={request.query} onChange={event => load(branch, event.target.value)} />
      </div>
      <p className="zone-dialog__hint">按提交 ID 搜索时会查找所有本地分支。</p>
      <div className="revision-picker__history">
        {(status === 'ready' || request.offset > 0) && history?.commits.map(commit => (
          <NierButton key={commit.id} className="revision-picker__commit" variant="quiet" title={commit.id}
            aria-current={selected === commit.id} disabled={disabled || resolving} onClick={() => void choose(commit.id)}>
            <code>{revisionLabel(commit.id)}</code>
            <span>{commit.subject || '（无提交信息）'}</span>
            <span className="revision-picker__meta">{commit.author} · <time dateTime={commit.date}>
              {commit.date.slice(0, 10)} {commit.date.slice(11, 16)}
            </time></span>
          </NierButton>
        ))}
        {status === 'loading' && <p className="browser-loading" role="status">正在读取提交历史……</p>}
        {typeof status === 'object' && (
          <div className="browser-error" role="alert">
            {status.error} <NierButton onClick={() => load(branch, request.query, request.offset)}>重试</NierButton>
          </div>
        )}
        {status === 'ready' && history?.commits.length === 0 && (
          <p className="browser-empty" role="status">{request.query.trim() ? '未找到匹配的提交。' : '暂无本地提交。'}</p>
        )}
        {status === 'ready' && history?.hasMore && (
          <NierButton className="revision-picker__more" variant="quiet"
            onClick={() => load(branch, request.query, history.commits.length)}>加载更多</NierButton>
        )}
      </div>
    </dialog>
  )
}
