import { createContext, Fragment, memo, useContext, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type Dispatch, type ReactNode, type SetStateAction } from 'react'
import type { ChangeDiff } from '../../controllers/dockGitController'
import { HighlightedLines, type CodeRows } from '../browser/CodePreview'
import { diffReview, type DiffRow, type Review } from './diff'
import './diffContent.css'

type Options = {
  unified: boolean
  wrap: boolean
  onUnified: (value: boolean) => void
  onWrap: (value: boolean) => void
}
type Context = [Set<number>, Dispatch<SetStateAction<Set<number>>>]
const CurrentHunk = createContext(0)

function Hunk({ index, children }: { index: number; children: ReactNode }) {
  const current = useContext(CurrentHunk)
  return <div className="diff-hunk" aria-current={current === index ? 'location' : undefined}>{children}</div>
}

/** 只使用 Prism 的样式和分词长度。显示内容始终取自原文，不渲染源文件中的标签。 */
function lineText({ text, change }: DiffRow, syntax: CodeRows, number: number) {
  function part(start: number, end: number) {
    if (!change || change.start >= end || change.end <= start) return text.slice(start, end)
    const from = Math.max(start, change.start)
    const to = Math.min(end, change.end)
    return <>{text.slice(start, from)}<mark>{text.slice(from, to)}</mark>{text.slice(to, end)}</>
  }
  const line = syntax?.[number - 1]
  if (!line?.children) return part(0, text.length)
  let offset = 0
  const tokens = line.children.map((token, index) => {
    const start = offset
    offset += String(token.value ?? token.children?.[0].value ?? '').length
    if (start >= text.length || offset === start) return null
    const classes = token.properties?.className ?? line.properties?.className
    const value = part(start, offset)
    return classes?.length ? <span key={index} className={classes.join(' ')}>{value}</span>
      : <Fragment key={index}>{value}</Fragment>
  })
  return <>{tokens}{part(offset, text.length)}</>
}

function renderSegments(review: Review, unified: boolean, [expanded, setExpanded]: Context, oldCode: CodeRows, newCode: CodeRows) {
  function line(row: DiffRow) {
    return (
      <div key={`${row.oldNumber}:${row.newNumber}`} className={`diff-line diff-line--${row.kind}`} data-testid={`diff-row-${row.kind}`}>
        <span className="diff-gutter" aria-hidden="true">
          <span className="diff-line__number">{row.oldNumber}</span>
          <span className="diff-line__number">{row.newNumber}</span>
          <span className="diff-line__marker">{row.kind === 'added' ? '+' : row.kind === 'removed' ? '-' : ' '}</span>
        </span>
        <span className="diff-line__text">{row.newNumber === null
          ? lineText(row, oldCode, row.oldNumber!) : lineText(row, newCode, row.newNumber)}</span>
      </div>
    )
  }
  function cell(side: 'old' | 'new', row?: DiffRow) {
    const kind = row?.kind ?? 'empty'
    const number = side === 'old' ? row?.oldNumber : row?.newNumber
    return (
      <div className={`diff-cell diff-cell--${kind}`} data-testid={`diff-${side}-${kind}`}>
        <span className="diff-gutter diff-line__number" aria-hidden="true">{number}</span>
        <span className="diff-line__text" data-testid={`diff-${side}-text`}>
          {row && number && lineText(row, side === 'old' ? oldCode : newCode, number)}
        </span>
      </div>
    )
  }
  function pair(old: DiffRow | undefined, next: DiffRow | undefined, index: number) {
    return <div key={index} className="diff-pair">{cell('old', old)}{cell('new', next)}</div>
  }
  let index = 0
  return review.segments.map(segment => {
    const { start } = segment
    if (segment.kind === 'change') {
      const { removed, added } = segment
      return <Hunk key={start} index={index++}>
        {unified ? <>{removed.map(line)}{added.map(line)}</> : Array.from(
          { length: Math.max(removed.length, added.length) }, (_, i) => pair(removed[i], added[i], i),
        )}
      </Hunk>
    }
    const { rows, hidden } = segment
    const open = expanded.has(start)
    return <Fragment key={start}>
      {hidden && <button type="button" className="diff-context-toggle" aria-expanded={open} onClick={() => {
        setExpanded(previous => {
          const next = new Set(previous)
          if (next.has(start)) next.delete(start)
          else next.add(start)
          return next
        })
      }}>{open ? `收起 ${rows.length} 行未修改内容` : `已隐藏 ${rows.length} 行 · 展开`}</button>}
      {(!hidden || open) && rows.map((row, i) => unified ? line(row) : pair(row, row, i))}
    </Fragment>
  })
}

