import { useRef, type ReactNode, type RefObject } from 'react'
import { NierButton } from '../app/NierButton'
import './history.css'

type Pagination = {
  panel: RefObject<HTMLElement | null>
  page: number
  totalPages: number
  total: number
  navigate: (page: number) => void
}

type Search = {
  label: string
  placeholder: string
  value: string
  onChange: (value: string) => void
  onCompositionStart?: () => void
  onCompositionEnd?: (value: string) => void
}

export function HistoryToolbar({ search, children, count, pagination }: {
  search?: Search
  children?: ReactNode
  count?: string
  pagination?: Pagination
}) {
  const input = useRef<HTMLInputElement>(null)
  return <div className="history-toolbar">
    {search && <div className="history-search">
      <label>
        {search.label}
        <input ref={input} type="search" value={search.value} placeholder={search.placeholder}
          onCompositionStart={search.onCompositionStart}
          onCompositionEnd={event => search.onCompositionEnd?.(event.currentTarget.value)}
          onChange={event => search.onChange(event.target.value)} />
      </label>
      {search.value && <NierButton variant="quiet" aria-label="清空搜索" onClick={() => {
        search.onChange('')
        input.current?.focus()
      }}>
        <svg aria-hidden="true" width="16" height="16" viewBox="0 0 20 20" stroke="currentColor" strokeWidth="1.6"><path d="M4 4l12 12M4 16L16 4" /></svg>
      </NierButton>}
    </div>}
    {children}
    {count && <p role="status">{count}</p>}
    {pagination && <HistoryPagination {...pagination} position="top" />}
  </div>
}

export function HistoryPagination({ panel, page, totalPages, total, navigate, position }: Pagination & { position: 'top' | 'bottom' }) {
  const bottom = position === 'bottom'
  if (bottom && totalPages <= 1) return null

  function go(target: number) {
    // The panel stays mounted even while Agent replaces its rows with the loading state.
    panel.current?.focus({ preventScroll: true })
    panel.current?.scrollIntoView?.({ block: 'start' })
    navigate(target)
  }

  return <nav className="history-pagination" aria-label={bottom ? '历史分页（底部）' : '历史分页（顶部）'}>
    <p aria-live={bottom ? undefined : 'polite'}>第 {page} / {totalPages} 页 · 共 {total} 条</p>
    <div className="history-pagination__controls">
      <NierButton disabled={page === 1} onClick={() => go(1)}>首页</NierButton>
      <NierButton disabled={page === 1} onClick={() => go(page - 1)}>上一页</NierButton>
      <NierButton disabled={page === totalPages} onClick={() => go(page + 1)}>下一页</NierButton>
      <NierButton disabled={page === totalPages} onClick={() => go(totalPages)}>末页</NierButton>
    </div>
  </nav>
}
