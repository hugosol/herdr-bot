import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import { SchedulerPanel } from '../../src/scheduler/SchedulerPanel'

const map = (title: string) => ({ title, description: '', variables: [], nodes: {} })
const response = (value: unknown, status = 200) => new Response(JSON.stringify(value), { status })
afterEach(() => vi.unstubAllGlobals())

it('keeps Map navigation and shared definitions stable while loading, ignores stale responses, and still refreshes explicitly', async () => {
  const pending = new Map<string, (response: Response) => void>()
  const fetcher = vi.fn((url: string) => {
    if (url === '/api/scheduler/maps') return Promise.resolve(response({ files: ['first.json', 'second.json', 'third.json'] }))
    if (url === '/api/scheduler/bots') return Promise.resolve(response({ bots: [] }))
    if (url === '/api/scheduler/maps/first.json') return Promise.resolve(response(map('First map')))
    return new Promise<Response>(resolve => { pending.set(url, resolve) })
  })
  vi.stubGlobal('fetch', fetcher)
  render(<SchedulerPanel onConsoleLaunched={vi.fn()} active view="map" onViewChange={vi.fn()} onTask={vi.fn()} onDocks={vi.fn()} />)
  const first = await screen.findByRole('button', { name: 'first.json' })
  await waitFor(() => expect(screen.queryByText('正在读取工作定义……')).not.toBeInTheDocument())
  fireEvent.click(first)
  await screen.findByRole('heading', { name: 'First map' })
  const filter = screen.getByRole('searchbox', { name: '筛选 Map' })
  fireEvent.change(filter, { target: { value: '.json' } })
  fireEvent.click(screen.getByRole('button', { name: 'second.json' }))
  expect(screen.getByText('正在读取 Map……')).toHaveAttribute('role', 'status')
  expect(screen.queryByText('正在读取工作定义……')).not.toBeInTheDocument()
  expect(screen.queryByText('正在读取共享 Bot 目录……')).not.toBeInTheDocument()
  expect(screen.getByRole('button', { name: 'first.json' })).toBe(first)
  expect(filter).toHaveValue('.json')
  expect(fetcher.mock.calls.filter(([url]) => url === '/api/scheduler/bots')).toHaveLength(1)
  expect(fetcher.mock.calls.filter(([url]) => url === '/api/scheduler/maps')).toHaveLength(1)
  fireEvent.click(screen.getByRole('button', { name: 'third.json' }))
  await act(async () => pending.get('/api/scheduler/maps/third.json')!(response(map('Third map'))))
  await screen.findByRole('heading', { name: 'Third map' })
  await act(async () => pending.get('/api/scheduler/maps/second.json')!(response(map('Second map'))))
  expect(screen.queryByRole('heading', { name: 'Second map' })).not.toBeInTheDocument()
  expect(screen.getByRole('heading', { name: 'Third map' })).toBeInTheDocument()
  fireEvent.click(screen.getByRole('button', { name: '刷新全部' }))
  await act(async () => pending.get('/api/scheduler/maps/third.json')!(response(map('Updated third map'))))
  await screen.findByRole('heading', { name: 'Updated third map' })
  expect(fetcher.mock.calls.filter(([url]) => url === '/api/scheduler/bots')).toHaveLength(2)
  expect(fetcher.mock.calls.filter(([url]) => url === '/api/scheduler/maps')).toHaveLength(2)
})

it('recovers an unfinished Bot catalog when selecting a Map cancels initial loading', async () => {
  let finishBots!: (response: Response) => void
  const fetcher = vi.fn((url: string) => {
    if (url === '/api/scheduler/maps') return Promise.resolve(response({ files: ['first.json'] }))
    if (url === '/api/scheduler/bots') {
      return new Promise<Response>(resolve => { finishBots = resolve })
    }
    return Promise.resolve(response(map('First map')))
  })
  vi.stubGlobal('fetch', fetcher)
  render(<SchedulerPanel onConsoleLaunched={vi.fn()} active view="map" onViewChange={vi.fn()} onTask={vi.fn()} onDocks={vi.fn()} />)
  fireEvent.click(await screen.findByRole('button', { name: 'first.json' }))
  await act(async () => finishBots(response({ bots: [] })))
  await screen.findByRole('heading', { name: 'First map' })
  expect(screen.queryByText('正在读取共享 Bot 目录……')).not.toBeInTheDocument()
  expect(screen.getByRole('button', { name: '刷新全部' })).toBeEnabled()
})

