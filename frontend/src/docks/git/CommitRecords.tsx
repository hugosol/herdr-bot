import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from 'react'

import {
  DEFAULT_COMPARISON,
  fetchCommitRecords,
  type CommitRecord,
  type GitComparison,
  type RecordPage,
} from '../../controllers/dockGitController'
import './commitRecords.css'

type Preview = {
  dock: string
  previewId: string | null
  onPreview: (record: CommitRecord) => void
  narrow?: boolean
}

type Detail = { record: CommitRecord; expanded: boolean; preview?: boolean }
type Viewport = RefObject<HTMLDivElement | null>
type Reader = Preview & { viewport: Viewport; detail?: Detail; inspect: (detail: Detail) => void }
type LoadStatus = 'loading' | 'ready' | { error: string }
type Records = {
  page: RecordPage | undefined
  rows: RefObject<HTMLOListElement | null>
  status: LoadStatus
  target: string
  empty: boolean
  load: () => void
}

export function CommitRecords({ comparison, ...preview }: Preview & { comparison: GitComparison }) {
  const [expanded, setExpanded] = useState(true)
  const [height, setHeight] = useState(34)
  const panel = useRef<HTMLElement>(null)
  const { source, target } = comparison
  if (source === DEFAULT_COMPARISON.source && target === DEFAULT_COMPARISON.target) return null

  function resize(percent: number) {
    const next = Math.max(20, Math.min(55, Math.round(percent)))
    panel.current!.style.height = `${next}%`
    return next
  }

  return (
    <section className="commit-records" aria-label="提交记录" ref={panel}
      style={{ height: expanded ? `${height}%` : undefined }}>
      {expanded && <div className="commit-records__splitter" role="separator" aria-orientation="horizontal"
        aria-label="调整提交记录高度" tabIndex={0} aria-valuenow={height} aria-valuemin={20} aria-valuemax={55}
        onPointerDown={event => {
          if (event.button !== 0) return
          event.preventDefault()
          event.currentTarget.setPointerCapture(event.pointerId)
        }}
        onPointerMove={event => {
          if (!event.currentTarget.hasPointerCapture(event.pointerId)) return
          const pane = panel.current!
          resize((pane.getBoundingClientRect().bottom - event.clientY) / pane.parentElement!.clientHeight * 100)
        }}
        onLostPointerCapture={() => setHeight(parseFloat(panel.current!.style.height))}
        onKeyDown={event => {
          if (event.key !== 'ArrowUp' && event.key !== 'ArrowDown') return
          event.preventDefault()
          setHeight(resize(height + (event.key === 'ArrowUp' ? 5 : -5)))
        }} />}
      <RecordPanel key={`${preview.dock}:${source}:${target}`} preview={preview} comparison={comparison}
        visible={expanded} onToggle={() => setExpanded(!expanded)} />
    </section>
  )
}

function useRecords(dock: string, range: GitComparison | { merge: string }, viewport: Viewport, visible: boolean): Records {
  const main = 'source' in range
  const source = main ? range.source : undefined
  const target = main ? range.target : range.merge
  const worktree = target === DEFAULT_COMPARISON.target
  const [page, setPage] = useState<RecordPage>()
  const [status, setStatus] = useState<LoadStatus>('loading')
  const rows = useRef<HTMLOListElement>(null)
  const anchor = useRef<{ row: Element; top: number } | null>(null)

  useEffect(() => {
    if (!visible || worktree || status !== 'loading') return
    const controller = new AbortController()
    const query = source === undefined ? { merge: target } : { source, target }
    fetchCommitRecords(dock, query, page?.commits.length ?? 0, controller.signal).then(result => {
      if (controller.signal.aborted) return
      if (result.kind !== 'ok') {
        setStatus({ error: result.kind === 'rejected' ? result.message
          : source === undefined ? '无法读取合入提交。' : '无法读取提交记录。' })
        return
      }
      const first = rows.current?.firstElementChild
      if (first) anchor.current = { row: first, top: first.getBoundingClientRect().top }
      setPage(page ? { ...result.value, commits: result.value.commits.concat(page.commits) } : result.value)
      setStatus('ready')
    })
    return () => controller.abort()
  }, [dock, source, target, worktree, visible, status, page])

  useLayoutEffect(() => {
    const scroller = viewport.current
    if (!page || !scroller) return
    if (anchor.current) {
      const { row, top } = anchor.current
      scroller.scrollTop += row.getBoundingClientRect().top - top
      anchor.current = null
    } else if (main && page.total > 1) {
      const last = rows.current?.lastElementChild
      if (last instanceof HTMLElement) scroller.scrollTop = last.offsetTop
    }
  }, [page, main, viewport])

  return { page, rows, status, target, empty: worktree || page?.total === 0, load: () => setStatus('loading') }
}

