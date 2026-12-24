import { useState } from 'react'
import { act, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { DiffContent } from '../../../src/docks/git/DiffContent'
import type { ChangeDiff } from '../../../src/controllers/dockGitController'

function diff(oldLines: string[], newLines: string[]): ChangeDiff {
  return {
    dock: 'test', path: 'file.txt', complete: true,
    old: { kind: 'text', content: oldLines.join('\n'), size: 0 },
    new: { kind: 'text', content: newLines.join('\n'), size: 0 },
  }
}

const lines = Array.from({ length: 40 }, (_, i) => `line-${i + 1}`)

describe.each([false, true])('上下文折叠 narrow=%s', narrow => {
  it('只隐藏上下文，保留真实行号，独立展开与收起', async () => {
    const user = userEvent.setup()
    const changed = [...lines]
    changed[10] = 'changed-11'
    changed[29] = 'changed-30'
    const { container } = render(<DiffContent diff={diff(lines, changed)} narrow={narrow} />)
    expect(screen.queryAllByText('line-1', { exact: true })).toHaveLength(0)
    expect(screen.getAllByText('line-8', { exact: true }).length).toBeGreaterThan(0)
    const changedText = (value: string) => screen.getByText((_, node) =>
      node?.classList.contains('diff-line__text') === true && node.textContent === value)
    expect(changedText('changed-11')).toBeVisible()
    expect(changedText('changed-30')).toBeVisible()
    expect(screen.getByRole('button', { name: '已隐藏 12 行 · 展开' })).toBeVisible()
    await user.click(screen.getAllByRole('button', { name: '已隐藏 7 行 · 展开' })[0])
    expect(screen.getAllByText('line-1', { exact: true }).length).toBeGreaterThan(0)
    expect(screen.queryAllByText('line-20', { exact: true })).toHaveLength(0)
    await user.click(screen.getByRole('button', { name: '收起 7 行未修改内容' }))
    expect(screen.queryAllByText('line-1', { exact: true })).toHaveLength(0)
    const changedRow = changedText('changed-30').parentElement!
    expect(Array.from(changedRow.querySelectorAll('.diff-line__number'), cell => cell.textContent)).toContain('30')
    expect(container.querySelectorAll('.diff-context-toggle')).toHaveLength(3)
  })

  it('相接的上下文无多余折叠，新增删除不丢行，相同内容不展示全文', () => {
    const old = lines.slice(0, 8)
    const changed = [...old]
    changed[0] = 'first'
    changed[7] = 'last'
    const { rerender } = render(<DiffContent diff={diff(old, changed)} narrow={narrow} />)
    expect(screen.queryByRole('button', { name: /展开|收起/ })).toBeNull()
    expect(screen.getAllByText('line-4', { exact: true }).length).toBeGreaterThan(0)
    rerender(<DiffContent diff={diff([], old)} narrow={narrow} />)
    for (const line of old) expect(screen.getByText(line, { exact: true })).toBeVisible()
    expect(screen.queryByRole('button', { name: /展开|收起/ })).toBeNull()
    rerender(<DiffContent diff={diff(old, [])} narrow={narrow} />)
    for (const line of old) expect(screen.getByText(line, { exact: true })).toBeVisible()
    rerender(<DiffContent diff={diff(old, old)} narrow={narrow} />)
    expect(screen.getByText('两侧内容相同，没有行级差异。')).toBeVisible()
    expect(screen.queryByText('line-1', { exact: true })).toBeNull()
  })

  it('切换阅读方式时保留上下文与差异位置，导航止于本文件的首尾', async () => {
    const user = userEvent.setup()
    const changed = [...lines]
    changed.splice(2, 2, 'replace')
    changed[29] = 'end'
    const review = diff(lines, changed)
    function Reader() {
      const [unified, onUnified] = useState(narrow)
      const [wrap, onWrap] = useState(true)
      return <div className="changes-detail">
        <DiffContent diff={review} narrow={narrow} options={{ unified, onUnified, wrap, onWrap }} />
      </div>
    }
    const { container } = render(<Reader />)
    const previous = screen.getByRole('button', { name: '上一处差异' })
    const next = screen.getByRole('button', { name: '下一处差异' })
    expect(previous).toBeDisabled()
    expect(screen.getByText('+2')).toBeVisible()
    expect(screen.getByText('−3')).toBeVisible()
    expect(screen.getByText('1 / 2')).toBeVisible()
    await user.click(next)
    expect(screen.getByText('2 / 2')).toBeVisible()
    expect(next).toBeDisabled()
    expect(container.querySelector('[aria-current="location"]')).toHaveTextContent('end')
    await user.click(screen.getAllByRole('button', { name: /展开/ })[0])
    await user.selectOptions(screen.getByRole('combobox', { name: '差异展示模式' }), narrow ? '并排' : '统一')
    expect(screen.getByTestId('diff-view')).toHaveAttribute('data-mode', narrow ? 'side-by-side' : 'unified')
    expect(screen.getAllByText('line-15')[0]).toBeVisible()
    const wrap = screen.getByRole('button', { name: '换行' })
    await user.click(wrap)
    expect(wrap).toHaveAttribute('aria-pressed', 'false')
    expect(next).toBeDisabled()
    await user.click(previous)
    expect(previous).toBeDisabled()
    expect(container.querySelector('[aria-current="location"]')).toHaveTextContent('replace')
  })
})

it('重命名后按各侧语言高亮；行内差异不改变原文，也不执行标签', async () => {
  const old = 'const message = "<script>old</script>";'
  const next = 'const message = "<script>new</script>";'
  const review = { ...diff([old], [next]), oldPath: 'before.txt', path: 'after.ts' }
  const { container } = render(<DiffContent diff={review} narrow={false} />)
  await act(() => vi.dynamicImportSettled())
  await waitFor(() => expect(screen.getByTestId('diff-new-text').querySelector('.token.keyword')).toHaveTextContent('const'))
  const left = screen.getByTestId('diff-old-text')
  const right = screen.getByTestId('diff-new-text')
  expect(left.querySelector('.token')).toBeNull()
  expect(left.querySelector('mark')).toHaveTextContent('old')
  expect(right.querySelector('mark')).toHaveTextContent('new')
  expect(left.textContent).toBe(old)
  expect(right.textContent).toBe(next)
  expect(container.querySelector('script')).toBeNull()
})

it('没有行级差异时仍可打开文件，但不能越过文件边界导航', () => {
  render(<DiffContent diff={diff(lines, lines)} narrow={false} actions={<button>打开文件</button>} />)
  expect(screen.getByRole('button', { name: '打开文件' })).toBeEnabled()
  expect(screen.getByRole('button', { name: '上一处差异' })).toBeDisabled()
  expect(screen.getByRole('button', { name: '下一处差异' })).toBeDisabled()
})
