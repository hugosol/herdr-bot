import { act, fireEvent, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import App from '../../src/app/App'

beforeEach(() => {
  window.history.replaceState(null, '', '/')
})

afterEach(() => { vi.unstubAllGlobals() })

function mobileViewport() {
  const media = Object.assign(new EventTarget(), { matches: true })
  vi.stubGlobal('matchMedia', (query: string) => query.includes('max-width') ? media : { matches: false })
  return media
}

describe('App navigation', () => {
  it('opens Task first and returns there after reloading from Agent', async () => {
    const user = userEvent.setup()
    const page = render(<App />)
    const nav = within(screen.getByRole('navigation', { name: '主导航' }))
    expect(nav.getAllByRole('tab').map(tab => tab.textContent)).toEqual(['task', 'dock', 'scheduler', 'console', 'agent', 'suite', 'bot', 'trigger', 'config'])
    expect(nav.getByRole('tab', { selected: true })).toHaveAccessibleName('task')
    expect(screen.getByRole('tabpanel', { name: 'task' })).toBeVisible()
    await user.click(nav.getByRole('tab', { name: 'console' }))
    expect(screen.getByRole('tabpanel', { name: '对话' })).toBeVisible()
    await user.click(nav.getByRole('tab', { name: 'agent' }))
    expect(screen.getByTestId('panel-agent')).toBeVisible()
    page.unmount()
    render(<App />)
    expect(screen.getByRole('tabpanel', { name: 'task' })).toBeVisible()
    expect(screen.getByTestId('panel-agent')).not.toBeVisible()
  })

  it('retains native keyboard activation and wraps through visible mobile entries', async () => {
    mobileViewport()
    const user = userEvent.setup()
    render(<App />)
    screen.getByRole('tab', { name: 'task' }).focus()
    await user.tab()
    expect(screen.getByRole('tab', { name: 'dock' })).toHaveFocus()
    await user.keyboard(' ')
    expect(screen.getByTestId('panel-files')).toBeVisible()
    await user.keyboard('{ArrowRight}')
    expect(screen.getByRole('tab', { name: 'scheduler' })).toHaveFocus()
    expect(screen.getByRole('tabpanel', { name: 'scheduler' })).toBeVisible()
    await user.keyboard('{ArrowRight}')
    expect(screen.getByRole('tab', { name: 'console' })).toHaveFocus()
    await user.keyboard('{ArrowRight}')
    expect(screen.getByRole('tab', { name: 'task' })).toHaveFocus()
    await user.keyboard('{ArrowLeft}')
    expect(screen.getByRole('tab', { name: 'console' })).toHaveFocus()
    await user.keyboard('{Home}')
    expect(screen.getByRole('tab', { name: 'task' })).toHaveAttribute('aria-selected', 'true')
    await user.keyboard('{End}')
    expect(screen.getByRole('tab', { name: 'console' })).toHaveAttribute('aria-selected', 'true')
  })

  it('switches groups only from a deliberate navigation-strip swipe and remembers each group selection', async () => {
    mobileViewport()
    const user = userEvent.setup()
    render(<App />)
    const nav = screen.getByRole('navigation', { name: '主导航' })
    Object.defineProperty(nav.querySelector('.layout-nav-viewport'), 'clientWidth', { value: 300 })
    const swipe = (target: HTMLElement, from: number, to: number) => {
      fireEvent.touchStart(target, { touches: [{ identifier: 1, clientX: from, clientY: 20 }] })
      fireEvent.touchMove(target, { touches: [{ identifier: 1, clientX: to, clientY: 20 }] })
      fireEvent.touchEnd(target, { touches: [], changedTouches: [{ identifier: 1, clientX: to, clientY: 20 }] })
    }
    await user.click(screen.getByRole('tab', { name: 'dock' }))
    swipe(screen.getByTestId('panel-files'), 20, 200)
    swipe(nav, 280, 181)
    expect(screen.getByRole('tab', { name: 'dock' })).toHaveAttribute('aria-selected', 'true')
    swipe(nav, 280, 190)
    expect(screen.getByRole('tab', { name: 'dock' })).toHaveAttribute('aria-selected', 'true')
    fireEvent.touchStart(nav, { touches: [{ identifier: 1, clientX: 20, clientY: 20 }] })
    fireEvent.touchCancel(nav)
    fireEvent.touchEnd(nav, { touches: [], changedTouches: [{ identifier: 1, clientX: 200, clientY: 20 }] })
    expect(screen.queryByRole('tab', { name: 'agent' })).toBeNull()
    swipe(nav, 280, 180)
    expect(within(nav).getAllByRole('tab').map(tab => tab.textContent)).toEqual(['agent', 'suite', 'bot', 'trigger', 'config'])
    expect(within(nav).getByRole('tab', { selected: true })).toHaveAccessibleName('agent')
    await user.click(screen.getByRole('tab', { name: 'trigger' }))
    await user.keyboard('{ArrowRight}')
    expect(screen.getByRole('tab', { name: 'config' })).toHaveFocus()
    expect(screen.getByRole('tabpanel', { name: 'config' })).toBeVisible()
    await user.keyboard('{ArrowRight}')
    expect(screen.getByRole('tab', { name: 'agent' })).toHaveFocus()
    await user.keyboard('{End}')
    expect(screen.getByRole('tab', { name: 'config' })).toHaveFocus()
    swipe(nav, 20, 120)
    expect(screen.getByRole('tab', { name: 'dock' })).toHaveAttribute('aria-selected', 'true')
    swipe(nav, 280, 180)
    expect(screen.getByRole('tab', { name: 'config' })).toHaveAttribute('aria-selected', 'true')
  })

  it('opens an Agent history deep link with its own mobile group selected', () => {
    mobileViewport()
    window.history.replaceState(null, '', '/#agent/history/alpha')
    render(<App />)
    const nav = within(screen.getByRole('navigation', { name: '主导航' }))
    expect(nav.getByRole('tab', { selected: true })).toHaveAccessibleName('agent')
    expect(nav.queryByRole('tab', { name: 'task' })).toBeNull()
    expect(screen.getByTestId('panel-agent')).toBeVisible()
  })

  it('closes the mobile drawer at desktop width without replacing the current page or changing the URL', async () => {
    window.history.replaceState(null, '', '/?other=keep#anchor')
    const media = mobileViewport()
    const resize = (mobile: boolean) => act(() => {
      media.matches = mobile
      media.dispatchEvent(new Event('change'))
    })
    const user = userEvent.setup()
    render(<App />)
    await user.click(screen.getByRole('tab', { name: 'dock' }))
    const dock = screen.getByTestId('panel-files')
    await user.click(screen.getByRole('button', { name: '展开导航' }))
    expect(screen.getByRole('button', { name: '收起导航' })).toBeVisible()
    resize(false)
    expect(screen.queryByRole('button', { name: /导航$/ })).toBeNull()
    expect(screen.getByRole('tab', { name: 'bot' })).toBeVisible()
    expect(screen.getByRole('main')).not.toHaveAttribute('inert')
    resize(true)
    expect(screen.getByRole('button', { name: '展开导航' })).toBeVisible()
    expect(screen.queryByRole('tab', { name: 'bot' })).toBeNull()
    expect(screen.getByTestId('panel-files')).toBe(dock)
    expect(dock).toBeVisible()
    expect(window.location.search).toBe('?other=keep')
    expect(window.location.hash).toBe('#anchor')
  })

  it('returns from Server to the selected scheduler subview and restores focus', async () => {
    const user = userEvent.setup()
    render(<App />)
    await user.click(screen.getByRole('tab', { name: 'bot' }))
    await user.click(screen.getByTestId('server-button'))
    expect(screen.getByTestId('server-page')).toBeVisible()
    expect(screen.queryByRole('tablist')).toBeNull()
    expect(screen.getByTestId('start-button')).toBeEnabled()
    expect(screen.getByTestId('stop-button')).toBeEnabled()
    expect(screen.getByTestId('server-back')).toHaveAccessibleName('返回')
    expect(screen.queryByTestId('server-button')).toBeNull()
    await user.click(screen.getByTestId('server-back'))
    expect(screen.getByTestId('server-button')).toHaveTextContent('server')
    expect(screen.getByTestId('panel-scheduler')).toBeVisible()
    expect(screen.getByRole('tab', { name: 'bot' })).toHaveFocus()
    expect(screen.getByRole('region', { name: '共享 Bot 列表' })).toBeVisible()
  })

  it('keeps the application brand and the active page heading', () => {
    render(<App />)
    expect(screen.getByText('Pi-Argonauts', { exact: true })).toBeVisible()
    expect(screen.getByRole('heading', { level: 1, name: 'Task' })).toBeVisible()
  })
})
