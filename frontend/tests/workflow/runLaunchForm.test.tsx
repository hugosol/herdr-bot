import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { RunLaunchForm } from '../../src/workflow/launch/RunLaunchForm'
import type { WorkflowMap } from '../../src/controllers/schedulerController'
import type { Task } from '../../src/controllers/taskController'

const map: WorkflowMap = { title: '仓库探索', description: '', variables: [], nodes: {} }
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
    if (url === `/api/scheduler/maps/${file}/launch-preview`) return response({ previewId: 'github-preview', title: '确认 Map 发起', message: '参数预览', expiresAt: null })
    if (url === '/api/workflow/launches/github-preview/commit') return response({ kind: 'native', runId: 'github-run' })
    throw new Error(`Unexpected request ${url}`)
  }))
  const closed = vi.fn()
  render(<RunLaunchForm onConsoleLaunched={vi.fn()} file={file} map={{ ...map,
    variables: ['remote', 'folder', 'context', 'unused', 'brief'].map(id => ({ id })),
    inputs: {
      github_url: { variable: 'remote', mode: 'text', required: true },
      source: { variable: 'brief', mode: 'file', required: true },
      parent_directory: { variable: 'folder', mode: 'text', required: true },
      notes: { variable: 'context', mode: 'text', required: false },
      omit: { variable: 'unused', mode: 'text', required: false },
    },
  }} active onClose={closed} onNode={vi.fn()} onBot={vi.fn()} onTask={vi.fn()} onDocks={vi.fn()} />)
  const manager = screen.getByRole('combobox', { name: '管理者 Task' })
  await waitFor(() => expect(manager).not.toBeDisabled())
  await user.selectOptions(manager, 'pi-durable-manager')
  await user.selectOptions(screen.getByRole('combobox', { name: '管理者 Dock' }), 'test/pi-work')
  const link = screen.getByRole('textbox', { name: /github_url/ })
  const parent = screen.getByRole('textbox', { name: /parent_directory/ })
  expect(link).toBeRequired()
  expect(parent).toBeRequired()
  expect(screen.getAllByRole('textbox').slice(0, 3)).toEqual([link, screen.getByRole('textbox', { name: '文件输入 source' }), parent])
  await user.type(link, 'https://github.com/example/repo')
  await user.type(parent, 'D:/repos')
  await user.type(screen.getByRole('textbox', { name: '本次要求' }), '  **梳理 CLI 入口**\n\n只读检查。  ')
  await user.click(screen.getByLabelText('更多操作 notes'))
  await user.click(screen.getByRole('button', { name: '提供空文本 notes' }))
  await user.type(screen.getByRole('textbox', { name: /omit/ }), 'do not send')
  await user.click(screen.getByLabelText('更多操作 omit'))
  await user.click(screen.getByRole('button', { name: '不提供 omit' }))
  await user.click(screen.getByRole('button', { name: '选择文件 source' }))
  await user.click(await screen.findByRole('button', { name: 'docs/' }))
  await user.click(await screen.findByRole('button', { name: 'brief.txt' }))
  expect(screen.getByRole('textbox', { name: /文件输入 source/ })).toHaveValue('C:/docks/pi-work/docs/brief.txt')
  await user.click(screen.getByRole('button', { name: '仅校验' }))
  expect(await screen.findByRole('status')).toHaveTextContent('配置校验通过')
  await user.click(screen.getByRole('button', { name: '下一步' }))
  await user.click(await screen.findByRole('button', { name: '确认发起' }))
  await waitFor(() => expect(window.location.hash).toBe('#workflow/github-run'))
  expect(closed).toHaveBeenCalledOnce()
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
  rerender(<RunLaunchForm {...props} map={{ ...map, default_manager_task_id: 'pi-durable-manager', default_dock: 'test/default' }} />)
  expect(screen.queryByRole('region', { name: '流程参数' })).not.toBeInTheDocument()
  expect(manager).toHaveValue('pi-durable-manager')
  expect(dock).toHaveValue('test/default')

  await user.selectOptions(manager, 'pi-durable-manager-2')
  await user.selectOptions(dock, '')
  rerender(<RunLaunchForm {...props} />)
  rerender(<RunLaunchForm {...props} map={{ ...map, default_manager_task_id: 'pi-durable-manager', default_dock: 'test/override' }} />)
  expect(manager).toHaveValue('pi-durable-manager-2')
  expect(dock).toHaveValue('')
})

const defaultMap: WorkflowMap = {
  ...map, default_manager_task_id: 'pi-durable-manager', default_dock: 'test/work',
  inputs: {
    target: { variable: 'repository', mode: 'text', required: true },
    config: { variable: 'settings', mode: 'file', required: true },
    brief: { variable: 'document', mode: 'file', required: true },
    optional: { variable: 'notes', mode: 'text', required: false },
  },
  variables: [
    { id: 'repository', default: { text: '原始仓库' } },
    { id: 'settings', default: { path: 'config/main.json' } },
    { id: 'document', default: { path: 'docs/brief.md', dock_id: 'test/files' } },
    { id: 'notes' },
  ],
}