function RecordPanel({ preview, comparison, visible, onToggle }: {
  preview: Preview
  comparison: GitComparison
  visible: boolean
  onToggle: () => void
}) {
  const viewport = useRef<HTMLDivElement>(null)
  const records = useRecords(preview.dock, comparison, viewport, visible)
  const [selection, inspect] = useState<Detail>()
  const latest = records.page?.commits.at(-1)
  const active = selection?.preview && selection.record.id !== preview.previewId ? undefined : selection
  const detail = active ?? (latest && { record: latest, expanded: records.page?.total === 1 })
  const reader = { ...preview, viewport, detail, inspect }
  return <>
    <button type="button" className="commit-records__toggle" aria-label="提交记录"
      aria-expanded={visible} onClick={onToggle}>
      <span aria-hidden="true">{visible ? '▾' : '▸'}</span>提交记录
      {records.page && records.page.total > 0 && <span className="commit-records__count">{records.page.total} 次提交</span>}
    </button>
    <div className="commit-records__content" hidden={!visible} data-empty={records.empty}>
      <div ref={viewport} className="commit-records__scroll">
        <RecordRows records={records} reader={reader} depth={0} visible={visible} />
      </div>
      {!preview.narrow && detail && (
        <div key={detail.record.id} className="commit-records__detail" role="region" aria-label="提交说明" tabIndex={0}>
          <strong>{detail.record.subject || '（无提交信息）'}</strong>
          <code>{detail.record.id}</code>
          {detail.expanded && detail.record.body && <p className="commit-record__body">{detail.record.body}</p>}
        </div>
      )}
    </div>
  </>
}

function MergedRecords({ reader, merge, depth, visible }: {
  reader: Reader
  merge: string
  depth: number
  visible: boolean
}) {
  const records = useRecords(reader.dock, { merge }, reader.viewport, visible)
  return <div hidden={!visible} className="commit-records__branch" data-indent={depth <= 3}>
    <div className="commit-records__level">第 {depth} 层合入提交 · {merge.slice(0, 8)}</div>
    <RecordRows records={records} reader={reader} depth={depth} visible={visible} />
  </div>
}

function RecordRows({ records, reader, depth, visible }: {
  records: Records
  reader: Reader
  depth: number
  visible: boolean
}) {
  const { page, status, rows, target, empty, load } = records
  const title = depth === 0 ? '提交记录' : '合入提交'
  return <>
    {empty ? (
      <p className="browser-empty" role="status">无法展示提交说明</p>
    ) : status === 'loading' ? (
      <p className="browser-loading" role="status">正在读取{page ? '更早的' : ''}{title}……</p>
    ) : typeof status === 'object' ? (
      <div className="browser-error" role="alert">
        {status.error} <button type="button" onClick={load}>重试</button>
      </div>
    ) : page && page.commits.length < page.total && (
      <button type="button" className="commit-records__older" onClick={load}>加载更早的{title}</button>
    )}
    {page && page.total > 0 && (
      <ol ref={rows} className="commit-records__list" aria-label={title}>
        {page.commits.map(record => (
          <RecordEntry key={record.id} record={record} reader={reader} depth={depth} visible={visible}
            single={depth === 0 && page.total === 1} target={depth === 0 && target === record.id} />
        ))}
      </ol>
    )}
  </>
}

function RecordEntry({ reader, record, depth, visible, single, target }: {
  reader: Reader
  record: CommitRecord
  depth: number
  visible: boolean
  single: boolean
  target: boolean
}) {
  const [inlineOpen, setInlineOpen] = useState(false)
  const [merge, setMerge] = useState<'unopened' | 'open' | 'closed'>('unopened')
  const mergeOpen = merge === 'open'
  const entry = useRef<HTMLLIElement>(null)
  const { viewport, narrow, detail, inspect } = reader
  const selected = detail !== undefined && detail.record === record
  const bodyOpen = narrow ? inlineOpen : selected && detail.expanded

  useLayoutEffect(() => {
    const panel = viewport.current
    const row = entry.current
    if ((!inlineOpen && !mergeOpen) || !panel || !row) return
    const end = row.offsetTop + Math.min(row.offsetHeight, panel.clientHeight)
    if (end > panel.scrollTop + panel.clientHeight) panel.scrollTop = end - panel.clientHeight
  }, [inlineOpen, mergeOpen, viewport])

  const { id, subject, body, author, date, parents } = record
  const label = subject || '（无提交信息）'
  const summary = <>
    {(!single || narrow || !selected) && <span className="commit-record__subject">{label}</span>}
    <span className="commit-record__meta">
      <code title={id}>{id.slice(0, 8)}</code>
      <span title={author}>{author}</span>
      <time dateTime={date} title={date}>{date.slice(0, 10)} {date.slice(11, 16)}</time>
    </span>
  </>

  return (
    <li ref={entry} className="commit-record">
      <div className="commit-record__line" data-target={target} data-selected={!narrow && selected}>
        {!single && body && (
          <button type="button" aria-expanded={bodyOpen} aria-label={`${bodyOpen ? '收起' : '展开'}正文 ${label}`}
            onClick={() => {
              setInlineOpen(!bodyOpen)
              inspect({ record, expanded: !bodyOpen })
            }}>{bodyOpen ? '▾' : '▸'}</button>
        )}
        {single && (narrow || selected) ? <div className="commit-record__summary">{summary}</div> : (
          <button type="button" className="commit-record__summary" title={label}
            aria-label={`${single ? '查看提交说明' : '预览'} ${label}`} aria-current={reader.previewId === id}
            onClick={() => {
              inspect({ record, expanded: true, preview: !single })
              if (!single) reader.onPreview(record)
            }}>{summary}</button>
        )}
        {parents.length > 1 && (
          <button type="button" className="commit-record__merge" aria-expanded={mergeOpen}
            onClick={() => setMerge(mergeOpen ? 'closed' : 'open')}>
            {mergeOpen ? '收起合入提交' : '查看合入提交'}
          </button>
        )}
      </div>
      {narrow && body && (single || inlineOpen) && <p className="commit-record__body">{body}</p>}
      {merge !== 'unopened' && (
        <MergedRecords reader={reader} merge={id} depth={depth + 1} visible={visible && mergeOpen} />
      )}
    </li>
  )
}
