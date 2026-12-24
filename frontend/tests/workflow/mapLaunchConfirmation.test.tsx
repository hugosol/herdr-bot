import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { MapLaunchConfirmation } from '../../src/workflow/launch/MapLaunchConfirmation'

const dialog = { title: '审批流程', active: true, working: false, onBack: vi.fn() }
const preview = () => ({ fields: [], previewId: 'owned-preview', title: '确认 Map 发起', message: '仅在隔离目录执行\n输入：original', expiresAt: null })
const consoleLaunch = { kind: 'console', agent: { agentId: 'owned-agent', runId: 'owned-process', conversationId: 7, name: 'Manager', model: 'fixture/model', thinking: 'off', status: 'ready' } }
afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals() })

it('keeps the original preview available for approval after a day and submits it only once', async () => {
  const user = userEvent.setup()
  const fetcher = vi.fn().mockResolvedValue(Response.json(consoleLaunch))
  vi.stubGlobal('fetch', fetcher)
  const started = vi.fn()
  render(<MapLaunchConfirmation {...dialog} preview={preview()} onStarted={started} onClose={vi.fn()} />)
  vi.setSystemTime(Date.now() + 24 * 60 * 60 * 1000)
  expect(screen.getByRole('dialog')).toHaveTextContent('输入：original')
  expect(fetcher).not.toHaveBeenCalled()
  await user.dblClick(screen.getByRole('button', { name: '确认发起' }))
  expect(fetcher).toHaveBeenCalledTimes(1)
  expect(fetcher).toHaveBeenCalledWith('/api/workflow/launches/owned-preview/commit', expect.objectContaining({ method: 'POST', body: JSON.stringify({ approved: true }) }))
  await waitFor(() => expect(started).toHaveBeenCalledWith(consoleLaunch))
})

it.each(['escape', 'close'] as const)('does not submit when approval is %s', async action => {
  const user = userEvent.setup()
  const fetcher = vi.fn()
  vi.stubGlobal('fetch', fetcher)
  const closed = vi.fn()
  render(<MapLaunchConfirmation {...dialog} preview={preview()} onStarted={vi.fn()} onClose={closed} />)
  if (action === 'escape') fireEvent(screen.getByRole('dialog'), new Event('cancel', { cancelable: true }))
  else await user.click(screen.getByRole('button', { name: '关闭' }))
  expect(closed).toHaveBeenCalledOnce()
  expect(fetcher).not.toHaveBeenCalled()
})

it('keeps an uncertain submission identity after dismissing and only queries it', async () => {
  const user = userEvent.setup()
  const fetcher = vi.fn().mockRejectedValueOnce(new TypeError('lost response'))
    .mockResolvedValueOnce(Response.json({ code: 'launch-not-found', message: '尚未找到接纳回执' }, { status: 404 }))
    .mockResolvedValueOnce(Response.json(consoleLaunch))
  vi.stubGlobal('fetch', fetcher)
  const started = vi.fn()
  const closed = vi.fn()
  render(<MapLaunchConfirmation {...dialog} preview={preview()} onStarted={started} onClose={closed} />)
  await user.click(screen.getByRole('button', { name: '确认发起' }))
  await screen.findByText(/未确认启动结果/)
  expect(screen.getByRole('button', { name: '确认发起' })).toBeDisabled()
  await user.click(screen.getByRole('button', { name: '关闭' }))
  expect(closed).not.toHaveBeenCalled()
  expect(screen.getByRole('region', { name: '待核实的 Map 发起' })).toHaveTextContent('owned-preview')
  await user.click(screen.getByRole('button', { name: '核实启动结果' }))
  expect(await screen.findByRole('alert')).toHaveTextContent('尚未找到接纳回执')
  expect(closed).not.toHaveBeenCalled()
  expect(started).not.toHaveBeenCalled()
  await user.click(screen.getByRole('button', { name: '核实启动结果' }))
  await waitFor(() => expect(started).toHaveBeenCalledWith(consoleLaunch))
  expect(fetcher.mock.calls.map(call => call[0])).toEqual(['/api/workflow/launches/owned-preview/commit', '/api/workflow/launches/owned-preview', '/api/workflow/launches/owned-preview'])
})

it('rejects changed approval plans without opening a manager or resubmitting', async () => {
  const user = userEvent.setup()
  const fetcher = vi.fn().mockResolvedValue(Response.json({ code: 'launch-changed', message: '配置已变化，请重新预览。' }, { status: 409 }))
  vi.stubGlobal('fetch', fetcher)
  const started = vi.fn()
  const closed = vi.fn()
  render(<MapLaunchConfirmation {...dialog} preview={preview()} onStarted={started} onClose={closed} />)
  await user.click(screen.getByRole('button', { name: '确认发起' }))
  expect(await screen.findByRole('alert')).toHaveTextContent('配置已变化')
  expect(screen.getByRole('button', { name: '确认发起' })).toBeDisabled()
  await user.click(screen.getByRole('button', { name: '关闭' }))
  expect(closed).toHaveBeenCalledOnce()
  expect(started).not.toHaveBeenCalled()
  expect(fetcher).toHaveBeenCalledTimes(1)
})