// 滚动、导航和切换换行时不重新分词或重建行节点。
const DiffBody = memo(function DiffBody({ review, diff, unified, expanded, setExpanded }: {
  review: Review; diff: ChangeDiff; unified: boolean; expanded: Context[0]; setExpanded: Context[1]
}) {
  return <HighlightedLines path={diff.oldPath ?? diff.path} content={diff.old.kind === 'text' ? diff.old.content : ''}>
    {oldCode => <HighlightedLines path={diff.path} content={diff.new.kind === 'text' ? diff.new.content : ''}>
      {newCode => renderSegments(review, unified, [expanded, setExpanded], oldCode, newCode)}
    </HighlightedLines>}
  </HighlightedLines>
})

export function DiffContent({ diff, narrow, context, options, actions }: {
  diff: ChangeDiff
  narrow: boolean
  context?: Context
  options?: Options
  actions?: ReactNode
}) {
  const localContext = useState<Set<number>>(() => new Set())
  const [expanded, setExpanded] = context ?? localContext
  const oldText = diff.old.kind === 'text' ? diff.old.content : ''
  const newText = diff.new.kind === 'text' ? diff.new.content : ''
  const review = useMemo(() => diffReview(oldText, newText), [oldText, newText])
  const { changes, addedCount, removedCount, digits } = review
  const unified = options?.unified ?? narrow
  const wrap = options?.wrap ?? true
  const track = useRef<HTMLDivElement>(null)
  const toolbar = useRef<HTMLDivElement>(null)
  const [current, setCurrent] = useState(0)
  const lastTop = useRef(0)

  useLayoutEffect(() => {
    const root = track.current!
    const scroller = root.closest<HTMLElement>('.changes-detail')
    setCurrent(0)
    if (!scroller || !changes) return
    const hunks = root.getElementsByClassName('diff-hunk')
    let lastLeft = -1
    lastTop.current = 0
    const sync = () => {
      if (lastLeft !== scroller.scrollLeft) {
        lastLeft = scroller.scrollLeft
        root.style.setProperty('--diff-scroll', `${lastLeft}px`)
      }
      if (lastTop.current === scroller.scrollTop) return
      lastTop.current = scroller.scrollTop
      const top = toolbar.current!.getBoundingClientRect().bottom + 24
      let low = 0
      let high = hunks.length
      while (low + 1 < high) {
        const middle = (low + high) >> 1
        if (hunks[middle].getBoundingClientRect().top <= top) low = middle
        else high = middle
      }
      const atEnd = scroller.scrollTop > 0 && scroller.scrollTop + scroller.clientHeight >= scroller.scrollHeight - 1
      setCurrent(atEnd ? changes - 1 : low)
    }
    sync()
    scroller.addEventListener('scroll', sync)
    return () => scroller.removeEventListener('scroll', sync)
  }, [review, changes, diff.path])

  function navigate(index: number) {
    const root = track.current!
    const scroller = root.closest<HTMLElement>('.changes-detail')
    const target = root.getElementsByClassName('diff-hunk')[index]
    if (scroller) {
      scroller.scrollTop += target.getBoundingClientRect().top - scroller.getBoundingClientRect().top - toolbar.current!.offsetHeight - 20
      // 相邻差异可能同时位于末屏，滚动已到尽头时仍保留明确选中的位置。
      lastTop.current = scroller.scrollTop
    }
    setCurrent(index)
  }

  return (
    <div className="diff-reader" data-wrap={wrap}>
      <div ref={track} className="diff-track" style={{ '--diff-digits': `${digits}ch` } as CSSProperties}>
        <div ref={toolbar} className="diff-toolbar" role="group" aria-label="差异工具栏">
          <span className="diff-counts"><span>+{addedCount}</span><span>−{removedCount}</span></span>
          <div className="diff-nav">
            <button type="button" title="上一处差异" aria-label="上一处差异" disabled={current === 0} onClick={() => navigate(current - 1)}>↑</button>
            <button type="button" title="下一处差异" aria-label="下一处差异" disabled={current + 1 >= changes} onClick={() => navigate(current + 1)}>↓</button>
            <span aria-live="polite" aria-atomic="true">{changes ? current + 1 : 0} / {changes}</span>
          </div>
          {options && <div className="diff-options">
            <select aria-label="差异展示模式" value={unified ? 'unified' : 'side-by-side'} onChange={event => options.onUnified(event.target.value === 'unified')}>
              <option value="side-by-side">并排</option>
              <option value="unified">统一</option>
            </select>
            <button type="button" aria-pressed={wrap} title="自动换行" onClick={() => options.onWrap(!wrap)}>换行</button>
          </div>}
          {actions}
        </div>
        {changes ? (
          <div className={`dock-syntax ${unified ? 'diff-lines' : 'diff-side-by-side'}`} data-testid="diff-view" data-mode={unified ? 'unified' : 'side-by-side'}>
            <CurrentHunk.Provider value={current}>
              <DiffBody review={review} diff={diff} unified={unified} expanded={expanded} setExpanded={setExpanded} />
            </CurrentHunk.Provider>
          </div>
        ) : <p className="browser-empty" data-testid="diff-empty">两侧内容相同，没有行级差异。</p>}
      </div>
    </div>
  )
}
