import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, describe, expect, it, vi } from 'vitest'

import App from '../../src/app/App'

afterEach(() => {
  vi.unstubAllGlobals()
})

describe('App（herdr-bot 主界面）', () => {
  it('渲染标题、两个固定操作与初始反馈', async () => {
    render(<App />)
    await userEvent.setup().click(screen.getByTestId('server-button'))

    expect(screen.getByRole('heading', { name: 'Server' })).toBeVisible()
    expect(screen.getByTestId('start-button')).toBeEnabled()
    expect(screen.getByTestId('stop-button')).toBeEnabled()
    expect(screen.getByTestId('operation-result')).toHaveTextContent('尚未提交操作。')
  })

  it('点击「启动」提交请求并显示执行完成反馈', async () => {
    const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      if (String(input) === '/api/agents/orchestrate' && (init?.method ?? 'GET') === 'GET') {
        return Response.json({ agents: [] })
      }
      if (String(input) !== '/api/operations/start' || init?.method !== 'POST') {
        throw new Error('未知请求：' + input)
      }
      return Response.json({
        operation: 'start',
        ended: true,
        started: true,
        exitCode: 0,
        outcome: 'completed',
      })
    })
    vi.stubGlobal('fetch', fetchMock)

    const user = userEvent.setup()
    render(<App />)

    await user.click(screen.getByTestId('server-button'))
    await user.click(screen.getByTestId('start-button'))

    expect(await screen.findByTestId('operation-result')).toHaveTextContent(
      '启动脚本调用已结束：脚本执行完成（退出码 0）。',
    )
    expect(fetchMock).toHaveBeenCalledWith('/api/operations/start', { method: 'POST' })
  })
})