function renderDefaults(reply: (url: string, body: unknown) => Response) {
  vi.stubGlobal('fetch', vi.fn(async (request: RequestInfo | URL, init?: RequestInit) => {
    if (String(request) === '/api/tasks') return response({ tasks, options })
    if (String(request) === '/api/docks') return response({ docks: [
      { id: 'test/work', path: 'C:/work' }, { id: 'test/files', path: 'E:\\files' }, { id: 'test/other', path: 'D:/other/' },
    ] })
    return reply(String(request), JSON.parse(String(init?.body)))
  }))
  render(<RunLaunchForm file="example.json" map={defaultMap} active onClose={vi.fn()} onNode={vi.fn()} onBot={vi.fn()}
    onTask={vi.fn()} onDocks={vi.fn()} onConsoleLaunched={vi.fn()} />)
}

it('uses Map defaults without replacing server bindings, and reviews the server plan in the same dialog', async () => {
  const user = userEvent.setup()
  const plan = { map: 'example.json', mapTitle: '仓库探索', manager: '服务器管理者', managerTaskId: 'pi-durable-manager',
    dockId: 'test/other', cwd: 'D:/other/', businessInput: '服务器核准内容', parameters: { optional: '预览中的备注' }, materials: [] }
  const reply = vi.fn(() => response({ previewId: 'p', title: '仓库探索 · a7f3c2', message: JSON.stringify(plan), expiresAt: null }))
  renderDefaults(reply)
  const dialog = screen.getByRole('dialog', { name: '发起 Map · 仓库探索' })
  const dock = screen.getByRole('combobox', { name: '管理者 Dock' })
  await waitFor(() => expect(dock).toBeEnabled())
  expect(screen.getByRole('textbox', { name: '文本输入 target' })).toHaveValue('原始仓库')
  const config = screen.getByRole('textbox', { name: '文件输入 config' })
  expect(config).toHaveValue('C:/work/config/main.json')
  await user.selectOptions(dock, 'test/other')
  expect(config).toHaveValue('D:/other/config/main.json')
  expect(screen.getByRole('textbox', { name: '文件输入 brief' })).toHaveValue('E:\\files\\docs\\brief.md')
  await user.type(screen.getByRole('textbox', { name: '本次要求' }), '本地要求')
  await user.type(screen.getByRole('textbox', { name: '文本输入 optional' }), '本地备注')
  await user.click(screen.getByRole('button', { name: '下一步' }))
  expect(await screen.findByText('服务器管理者')).toBeVisible()
  expect(screen.getByRole('heading', { name: '确认发起 · 仓库探索 · a7f3c2' })).toBeVisible()
  expect(screen.getByRole('dialog')).toBe(dialog)
  expect(screen.getByText('服务器核准内容')).toBeVisible()
  expect(screen.getByText('预览中的备注')).toBeVisible()
  expect(screen.getByText('D:/other/config/main.json')).toBeVisible()
  expect(reply).toHaveBeenCalledWith('/api/scheduler/maps/example.json/launch-preview', {
    managerTaskId: 'pi-durable-manager', dock: 'test/other', userInput: '本地要求', parameters: { optional: '本地备注' },
  })
  await user.click(screen.getByText('查看原始配置'))
  expect(screen.getByLabelText('完整操作预览')).toHaveTextContent(JSON.stringify(plan))
  await user.click(screen.getByRole('button', { name: '返回修改' }))
  expect(screen.getByRole('dialog')).toBe(dialog)
  expect(screen.getByRole('combobox', { name: '管理者 Dock' })).toHaveValue('test/other')
  expect(screen.getByRole('textbox', { name: '本次要求' })).toHaveValue('本地要求')
  expect(screen.getByRole('textbox', { name: '文本输入 optional' })).toHaveValue('本地备注')
  expect(reply).toHaveBeenCalledOnce()
})

it('blocks blank required values after clearing defaults, lists every missing field and focuses the first', async () => {
  const user = userEvent.setup()
  const reply = vi.fn(() => response({ valid: true }))
  renderDefaults(reply)
  const target = screen.getByRole('textbox', { name: '文本输入 target' })
  const config = screen.getByRole('textbox', { name: '文件输入 config' })
  await waitFor(() => expect(screen.getByRole('button', { name: '下一步' })).toBeEnabled())
  await user.clear(target)
  await user.type(target, ' {Enter} ')
  await user.clear(config)
  for (const name of ['仅校验', '下一步']) {
    await user.click(screen.getByRole('button', { name }))
    expect(target).toHaveFocus()
    expect(target).toBeInvalid()
    expect(config).toBeInvalid()
    const problems = within(screen.getByRole('alert'))
    expect(problems.getByText(/target/)).toBeVisible()
    await user.click(problems.getByText(/config/))
    expect(config).toHaveFocus()
  }
  expect(reply).not.toHaveBeenCalled()
  await user.clear(target)
  await user.type(target, '正文')
  await user.type(config, 'D:/custom.json')
  await user.click(screen.getByRole('button', { name: '仅校验' }))
  expect(await screen.findByRole('status')).toHaveTextContent('配置校验通过')
  expect(reply).toHaveBeenCalledWith('/api/scheduler/maps/example.json/preflight', {
    managerTaskId: 'pi-durable-manager', dock: 'test/work', userInput: '', parameters: { target: '正文' },
    fileInputs: [{ id: 'config', path: 'D:/custom.json' }],
  })
})

