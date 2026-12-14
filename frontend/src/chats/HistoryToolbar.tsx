import { useRef } from 'react'
import { NierButton } from '../app/NierButton'
import './history.css'

type Pagination = {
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
}

export function HistoryToolbar({ search, count, pagination }: {
  search?: Search
  count?: string
  pagination?: Pagination
}) {
  const input = useRef<HTMLInputElement>(null)
  return <div className="history-toolbar">
    {search && <div className="history-search">
      <label>
        {search.label}
        <input ref={input} type="search" value={search.value} placeholder={search.placeholder}
          onChange={event => search.onChange(event.target.value)} />
      </label>
      {search.value && <NierButton variant="quiet" aria-label="清空搜索" onClick={() => {
        search.onChange('')
        input.current?.focus()
      }}>
        <svg aria-hidden="true" width="16" height="16" viewBox="0 0 20 20" stroke="currentColor" strokeWidth="1.6"><path d="M4 4l12 12M4 16L16 4" /></svg>
      </NierButton>}
    </div>}
    {count && <p role="status">{count}</p>}
    {pagination && <HistoryPagination {...pagination} />}
  </div>
}

function HistoryPagination({ page, totalPages, total, navigate }: Pagination) {
  return <nav className="history-pagination" aria-label="历史分页">
    <p aria-live="polite">第 {page} / {totalPages} 页 · 共 {total} 条</p>
    <div className="history-pagination__controls">
      <NierButton disabled={page === 1} onClick={() => navigate(1)}>首页</NierButton>
      <NierButton disabled={page === 1} onClick={() => navigate(page - 1)}>上一页</NierButton>
      <NierButton disabled={page === totalPages} onClick={() => navigate(page + 1)}>下一页</NierButton>
      <NierButton disabled={page === totalPages} onClick={() => navigate(totalPages)}>末页</NierButton>
    </div>
  </nav>
}
