import { act, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { EnvironmentPanel } from '../../src/config/EnvironmentPanel'
import type { Dependency, EnvironmentSnapshot } from '../../src/controllers/environmentController'

const probe: Dependency = {
  key: 'features.inspect', entry: 'C:/my tools/inspect.exe', probe: ['--check', 'two words', ''], expectPattern: null,
  requires: [], sources: ['tools/setup.toml'], thirdParty: true, state: 'unchecked', message: null, stdout: '', stderr: '',
}
const first: EnvironmentSnapshot = {
  running: false, checkedAt: null, confirmation: 'this-run', dependencies: [probe], suites: [], errors: [],
}

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

it('asks once per run for all third-party argv, including an empty argv but not file checks', async () => {
  const user = userEvent.setup()
  const dependencies = [probe,
    { ...probe, key: 'features.info', entry: 'info', probe: [] },
    { ...probe, key: 'features.viewer', entry: 'viewer', probe: null },
    { ...probe, key: 'core.bun', entry: 'bun', thirdParty: false },
  ]
  const submissions: unknown[] = []
  vi.stubGlobal('fetch', async (url: string, init: RequestInit) => {
    if (url === '/api/config/environment') return Response.json({ ...first, dependencies })
    if (url !== '/api/config/environment/check' || init.method !== 'POST') throw new Error('Unexpected request')
    submissions.push(JSON.parse(String(init.body)))
    return Response.json({ ...first, dependencies, checkedAt: 1234, confirmation: 'next-run' })
  })
  render(<EnvironmentPanel />)
  const start = await screen.findByRole('button', { name: '检查依赖' })
  await user.click(start)
  const dialog = within(screen.getByRole('dialog', { name: '确认第三方探测命令' }))
  expect(dialog.getByText(probe.entry)).toBeVisible()
  expect(dialog.getByText('["--check","two words",""]')).toBeVisible()
  expect(dialog.getByText('info')).toBeVisible()
  expect(dialog.getByText('[]')).toBeVisible()
  expect(dialog.queryByText('viewer')).not.toBeInTheDocument()
  expect(dialog.queryByText('bun')).not.toBeInTheDocument()
  await user.click(dialog.getByRole('button', { name: '取消' }))
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  expect(submissions).toEqual([])
  for (const confirmation of ['this-run', 'next-run']) {
    await user.click(start)
    await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: '确认并检查' }))
    expect(submissions.at(-1)).toEqual({ confirmation })
  }
  expect(submissions).toHaveLength(2)
})

it('shows declaration errors and each Suite requirement separately from failed probe output', async () => {
  const stdout = '  first\n\nlast\n'
  const stderr = 'diagnostic\ttext\n'
  const snapshot: EnvironmentSnapshot = {
    ...first, checkedAt: 1234, errors: ['other/setup.toml：验证方式冲突'],
    dependencies: [
      { ...probe, state: 'failed', stdout, stderr, message: '退出码 1' },
      { ...probe, key: 'core.bun', state: 'invalid', thirdParty: false, message: '循环依赖' },
    ],
    suites: [{ id: 'example-omp', name: 'Example', requires: [probe.key, 'core.bun', 'core.omp'], issues: ['扩展入口不存在'], state: 'blocked' }],
  }
  vi.stubGlobal('fetch', async () => Response.json(snapshot))
  const user = userEvent.setup()
  render(<EnvironmentPanel />)
  expect(await screen.findByRole('alert')).toHaveTextContent('other/setup.toml：验证方式冲突')
  const item = within(screen.getByRole('group', { name: probe.key }))
  const list = within(screen.getByRole('group', { name: '依赖清单' }))
  expect(item.getByText('检测失败')).toBeVisible()
  expect(item.getByText('退出码 1')).not.toBeVisible()
  await user.click(item.getByText('inspect'))
  expect(item.getByText('退出码 1')).toBeVisible()
  await user.click(list.getByText('core'))
  await user.click(list.getByRole('button', { name: '展开全部' }))
  expect(list.getByText('循环依赖')).toBeVisible()
  expect(item.getByLabelText('标准输出').textContent).toBe(stdout)
  expect(item.getByLabelText('标准错误').textContent).toBe(stderr)
  await user.click(item.getByText('inspect'))
  expect(await list.findByRole('button', { name: '展开全部' })).toBeVisible()
  await user.click(item.getByText('inspect'))
  await user.click(await list.findByRole('button', { name: '收起全部' }))
  expect(list.getByText('循环依赖')).not.toBeVisible()
  expect(within(list.getByRole('group', { name: 'core.bun' })).getByText('声明错误')).toBeVisible()
  expect(item.getByLabelText('标准输出')).not.toBeVisible()
  await user.click(screen.getByText('Suite 检查 · 1'))
  const suite = within(screen.getByRole('region', { name: 'example-omp' }))
  expect(suite.getByText('依赖未满足')).toBeVisible()
  expect(suite.getByText('扩展入口不存在')).toBeVisible()
  expect(suite.getByText(probe.key).closest('li')).toHaveTextContent('检测失败')
  expect(suite.getByText('core.bun').closest('li')).toHaveTextContent('声明错误')
  expect(suite.getByText('core.omp').closest('li')).toHaveTextContent('未声明')
})

