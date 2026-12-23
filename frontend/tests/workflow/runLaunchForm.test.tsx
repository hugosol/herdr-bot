import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { RunLaunchForm } from '../../src/workflow/launch/RunLaunchForm'
import type { Task } from '../../src/controllers/taskController'

const options = { harnesses: ['omp', 'pi', 'pi-durable'], models: ['default'], thinking: {}, skills: [], suites: [] }
const tasks: Task[] = (['omp', 'pi', 'pi-durable'] as const).flatMap(harness =>
  (['normal', 'manager', 'chief'] as const).map(taskType => ({
    id: `${harness}-${taskType}`, name: `${harness} ${taskType}`, harness, taskType,
    model: 'default', thinking: 'default', skill: null, prompt: '',
  }))).concat([{ id: 'pi-durable-manager-2', name: 'pi-durable manager 2', harness: 'pi-durable', taskType: 'manager',
    model: 'default', thinking: 'default', skill: null, prompt: '' }])

function response(body: unknown): Response {
  return { ok: true, status: 200, json: async () => body } as Response
}

afterEach(() => { vi.unstubAllGlobals(); window.location.hash = '' })

it('sends public text and file inputs separately and distinguishes empty from omitted text at preflight and launch', async () => {
  const user = userEvent.setup()
  const file = 'github-repository-exploration.json'
  const calls: { url: string; body: unknown }[] = []
  vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input)
    if (url === '/api/tasks') return response({ tasks, options })
    if (url === '/api/docks') return response({ docks: [{ id: 'test/pi-work', path: 'C:/docks/pi-work' }] })
    if (url === '/api/docks/entries?dock=C%3A%2Fdocks%2Fpi-work&path=') return response({
      dock: 'C:/docks/pi-work', path: '', entries: [{ kind: 'directory', name: 'docs', path: 'docs' }],
    })
    if (url === '/api/docks/entries?dock=C%3A%2Fdocks%2Fpi-work&path=docs') return response({
      dock: 'C:/docks/pi-work', path: 'docs', entries: [{ kind: 'file', name: 'brief.txt', path: 'docs/brief.txt' }],
    })
    calls.push({ url, body: JSON.parse(String(init?.body)) })
    if (url === `/api/scheduler/maps/${file}/preflight`) return response({ valid: true })
    if (url === `/api/scheduler/maps/${file}/launch-preview`) return response({ previewId: 'github-preview', title: '确认 Map 发起', message: '参数预览', expiresAt: Date.now() + 60_000 })
    if (url === '/api/workflow/launches/github-preview/commit') return response({ kind: 'native', runId: 'github-run' })
    throw new Error(`Unexpected request ${url}`)
  }))
  render(<RunLaunchForm onConsoleLaunched={vi.fn()} file={file} declarations={[
    { id: 'github_url', variable: 'remote', mode: 'text', required: true },
    { id: 'parent_directory', variable: 'folder', mode: 'text', required: true },
    { id: 'notes', variable: 'context', mode: 'text', required: false },
    { id: 'omit', variable: 'unused', mode: 'text', required: false },
    { id: 'source', variable: 'brief', mode: 'file', required: true },
  ]} active onClose={vi.fn()} onNode={vi.fn()} onBot={vi.fn()} onTask={vi.fn()} onDocks={vi.fn()} />)
  const manager = screen.getByRole('combobox', { name: '管理者 Task' })
  await waitFor(() => expect(manager).not.toBeDisabled())
  await user.selectOptions(manager, 'pi-durable-manager')
  await user.selectOptions(screen.getByRole('combobox', { name: '管理者 Dock' }), 'test/pi-work')
  const link = screen.getByRole('textbox', { name: /github_url/ })
  const parent = screen.getByRole('textbox', { name: /parent_directory/ })
  expect(link).not.toBeRequired()
  expect(parent).not.toBeRequired()
  await user.type(link, 'https://github.com/example/repo')
  await user.type(parent, 'D:/repos')
  await user.type(screen.getByRole('textbox', { name: '本次要求' }), '  **梳理 CLI 入口**\n\n只读检查。  ')
  await user.click(screen.getByRole('button', { name: '提供空文本 notes' }))
  await user.type(screen.getByRole('textbox', { name: /omit/ }), 'do not send')
  await user.click(screen.getByRole('button', { name: '不提供 omit' }))
  await user.click(screen.getByRole('button', { name: '选择文件 source' }))
  await user.click(await screen.findByRole('button', { name: 'docs/' }))
  await user.click(await screen.findByRole('button', { name: 'brief.txt' }))
  expect(screen.getByRole('textbox', { name: /文件输入 source/ })).toHaveValue('C:/docks/pi-work/docs/brief.txt')
  await user.click(screen.getByRole('button', { name: '校验启动配置' }))
  expect(await screen.findByRole('status')).toHaveTextContent('配置校验通过')
  await user.click(screen.getByRole('button', { name: '发起流程' }))
  await user.click(await screen.findByRole('button', { name: '批准本次操作' }))
  await waitFor(() => expect(window.location.hash).toBe('#workflow/github-run'))
  const body = {
    managerTaskId: 'pi-durable-manager', dock: 'test/pi-work', userInput: '  **梳理 CLI 入口**\n\n只读检查。  ',
    parameters: { github_url: 'https://github.com/example/repo', parent_directory: 'D:/repos', notes: '' },
    fileInputs: [{ id: 'source', path: 'C:/docks/pi-work/docs/brief.txt' }],
  }
  expect(calls).toEqual([
    { url: '/api/scheduler/maps/github-repository-exploration.json/preflight', body },
    { url: '/api/scheduler/maps/github-repository-exploration.json/launch-preview', body },
    { url: '/api/workflow/launches/github-preview/commit', body: { approved: true } },
  ])
})

