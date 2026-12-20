import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from 'react'

import { NierButton } from '../../app/NierButton'
import {
  DEFAULT_COMPARISON,
  fetchCommitRecords,
  type CommitRecord,
  type GitComparison,
  type RecordPage,
} from '../../controllers/zoneGitController'
import './commitRecords.css'

type Preview = {
  zone: string
  previewId: string | null
  onPreview: (record: CommitRecord) => void
}

type Reader = Preview & { viewport: RefObject<HTMLDivElement | null> }
type LoadStatus = 'loading' | 'ready' | { error: string }

export function CommitRecords({ comparison, ...preview }: Preview & { comparison: GitComparison }) {
  const [expanded, setExpanded] = useState(true)
  const viewport = useRef<HTMLDivElement>(null)
  const { source, target } = comparison
  if (source === DEFAULT_COMPARISON.source && target === DEFAULT_COMPARISON.target) return null

  return (
    <section className="commit-records nier-sheet" aria-label="提交记录">
      <RecordList key={`${preview.zone}:${source}:${target}`} reader={{ ...preview, viewport }}
        range={comparison} depth={0} visible={expanded} onToggle={() => setExpanded(!expanded)} />
    </section>
  )
}

function RecordList({ reader, range, depth, visible, onToggle }: {
  reader: Reader
  range: GitComparison | { merge: string }
  depth: number
  visible: boolean
  onToggle?: () => void
}) {
  const { zone, viewport } = reader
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
    fetchCommitRecords(zone, query, page?.commits.length ?? 0, controller.signal).then(result => {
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
  }, [zone, source, target, worktree, visible, status, page])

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

  const title = main ? '提交记录' : '合入提交'
  const single = main && page?.total === 1
  return (
    <>
      {main && (
        <NierButton className="commit-records__toggle" variant="quiet" aria-label={title}
          aria-expanded={visible} onClick={onToggle}>
          <span aria-hidden="true">{visible ? '▾' : '▸'}</span>{title}
          {page && page.total > 0 && <span className="commit-records__count">{page.total} 次提交</span>}
        </NierButton>
      )}
      <div hidden={!visible} ref={main ? viewport : undefined}
        className={main ? 'commit-records__scroll' : 'commit-records__branch'} data-indent={depth <= 3}>
        {!main && <div className="commit-records__level">第 {depth} 层合入提交 · {target.slice(0, 8)}</div>}
        {worktree || page?.total === 0 ? (
          <p className="browser-empty" role="status">无法展示提交说明</p>
        ) : status === 'loading' ? (
          <p className="browser-loading" role="status">正在读取{page ? '更早的' : ''}{title}……</p>
        ) : typeof status === 'object' ? (
          <div className="browser-error" role="alert">
            {status.error} <NierButton onClick={() => setStatus('loading')}>重试</NierButton>
          </div>
        ) : page && page.commits.length < page.total && (
          <NierButton className="commit-records__older" variant="quiet" onClick={() => setStatus('loading')}>
            加载更早的{title}
          </NierButton>
        )}
        {page && page.total > 0 && (
          <ol ref={rows} className="commit-records__list" aria-label={title}>
            {page.commits.map(record => (
              <RecordEntry key={record.id} record={record} reader={reader} depth={depth} visible={visible}
                single={single} target={main && target === record.id} />
            ))}
          </ol>
        )}
      </div>
    </>
  )
}

function RecordEntry({ reader, record, depth, visible, single, target }: {
  reader: Reader
  record: CommitRecord
  depth: number
  visible: boolean
  single: boolean
  target: boolean
}) {
  const [bodyOpen, setBodyOpen] = useState(false)
  const [merge, setMerge] = useState<'unopened' | 'open' | 'closed'>('unopened')
  const mergeOpen = merge === 'open'
  const entry = useRef<HTMLLIElement>(null)
  const { viewport } = reader

  useLayoutEffect(() => {
    const panel = viewport.current
    const row = entry.current
    if ((!bodyOpen && !mergeOpen) || !panel || !row) return
    const end = row.offsetTop + Math.min(row.offsetHeight, panel.clientHeight)
    if (end > panel.scrollTop + panel.clientHeight) panel.scrollTop = end - panel.clientHeight
  }, [bodyOpen, mergeOpen, viewport])

  const { id, subject, body, author, date, parents } = record
  const label = subject || '（无提交信息）'
  const summary = (
    <>
      <strong>{label}</strong>
      <span className="commit-record__meta">
        <code title={id}>{id.slice(0, 8)}</code>
        <span>{author}</span>
        <time dateTime={date} title={date}>{date.slice(0, 10)} {date.slice(11, 16)}</time>
      </span>
    </>
  )

  return (
    <li ref={entry} className="commit-record">
      <div className="commit-record__line" data-target={target}>
        {!single && body && (
          <NierButton variant="quiet" aria-expanded={bodyOpen} aria-label={`${bodyOpen ? '收起' : '展开'}正文 ${label}`}
            onClick={() => setBodyOpen(!bodyOpen)}>{bodyOpen ? '▾' : '▸'}</NierButton>
        )}
        {single ? <div className="commit-record__summary">{summary}</div> : (
          <NierButton variant="quiet" className="commit-record__summary" aria-label={`预览 ${label}`}
            aria-current={reader.previewId === id} onClick={() => reader.onPreview(record)}>
            {summary}
          </NierButton>
        )}
        {parents.length > 1 && (
          <NierButton className="commit-record__merge" variant="quiet" aria-expanded={mergeOpen}
            onClick={() => setMerge(mergeOpen ? 'closed' : 'open')}>
            {mergeOpen ? '收起合入提交' : '查看合入提交'}
          </NierButton>
        )}
      </div>
      {body && (single || bodyOpen) && <p className="commit-record__body">{body}</p>}
      {merge !== 'unopened' && (
        <RecordList reader={reader} range={{ merge: id }} depth={depth + 1} visible={visible && mergeOpen} />
      )}
    </li>
  )
}