it('locates a rejected default file by its variable even when the public name differs', async () => {
  const user = userEvent.setup()
  renderDefaults(() => Response.json({ code: 'run-preflight-rejected', message: '预检失败', issues: [
    { code: 'file-unreadable', target: 'file', variableId: 'document', message: '默认文件不可读' },
  ] }, { status: 400 }))
  const next = screen.getByRole('button', { name: '下一步' })
  await waitFor(() => expect(next).toBeEnabled())
  await user.click(next)
  expect(await screen.findByRole('alert')).toHaveTextContent('默认文件不可读')
  expect(screen.getByRole('textbox', { name: '文件输入 brief' })).toHaveFocus()
  expect(screen.queryByRole('button', { name: '确认发起' })).not.toBeInTheDocument()
})

it('AH19 lists only pi-durable manager Tasks and sends the selected manager unchanged to preflight and launch', async () => {
  const user = userEvent.setup()
  const calls: { url: string; body: unknown }[] = []
  vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input)
    calls.push({ url, body: init?.body ? JSON.parse(String(init.body)) : null })
    if (url === '/api/tasks') return response({ tasks, options })
    if (url === '/api/docks') return response({ docks: [{ id: 'test/pi-work', path: 'C:/docks/pi-work' }] })
    if (url === '/api/scheduler/maps/mixed.json/preflight') return response({ valid: true })
    if (url === '/api/scheduler/maps/mixed.json/launch-preview') return response({ previewId: 'pi-preview', title: '确认 Map 发起', message: 'Pi 原始要求', expiresAt: null })
    if (url === '/api/workflow/launches/pi-preview/commit') return response({ kind: 'native', runId: 'pi-run' })
    throw new Error(`Unexpected request ${url}`)
  }))
  render(<RunLaunchForm onConsoleLaunched={vi.fn()} file="mixed.json" map={{ ...map,
    inputs: { brief: { variable: 'document', mode: 'file', required: true } },
    variables: [{ id: 'document', description: '业务委托及约束。' }],
    description: '# 输入材料\n\n请提供 **背景**。\n\n<script>window.unsafe = true</script>',
  }} active onClose={vi.fn()} onNode={vi.fn()} onBot={vi.fn()} onTask={vi.fn()} onDocks={vi.fn()} />)
  expect(screen.getByRole('heading', { name: '输入材料' })).toBeInTheDocument()
  expect(screen.getByText('背景').tagName).toBe('STRONG')
  expect(document.querySelector('script')).toBeNull()
  const brief = screen.getByRole('textbox', { name: '文件输入 brief', description: '业务委托及约束。' })
  expect(brief).toBeRequired()
  await user.type(brief, 'C:/docks/pi-work/brief.md')
  const manager = screen.getByRole('combobox', { name: '管理者 Task' })
  await waitFor(() => expect(manager).not.toBeDisabled())
  expect(within(manager).getAllByRole('option').map(option => option.textContent)).toEqual(['请选择管理者 Task', 'pi-durable manager', 'pi-durable manager 2'])
  await user.selectOptions(manager, 'pi-durable-manager')
  await user.selectOptions(screen.getByRole('combobox', { name: '管理者 Dock' }), 'test/pi-work')
  await user.type(screen.getByRole('textbox', { name: '本次要求' }), 'Pi 原始要求')
  await user.click(screen.getByRole('button', { name: '仅校验' }))
  expect(await screen.findByRole('status')).toHaveTextContent('配置校验通过')
  await user.click(screen.getByRole('button', { name: '下一步' }))
  await user.click(await screen.findByRole('button', { name: '确认发起' }))
  await waitFor(() => expect(window.location.hash).toBe('#workflow/pi-run'))
  expect(calls.filter(call => call.body !== null)).toEqual([
    { url: '/api/scheduler/maps/mixed.json/preflight', body: { managerTaskId: 'pi-durable-manager', dock: 'test/pi-work', userInput: 'Pi 原始要求', fileInputs: [{ id: 'brief', path: 'C:/docks/pi-work/brief.md' }] } },
    { url: '/api/scheduler/maps/mixed.json/launch-preview', body: { managerTaskId: 'pi-durable-manager', dock: 'test/pi-work', userInput: 'Pi 原始要求', fileInputs: [{ id: 'brief', path: 'C:/docks/pi-work/brief.md' }] } },
    { url: '/api/workflow/launches/pi-preview/commit', body: { approved: true } },
  ])
})