it('offers only Pi and OMP worker Tasks as node Bots and flags a chief binding entered by ID', async () => {
  vi.stubGlobal('matchMedia', () => ({ matches: false }))
  const targets = [
    { id: 'worker', taskType: 'normal', harness: 'omp' },
    { id: 'reviewer', taskType: 'normal', harness: 'pi' },
    { id: 'chief', taskType: 'chief', harness: 'pi-durable' },
    { id: 'console', taskType: 'normal', harness: 'pi-durable' },
    { id: 'manager', taskType: 'manager', harness: 'pi-durable' },
  ]
  const node = { title: 'Review', bot_id: 'worker', dock: '', input_message: '', blocked_by: [] }
  vi.stubGlobal('fetch', async (url: string) => {
    switch (url) {
      case '/api/scheduler/maps': return response({ files: ['demo.json'] })
      case '/api/scheduler/maps/demo.json': return response({ ...map('Demo'), nodes: { review: node } })
      case '/api/scheduler/maps/demo.json/nodes/edit': return response({ id: 'review', content: node, revision: { file: 'demo.json', original: '' } })
      case '/api/scheduler/bots': return response({ bots: targets.map(({ id }) => ({
        id, name: id, task_id: id, visible: true, when: '', description: '', input_rule: '', output_rule: '',
      })) })
      case '/api/tasks': return response({ tasks: targets.map(task => ({
        ...task, name: task.id, model: 'default', thinking: 'default', skill: null, prompt: `${task.id} prompt`,
      })), options: { harnesses: ['pi', 'omp', 'pi-durable'], models: ['default'], skills: [], thinking: {} } })
      default: throw new Error(`Unexpected request ${url}`)
    }
  })
  render(<SchedulerPanel onConsoleLaunched={vi.fn()} active view="map" onViewChange={vi.fn()} onTask={vi.fn()} onDocks={vi.fn()} />)
  fireEvent.click(await screen.findByRole('button', { name: 'demo.json' }))
  const graph = await screen.findByRole('group', { name: 'Map 依赖图' })
  fireEvent.click(within(graph).getByRole('button', { name: 'Review review' }))
  fireEvent.click(screen.getByRole('button', { name: '修改 node' }))
  const picker = within(await screen.findByRole('combobox', { name: '选择已有 Bot' }))
  expect(await picker.findByRole('option', { name: 'worker · worker' })).toBeEnabled()
  expect(picker.getByRole('option', { name: 'reviewer · reviewer' })).toBeEnabled()
  expect(picker.queryByRole('option', { name: /chief|console|manager/ })).not.toBeInTheDocument()
  fireEvent.change(screen.getByLabelText('Bot ID'), { target: { value: 'chief' } })
  expect(screen.getByRole('alert')).toHaveTextContent(/chief.*不能用于 Map 节点/)
  expect(screen.queryByText('chief prompt')).not.toBeInTheDocument()
  expect(screen.getByLabelText('Bot ID')).toBeInvalid()
  fireEvent.click(screen.getByRole('button', { name: 'JSON 编辑' }))
  const json = screen.getByLabelText('node 内容 JSON')
  expect(json).toBeInvalid()
  fireEvent.change(json, { target: { value: JSON.stringify({ ...node, bot_id: 'reviewer' }) } })
  expect(json).toBeValid()
  expect(screen.getByText('reviewer prompt')).toBeVisible()
})