it('observes another page’s run and keeps the last completion time until the new result arrives', async () => {
  vi.useFakeTimers()
  let snapshot = { ...first, checkedAt: 1234 }
  vi.stubGlobal('fetch', async () => Response.json(snapshot))
  await act(async () => { render(<EnvironmentPanel />) })
  const start = screen.getByRole('button', { name: '检查依赖' })
  expect(start).toBeEnabled()
  snapshot = { ...snapshot, running: true }
  await act(async () => { await vi.advanceTimersToNextTimerAsync() })
  expect(start).toBeDisabled()
  expect(screen.getByText(/正在检测/)).toBeVisible()
  expect(screen.getByRole('time')).toHaveAttribute('datetime', '1970-01-01T00:00:01.234Z')
  snapshot = { ...snapshot, running: false, checkedAt: 5678, dependencies: [{ ...probe, state: 'passed' }] }
  await act(async () => { await vi.advanceTimersToNextTimerAsync() })
  expect(start).toBeEnabled()
  expect(screen.getByText('通过')).toBeVisible()
  expect(screen.getByRole('time')).toHaveAttribute('datetime', '1970-01-01T00:00:05.678Z')
})

it('does not offer execution for an unconfirmed third-party command', async () => {
  vi.stubGlobal('fetch', async () => Response.json({ ...first, confirmation: null }))
  render(<EnvironmentPanel />)
  expect(await screen.findByRole('alert')).toHaveTextContent('环境检测响应无效')
  expect(screen.queryByRole('button', { name: '检查依赖' })).not.toBeInTheDocument()
})

it('does not expose a check action or output when a remote page opens Config', async () => {
  vi.stubGlobal('fetch', async () => Response.json({ ...first, message: 'private error' }, { status: 403 }))
  render(<EnvironmentPanel />)
  expect(await screen.findByText('仅可在服务所在机器上查看和检查环境依赖。')).toBeVisible()
  expect(screen.queryByRole('button')).not.toBeInTheDocument()
  expect(screen.queryByText(probe.entry)).not.toBeInTheDocument()
})

it('removes the local report and controls when the server forbids access', async () => {
  vi.stubGlobal('fetch', async (url: string) => url === '/api/config/environment'
    ? Response.json({ ...first, confirmation: null, dependencies: [{ ...probe, thirdParty: false }] })
    : Response.json({ message: 'private error' }, { status: 403 }))
  const user = userEvent.setup()
  render(<EnvironmentPanel />)
  await user.click(await screen.findByRole('button', { name: '检查依赖' }))
  expect(await screen.findByText('仅可在服务所在机器上查看和检查环境依赖。')).toBeVisible()
  expect(screen.queryByRole('button')).not.toBeInTheDocument()
  expect(screen.queryByText(probe.entry)).not.toBeInTheDocument()
  expect(screen.queryByText('private error')).not.toBeInTheDocument()
})
