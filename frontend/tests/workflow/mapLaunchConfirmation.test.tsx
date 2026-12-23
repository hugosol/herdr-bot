import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { MapLaunchConfirmation } from '../../src/workflow/launch/MapLaunchConfirmation'

const dialog = { title: '审批流程', active: true, working: false, onBack: vi.fn() }
const preview = () => ({ fields: [], previewId: 'owned-preview', title: '确认 Map 发起', message: '仅在隔离目录执行\n输入：original', expiresAt: Date.now() + 60_000 })
const consoleLaunch = { kind: 'console', agent: { agentId: 'owned-agent', runId: 'owned-process', conversationId: 7, name: 'Manager', model: 'fixture/model', thinking: 'off', status: 'ready' } }
afterEach(() => { vi.unstubAllGlobals() })

it('submits the approved preview once and opens the manager in console', async () => {
  const user = userEvent.setup()
  const fetcher = vi.fn().mockResolvedValue(Response.json(consoleLaunch))
  vi.stubGlobal('fetch', fetcher)
  const started = vi.fn()
  render(<MapLaunchConfirmation {...dialog} preview={preview()} onStarted={started} onClose={vi.fn()} />)
  expect(screen.getByRole('dialog')).toHaveTextContent('输入：original')
  expect(fetcher).not.toHaveBeenCalled()
  await user.dblClick(screen.getByRole('button', { name: '确认发起' }))
  expect(fetcher).toHaveBeenCalledTimes(1)
  expect(fetcher).toHaveBeenCalledWith('/api/workflow/launches/owned-preview/commit', expect.objectContaining({ method: 'POST', body: JSON.stringify({ approved: true }) }))
  await waitFor(() => expect(started).toHaveBeenCalledWith(consoleLaunch))
})

it.each(['reject', 'close', 'expired'] as const)('does not submit when approval is %s', async action => {
  const user = userEvent.setup()
  const fetcher = vi.fn()
  vi.stubGlobal('fetch', fetcher)
  const closed = vi.fn()
  const value = preview()
  if (action === 'expired') value.expiresAt = Date.now() - 1
  render(<MapLaunchConfirmation {...dialog} preview={value} onStarted={vi.fn()} onClose={closed} />)
  if (action === 'close') fireEvent(screen.getByRole('dialog'), new Event('cancel', { cancelable: true }))
  else {
    if (action === 'expired') expect(screen.getByRole('button', { name: '确认发起' })).toBeDisabled()
    await user.click(screen.getByRole('button', { name: '关闭' }))
  }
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