it('keeps invalid nodes accessible and shows fresh server diagnostics only on request', async () => {
  vi.stubGlobal('matchMedia', () => ({ matches: false }))
  const node = { title: 'Review', bot_id: 'reviewer', dock: '', input_message: 'Review this', inputs: { source: 'design' } }
  const definition = { ...map('Design'), variables: [{ id: 'design' }, { id: 'design' }], nodes: {
    review: { ...node, blocked_by: ['other', 'missing'] },
    other: { ...node, title: 'Other', blocked_by: ['review'] },
  } }
  const issue = { severity: 'error', code: 'variable-producer-not-ancestor', target: 'node', callChain: ['设计.json:other', 'child.json'],
    nodeId: 'review', inputId: 'source', variableId: 'design', message: '没有前置依赖', suggestion: '补充前置依赖。', sources: ['writer'] }
  const warning = { severity: 'warning', code: 'optional-input-unused', target: 'map', message: '此输入无人使用。', suggestion: '移除无用的输入。' }
  const reports = [{ valid: false, issues: [issue, warning] }, { valid: true, issues: [warning] }]
  const checks: RequestInit[] = []
  const path = '/api/scheduler/maps/' + encodeURIComponent('设计.json')
  vi.stubGlobal('fetch', vi.fn(async (url: string, init?: RequestInit) => {
    if (url === '/api/scheduler/maps') return response({ files: ['设计.json'] })
    if (url === '/api/scheduler/bots') return response({ bots: [] })
    if (url === path) return response(definition)
    if (url === `${path}/check`) { checks.push(init!); return response(reports.shift()) }
    throw new Error(`Unexpected request ${url}`)
  }))
  render(<SchedulerPanel onConsoleLaunched={vi.fn()} active view="map" onViewChange={vi.fn()} onTask={vi.fn()} onDocks={vi.fn()} />)
  fireEvent.click(await screen.findByRole('button', { name: '设计.json' }))
  const graph = await screen.findByRole('group', { name: 'Map 依赖图' })
  expect(within(graph).getByRole('img', { name: 'review → other' })).toBeInTheDocument()
  expect(within(graph).getByRole('img', { name: 'other → review' })).toBeInTheDocument()
  expect(within(graph).queryByRole('img', { name: 'missing → review' })).toBeNull()
  fireEvent.click(within(graph).getByRole('button', { name: 'Review review' }))
  fireEvent.click(screen.getByText('更多配置'))
  expect(screen.getByRole('region', { name: 'blocked_by' })).toHaveTextContent('missing')
  expect(screen.getByRole('button', { name: '修改 node' })).toBeEnabled()
  expect(checks).toEqual([])
  const check = screen.getByRole('button', { name: '检查' })
  fireEvent.click(check)
  const result = screen.getByRole('region', { name: 'Map 检查结果' })
  await waitFor(() => expect(result).toHaveTextContent('检查未通过'))
  for (const text of ['错误 · variable-producer-not-ancestor', '设计.json:other → child.json', '节点 review', '输入 source', '变量 design',
    'writer', issue.message, issue.suggestion, warning.message]) expect(result).toHaveTextContent(text)
  fireEvent.click(check)
  await waitFor(() => expect(result).toHaveTextContent('检查通过'))
  expect(result).toHaveTextContent('警告 · optional-input-unused')
  expect(result).not.toHaveTextContent(issue.message)
  expect(checks.map(request => [request.method, request.body])).toEqual([['POST', undefined], ['POST', undefined]])
})

it('allows checking a structurally unreadable file and drops a late response after switching files', async () => {
  let resolveCheck!: (value: Response) => void
  vi.stubGlobal('fetch', vi.fn(async (url: string) => {
    if (url === '/api/scheduler/maps') return response({ files: ['bad.json', 'next.json'] })
    if (url === '/api/scheduler/bots') return response({ bots: [] })
    if (url.endsWith('/bad.json')) return response({ message: 'nodes.A.input_message' }, 500)
    if (url.endsWith('/check')) return new Promise<Response>(resolve => { resolveCheck = resolve })
    return response(map('Next'))
  }))
  render(<SchedulerPanel onConsoleLaunched={vi.fn()} active view="map" onViewChange={vi.fn()} onTask={vi.fn()} onDocks={vi.fn()} />)
  fireEvent.click(await screen.findByRole('button', { name: 'bad.json' }))
  expect(await screen.findByRole('alert')).toHaveTextContent('nodes.A.input_message')
  fireEvent.click(screen.getByRole('button', { name: '检查' }))
  expect(screen.getByRole('button', { name: '检查' })).toBeDisabled()
  fireEvent.click(screen.getByRole('button', { name: 'next.json' }))
  await screen.findByRole('heading', { name: 'Next' })
  await act(async () => resolveCheck(response({ valid: false, issues: [{ severity: 'error', code: 'map-structure-invalid', target: 'map', message: '来自旧文件' }] })))
  expect(screen.queryByRole('region', { name: 'Map 检查结果' })).toBeNull()
  expect(screen.getByRole('button', { name: '检查' })).toBeEnabled()
})