it('fills loaded Map defaults without replacing selections or refilling cleared fields', async () => {
  const user = userEvent.setup()
  vi.stubGlobal('fetch', vi.fn(async (request: RequestInfo | URL) => {
    if (String(request) === '/api/tasks') return response({ tasks, options })
    if (String(request) === '/api/docks') return response({ docks: [{ id: 'test/default', path: 'C:/docks/default' }, { id: 'test/override', path: 'C:/docks/override' }] })
    throw new Error(`Unexpected request ${request}`)
  }))
  const props = { file: 'defaults.json', active: true, onClose: vi.fn(), onNode: vi.fn(), onBot: vi.fn(), onTask: vi.fn(), onDocks: vi.fn(), onConsoleLaunched: vi.fn() }
  const { rerender } = render(<RunLaunchForm {...props} />)
  const manager = screen.getByRole('combobox', { name: '管理者 Task' })
  const dock = screen.getByRole('combobox', { name: '管理者 Dock' })
  await waitFor(() => expect(manager).not.toBeDisabled())
  rerender(<RunLaunchForm {...props} defaultManagerTaskId="pi-durable-manager" defaultDock="test/default" />)
  expect(manager).toHaveValue('pi-durable-manager')
  expect(dock).toHaveValue('test/default')

  await user.selectOptions(manager, 'pi-durable-manager-2')
  await user.selectOptions(dock, '')
  rerender(<RunLaunchForm {...props} />)
  rerender(<RunLaunchForm {...props} defaultManagerTaskId="pi-durable-manager" defaultDock="test/override" />)
  expect(manager).toHaveValue('pi-durable-manager-2')
  expect(dock).toHaveValue('')
})

it('AH19 lists every harness’s manager Tasks only and sends the selected Pi manager unchanged to preflight and launch', async () => {
  const user = userEvent.setup()
  const calls: { url: string; body: unknown }[] = []
  vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input)
    calls.push({ url, body: init?.body ? JSON.parse(String(init.body)) : null })
    if (url === '/api/tasks') return response({ tasks, options })
    if (url === '/api/docks') return response({ docks: [{ id: 'test/pi-work', path: 'C:/docks/pi-work' }] })
    if (url === '/api/scheduler/maps/mixed.json/preflight') return response({ valid: true })
    if (url === '/api/scheduler/maps/mixed.json/launch-preview') return response({ previewId: 'pi-preview', title: '确认 Map 发起', message: 'Pi 原始要求', expiresAt: Date.now() + 60_000 })
    if (url === '/api/workflow/launches/pi-preview/commit') return response({ kind: 'native', runId: 'pi-run' })
    throw new Error(`Unexpected request ${url}`)
  }))
  render(<RunLaunchForm onConsoleLaunched={vi.fn()} file="mixed.json" declarations={[{ id: 'brief', variable: 'document', mode: 'file', required: true, description: '业务委托及约束。' }]} requirements={'# 输入材料\n\n请提供 **背景**。\n\n<script>window.unsafe = true</script>'} active onClose={vi.fn()} onNode={vi.fn()} onBot={vi.fn()} onTask={vi.fn()} onDocks={vi.fn()} />)
  expect(screen.getByRole('heading', { name: '输入材料' })).toBeInTheDocument()
  expect(screen.getByText('背景').tagName).toBe('STRONG')
  expect(document.querySelector('script')).toBeNull()
  expect(screen.getByRole('textbox', { name: /业务委托及约束/ })).not.toBeRequired()
  const manager = screen.getByRole('combobox', { name: '管理者 Task' })
  await waitFor(() => expect(manager).not.toBeDisabled())
  expect(within(manager).getAllByRole('option').map(option => option.textContent)).toEqual(['请选择管理者 Task', 'pi-durable manager', 'pi-durable manager 2'])
  await user.selectOptions(manager, 'pi-durable-manager')
  await user.selectOptions(screen.getByRole('combobox', { name: '管理者 Dock' }), 'test/pi-work')
  await user.type(screen.getByRole('textbox', { name: '本次要求' }), 'Pi 原始要求')
  await user.click(screen.getByRole('button', { name: '校验启动配置' }))
  expect(await screen.findByRole('status')).toHaveTextContent('配置校验通过')
  await user.click(screen.getByRole('button', { name: '发起流程' }))
  await user.click(await screen.findByRole('button', { name: '批准本次操作' }))
  await waitFor(() => expect(window.location.hash).toBe('#workflow/pi-run'))
  expect(calls.filter(call => call.body !== null)).toEqual([
    { url: '/api/scheduler/maps/mixed.json/preflight', body: { managerTaskId: 'pi-durable-manager', dock: 'test/pi-work', userInput: 'Pi 原始要求' } },
    { url: '/api/scheduler/maps/mixed.json/launch-preview', body: { managerTaskId: 'pi-durable-manager', dock: 'test/pi-work', userInput: 'Pi 原始要求' } },
    { url: '/api/workflow/launches/pi-preview/commit', body: { approved: true } },
  ])
})
