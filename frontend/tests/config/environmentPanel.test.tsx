import { act, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { EnvironmentPanel } from '../../src/config/EnvironmentPanel'
import type { Dependency, EnvironmentSnapshot } from '../../src/controllers/environmentController'

const inspect: Dependency = {
  key: 'features.inspect', entry: 'C:/my tools/inspect.exe', checkParams: ['--check', 'two words', ''], expectPattern: null,
  required: false, dependencies: [], sources: ['tools'], thirdParty: true, state: 'unchecked', message: null, stdout: '', stderr: '',
}
const first: EnvironmentSnapshot = {
  running: false, checkedAt: null, confirmation: 'this-run', dependencies: [inspect], suites: [], errors: [],
}

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

it('asks once per run for all third-party argv, including an empty argv but not file checks', async () => {
  const user = userEvent.setup()
  const dependencies = [inspect,
    { ...inspect, key: 'features.info', entry: 'info', checkParams: [] },
    { ...inspect, key: 'features.viewer', entry: 'viewer', checkParams: null },
    { ...inspect, key: 'core.bun', entry: 'bun', thirdParty: false },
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
  expect(dialog.getByText(inspect.entry)).toBeVisible()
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

it('orders each scope by method then name, keeping marks and sources separate from results', async () => {
  const user = userEvent.setup()
  const node: Dependency = { ...inspect, key: 'core.node', entry: 'node', required: true, thirdParty: false, sources: ['builtin'] }
  const dependencies = [
    { ...inspect, key: 'features.alpha', checkParams: null },
    { ...node, key: 'core.abc', checkParams: null, required: false },
    { ...inspect, key: 'features.zeta', checkParams: [] },
    { ...inspect, sources: ['builtin', 'tools'], dependencies: ['core.node'] },
    node,
    { ...node, key: 'core.bun', required: false },
  ]
  vi.stubGlobal('fetch', async (_url: string, init: RequestInit) => Response.json(init.method === 'POST'
    ? { ...first, checkedAt: 1234, dependencies: dependencies.map(item => ({ ...item, state: item.key === node.key ? 'failed' : 'passed' })) }
    : { ...first, dependencies }))
  render(<EnvironmentPanel />)
  const list = within(await screen.findByRole('group', { name: '依赖清单' }))
  const row = (name: string) => within(list.getByRole('group', { name }))
  function expectOrder() {
    const rows = list.getAllByRole('group', { name: /^(core|features)\./ })
    const expected = ['core.bun', 'core.node', 'core.abc', inspect.key, 'features.zeta', 'features.alpha']
    expect(rows).toHaveLength(expected.length)
    rows.forEach((item, index) => expect(item).toHaveAccessibleName(expected[index]))
  }
  expectOrder()
  for (const label of ['用命令验证', '仅检查入口', '启动必需']) expect(list.getByText(label)).toBeVisible()
  for (const [key, label] of [['features.zeta', '用命令验证'], ['core.abc', '仅检查入口']]) {
    expect(row(key).getByRole('img', { name: label })).toHaveAttribute('title', label)
  }
  const required = row(node.key).getByRole('img', { name: '启动必需' })
  expect(required).toBeVisible()
  expect(required).toHaveTextContent('*')
  expect(row(node.key).getByRole('img', { name: '用命令验证' })).toBeVisible()
  expect(row('core.bun').queryByRole('img', { name: '启动必需' })).not.toBeInTheDocument()
  await user.click(list.getByRole('button', { name: '展开全部' }))
  expect(row(node.key).queryByText('声明来源')).not.toBeInTheDocument()
  expect(row(node.key).queryByText('builtin')).not.toBeInTheDocument()
  expect(row(inspect.key).getByText('声明来源').nextElementSibling?.textContent).toBe('builtin\ntools')
  expect(row(inspect.key).getByText('core.node').closest('li')).toHaveTextContent('未检测')
  await user.click(screen.getByRole('button', { name: '检查依赖' }))
  await user.click(screen.getByRole('button', { name: '确认并检查' }))
  expect(await row(node.key).findByText('检测失败')).toBeVisible()
  expect(row(inspect.key).getByText('core.node').closest('li')).toHaveTextContent('检测失败')
  expect(row(node.key).getByRole('img', { name: '启动必需' })).toBeVisible()
  expectOrder()
})

it('shows declaration errors and each Suite requirement separately from failed probe output', async () => {
  const stdout = '  first\n\nlast\n'
  const stderr = 'diagnostic\ttext\n'
  const snapshot: EnvironmentSnapshot = {
    ...first, checkedAt: 1234, errors: ['other/setup.toml：验证方式冲突'],
    dependencies: [
      { ...inspect, state: 'failed', stdout, stderr, message: '退出码 1' },
      { ...inspect, key: 'core.bun', state: 'invalid', thirdParty: false, message: '循环依赖' },
    ],
    suites: [{ id: 'example-omp', name: 'Example', dependencies: [inspect.key, 'core.bun', 'core.omp'], issues: ['扩展入口不存在'], state: 'blocked' }],
  }
  vi.stubGlobal('fetch', async () => Response.json(snapshot))
  const user = userEvent.setup()
  render(<EnvironmentPanel />)
  expect(await screen.findByRole('alert')).toHaveTextContent('other/setup.toml：验证方式冲突')
  const item = within(screen.getByRole('group', { name: inspect.key }))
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
  expect(suite.getByText(inspect.key).closest('li')).toHaveTextContent('检测失败')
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
  snapshot = { ...snapshot, running: false, checkedAt: 5678, dependencies: [{ ...inspect, state: 'passed' }] }
  await act(async () => { await vi.advanceTimersToNextTimerAsync() })
  expect(start).toBeEnabled()
  expect(screen.getByText('通过')).toBeVisible()
  expect(screen.getByRole('time')).toHaveAttribute('datetime', '1970-01-01T00:00:05.678Z')
})

it.each([{ required: undefined }, { required: 'false' }, { dependencies: undefined }, { checkParams: undefined }, { checkParams: [1] }])(
  'rejects incomplete dependency declarations before offering execution (%j)', async invalid => {
    vi.stubGlobal('fetch', async () => Response.json({ ...first, dependencies: [{ ...inspect, ...invalid }] }))
    render(<EnvironmentPanel />)
    expect(await screen.findByRole('alert')).toHaveTextContent('环境检测响应无效')
    expect(screen.queryByRole('button', { name: '检查依赖' })).not.toBeInTheDocument()
  },
)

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
  expect(screen.queryByText(inspect.entry)).not.toBeInTheDocument()
})

it('removes the local report and controls when the server forbids access', async () => {
  vi.stubGlobal('fetch', async (url: string) => url === '/api/config/environment'
    ? Response.json({ ...first, confirmation: null, dependencies: [{ ...inspect, thirdParty: false }] })
    : Response.json({ message: 'private error' }, { status: 403 }))
  const user = userEvent.setup()
  render(<EnvironmentPanel />)
  await user.click(await screen.findByRole('button', { name: '检查依赖' }))
  expect(await screen.findByText('仅可在服务所在机器上查看和检查环境依赖。')).toBeVisible()
  expect(screen.queryByRole('button')).not.toBeInTheDocument()
  expect(screen.queryByText(inspect.entry)).not.toBeInTheDocument()
  expect(screen.queryByText('private error')).not.toBeInTheDocument()
})
