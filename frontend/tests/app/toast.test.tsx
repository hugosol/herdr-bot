import { act, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { useToast } from '../../src/app/Toast'

function Panel({ active = true }: { active?: boolean }) {
  const { toast, setToast } = useToast(active)
  return <>
    <button onClick={() => setToast({ kind: 'success', text: '已保存' })}>保存</button>
    <button onClick={() => setToast({ kind: 'info', text: '已重置' })}>重置</button>
    <button onClick={() => setToast({ kind: 'error', text: '删除失败' })}>删除</button>
    {toast}
  </>
}

beforeEach(() => { vi.useFakeTimers() })
afterEach(() => { vi.useRealTimers() })
function advance(ms: number) { act(() => { vi.advanceTimersByTime(ms) }) }

it('重复保存从最后一次确认起显示两秒，后续错误替换成功提示且独立计时', () => {
  render(<Panel />)
  fireEvent.click(screen.getByText('保存'))
  advance(1500)
  fireEvent.click(screen.getByText('保存'))
  advance(1999)
  expect(screen.getByRole('status')).toHaveTextContent('已保存')
  advance(1)
  expect(screen.queryByRole('status')).toBeNull()
  fireEvent.click(screen.getByText('保存'))
  fireEvent.click(screen.getByText('删除'))
  expect(screen.queryByRole('status')).toBeNull()
  advance(4999)
  expect(screen.getByRole('alert')).toHaveTextContent('删除失败')
  advance(1)
  expect(screen.queryByRole('alert')).toBeNull()
})

it('悬停和键盘焦点均暂停，离开后只消耗提醒剩余时间', () => {
  render(<Panel />)
  fireEvent.click(screen.getByText('重置'))
  const message = screen.getByRole('status')
  const close = screen.getByRole('button', { name: '关闭提示' })
  advance(1000)
  fireEvent.pointerOver(message, { pointerType: 'mouse' })
  advance(4000)
  expect(message).toBeInTheDocument()
  fireEvent.focus(close)
  fireEvent.pointerOut(message, { pointerType: 'mouse' })
  advance(4000)
  fireEvent.blur(close)
  advance(1999)
  expect(message).toHaveTextContent('已重置')
  expect(message).toBeInTheDocument()
  advance(1)
  expect(message).not.toBeInTheDocument()
})

it('手动关闭、离开页面和页面隐藏期间收到的结果都不会在返回时重现', () => {
  const { rerender } = render(<Panel />)
  fireEvent.click(screen.getByText('保存'))
  fireEvent.click(screen.getByRole('button', { name: '关闭提示' }))
  expect(screen.queryByRole('status')).toBeNull()
  fireEvent.click(screen.getByText('保存'))
  rerender(<Panel active={false} />)
  expect(screen.queryByRole('status')).toBeNull()
  fireEvent.click(screen.getByText('删除'))
  rerender(<Panel />)
  expect(screen.queryByRole('alert')).toBeNull()
  expect(screen.queryByRole('status')).toBeNull()
})
