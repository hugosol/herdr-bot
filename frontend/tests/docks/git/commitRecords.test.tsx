import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'

import { CommitRecords } from '../../../src/docks/git/CommitRecords'
import type { CommitRecord } from '../../../src/controllers/dockGitController'

const base = 'a'.repeat(40)
const first: CommitRecord = {
  id: 'b'.repeat(40), parents: [base], author: 'Tester', date: '2026-01-01T00:00:00Z',
  subject: '修订文章', body: '补充第二节的示例。',
}
const last = { ...first, id: 'c'.repeat(40), parents: [first.id], subject: '发布文章', body: '签发终稿。' }
const comparison = { source: base, target: last.id }

function records(commits: CommitRecord[]) {
  return Response.json({ commits, total: commits.length })
}

afterEach(() => { vi.unstubAllGlobals() })

it('展开正文只切换提交说明；预览后折叠再展开保留所选提交与面板高度', async () => {
  const user = userEvent.setup()
  const onPreview = vi.fn()
  vi.stubGlobal('fetch', async () => records([first, last]))
  const log = (previewId: string | null) => <CommitRecords dock="test" comparison={comparison}
    previewId={previewId} onPreview={onPreview} />
  const { rerender } = render(log(null))
  const detail = () => within(screen.getByRole('region', { name: '提交说明' }))
  await user.click(await screen.findByRole('button', { name: '展开正文 修订文章' }))
  expect(detail().getByText(first.body)).toBeVisible()
  expect(onPreview).not.toHaveBeenCalled()
  await user.click(screen.getByRole('button', { name: '预览 发布文章' }))
  expect(onPreview).toHaveBeenCalledWith(last)
  rerender(log(last.id))
  expect(detail().getByText(last.body)).toBeVisible()
  expect(detail().queryByText(first.body)).toBeNull()

  const splitter = screen.getByRole('separator', { name: '调整提交记录高度' })
  const initial = Number(splitter.getAttribute('aria-valuenow'))
  splitter.focus()
  await user.keyboard('{ArrowUp}')
  const adjusted = Number(splitter.getAttribute('aria-valuenow'))
  expect(adjusted).toBeGreaterThan(initial)
  const toggle = screen.getByRole('button', { name: '提交记录' })
  await user.click(toggle)
  expect(screen.queryByRole('region', { name: '提交说明' })).toBeNull()
  await user.click(toggle)
  expect(screen.getByRole('separator')).toHaveAttribute('aria-valuenow', String(adjusted))
  expect(detail().getByText(last.body)).toBeVisible()
  expect(screen.getByRole('button', { name: '预览 发布文章' })).toHaveAttribute('aria-current', 'true')
  expect(onPreview).toHaveBeenCalledTimes(1)
})

it('窄屏保留单次提交说明和合入提交展开状态，合入提交读取失败可单独重试', async () => {
  const user = userEvent.setup()
  const merge = { ...last, parents: [base, first.id] }
  const onPreview = vi.fn()
  let failed = false
  vi.stubGlobal('fetch', async (input: string) => {
    const query = new URL(input, 'http://localhost').searchParams
    if (query.get('merge') !== merge.id) return records([merge])
    if (failed) return records([first])
    failed = true
    return Response.json({ code: 'git-command-failed', message: '合入记录读取超时' }, { status: 500 })
  })
  render(<CommitRecords dock="test" comparison={comparison} narrow previewId={null} onPreview={onPreview} />)
  expect(await screen.findByText(merge.body)).toBeVisible()
  expect(screen.queryByRole('button', { name: '预览 发布文章' })).toBeNull()
  await user.click(screen.getByRole('button', { name: '查看合入提交' }))
  expect(await screen.findByRole('alert')).toHaveTextContent('合入记录读取超时')
  await user.click(screen.getByRole('button', { name: '重试' }))
  await user.click(await screen.findByRole('button', { name: '展开正文 修订文章' }))
  await user.click(screen.getByRole('button', { name: '预览 修订文章' }))
  expect(onPreview).toHaveBeenCalledWith(first)
  await user.click(screen.getByRole('button', { name: '收起合入提交' }))
  expect(screen.getByText(first.body)).not.toBeVisible()
  expect(screen.getByText(merge.body)).toBeVisible()
  await user.click(screen.getByRole('button', { name: '查看合入提交' }))
  expect(screen.getByText(first.body)).toBeVisible()
})
