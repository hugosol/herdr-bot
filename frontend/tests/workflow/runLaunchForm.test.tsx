import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import type { DelegationReview } from '../../src/agents/DelegationReview'
import type { WorkflowMap } from '../../src/controllers/schedulerController'
import type { Task } from '../../src/controllers/taskController'
import { RunLaunchForm } from '../../src/workflow/launch/RunLaunchForm'

const options = { harnesses: ['omp', 'pi', 'pi-durable'], models: ['default'], thinking: {}, skills: [], suites: [] }
const tasks: Task[] = (['omp', 'pi', 'pi-durable'] as const).flatMap(harness =>
  (['normal', 'manager', 'chief'] as const).map(taskType => ({
    id: `${harness}-${taskType}`, name: `${harness} ${taskType}`, harness, taskType,
    model: 'default', thinking: 'default', skill: null, prompt: '',
  }))).concat([{ id: 'pi-durable-manager-2', name: 'pi-durable manager 2', harness: 'pi-durable', taskType: 'manager',
    model: 'default', thinking: 'default', skill: null, prompt: '' }])
const docks = [{ id: 'test/work', path: 'C:/work' }, { id: 'test/files', path: 'E:\\files' }, { id: 'test/other', path: 'D:/other/' }]
const file = 'example.json'
const map: WorkflowMap = {
  title: '仓库探索', description: '', nodes: {}, default_manager_task_id: 'pi-durable-manager', default_dock: 'test/work',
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
const props = { file, active: true, onClose: vi.fn(), onNode: vi.fn(), onBot: vi.fn(), onTask: vi.fn(), onDocks: vi.fn(), onConsoleLaunched: vi.fn() }
const preview = `/api/scheduler/maps/${file}/launch-preview`
const commit = '/api/workflow/launches/owned-preview/commit'
const approved = { previewId: 'owned-preview', title: '确认 Map 发起', message: '参数预览', expiresAt: null }

function serve(current = map, rejected?: { code: string; message: string; issues: object[] }) {
  const calls: { url: string; body: unknown }[] = []
  vi.stubGlobal('fetch', async (request: RequestInfo | URL, init?: RequestInit) => {
    const url = String(request)
    if (url === '/api/tasks') return Response.json({ tasks, options })
    if (url === '/api/docks') return Response.json({ docks })
    if (url === `/api/scheduler/maps/${file}/inputs`) {
      const { variables, inputs, default_manager_task_id, default_dock } = current
      return Response.json({ variables, inputs, default_manager_task_id, default_dock, revision: { file, original: JSON.stringify(current) } })
    }
    if (url === '/api/docks/entries?dock=C%3A%2Fwork&path=') return Response.json({
      dock: 'C:/work', path: '', entries: [{ kind: 'directory', name: 'docs', path: 'docs' }],
    })
    if (url === '/api/docks/entries?dock=C%3A%2Fwork&path=docs') return Response.json({
      dock: 'C:/work', path: 'docs', entries: [{ kind: 'file', name: 'brief.txt', path: 'docs/brief.txt' }],
    })
    calls.push({ url, body: init?.body && JSON.parse(String(init.body)) })
    if (url === preview) return rejected ? Response.json(rejected, { status: 400 }) : Response.json(approved)
    if (url === commit) return Response.json({ kind: 'native', runId: 'github-run' })
    throw new Error(`Unexpected request ${url}`)
  })
  return calls
}

const textbox = (name: string) => screen.getByRole('textbox', { name })
const button = (name: string) => screen.getByRole('button', { name })
const dock = () => screen.getByRole('combobox', { name: '管理者 Dock' })
const manager = () => screen.getByRole('combobox', { name: '管理者 Task' })
const ready = () => waitFor(() => expect(button('确认发起')).toBeEnabled())

afterEach(() => { vi.unstubAllGlobals(); vi.clearAllMocks(); window.location.hash = '' })

it('submits text, explicit empty text and selected files once without supplying omitted inputs', async () => {
  const user = userEvent.setup()
  const definition: WorkflowMap = { ...map, variables: ['remote', 'folder', 'context', 'unused', 'brief'].map(id => ({ id })),
    inputs: {
      github_url: { variable: 'remote', mode: 'text', required: true },
      source: { variable: 'brief', mode: 'file', required: true },
      parent_directory: { variable: 'folder', mode: 'text', required: true },
      notes: { variable: 'context', mode: 'text', required: false },
      omit: { variable: 'unused', mode: 'text', required: false },
    } }
  const calls = serve(definition)
  render(<RunLaunchForm {...props} map={definition} />)
  await ready()
  const link = textbox('文本输入 github_url')
  const parent = textbox('文本输入 parent_directory')
  const parameters = within(screen.getByRole('region', { name: '流程参数' }))
  expect(parameters.getAllByRole('textbox').slice(0, 3)).toEqual([link, textbox('文件输入 source'), parent])
  await user.type(textbox('快捷标题'), '   ')
  expect(screen.getByText('仓库探索 · 自动分配短编号')).toBeVisible()
  await user.type(link, 'https://github.com/example/repo')
  await user.type(parent, 'D:/repos')
  await user.type(textbox('本次要求'), '  **梳理 CLI 入口**\n\n只读检查。  ')
  await user.click(screen.getByLabelText('更多操作 notes'))
  await user.click(button('提供空文本 notes'))
  expect(screen.getByRole('group', { name: '参数 notes' })).toHaveTextContent('空文本')
  await user.type(textbox('文本输入 omit'), 'do not send')
  await user.click(screen.getByLabelText('更多操作 omit'))
  await user.click(button('不提供 omit'))
  expect(screen.getByRole('group', { name: '参数 omit' })).toHaveTextContent('未提供')
  await user.click(button('选择文件 source'))
  await user.click(await screen.findByRole('button', { name: 'docs/' }))
  await user.click(await screen.findByRole('button', { name: 'brief.txt' }))
  expect(textbox('文件输入 source')).toHaveValue('C:/work/docs/brief.txt')
  await user.click(button('确认发起'))
  await waitFor(() => expect(window.location.hash).toBe('#workflow/github-run'))
  expect(props.onClose).toHaveBeenCalledOnce()
  expect(calls).toEqual([
    { url: preview, body: { expectedMapSource: JSON.stringify(definition), expectedManagerTask: tasks.find(task => task.id === 'pi-durable-manager'), managerTaskId: 'pi-durable-manager', dock: 'test/work',
      userInput: '  **梳理 CLI 入口**\n\n只读检查。  ', parameters: { github_url: 'https://github.com/example/repo', parent_directory: 'D:/repos', notes: '' },
      fileInputs: [{ id: 'source', path: 'C:/work/docs/brief.txt' }] } },
    { url: commit, body: { approved: true } },
  ])
})

it('previews a direct launch name and keeps the quick title across Task, Dock and option changes', async () => {
  const user = userEvent.setup()
  const current = { ...map, variables: [], inputs: {} }
  const calls = serve(current)
  render(<RunLaunchForm {...props} />)
  await ready()
  const title = textbox('快捷标题')
  expect(screen.getByText('仓库探索 · 自动分配短编号')).toBeVisible()
  await user.type(title, '  审查 CLI  ')
  expect(screen.getByText('仓库探索 · 审查 CLI')).toBeVisible()
  await user.keyboard('{Enter}')
  expect(title).not.toHaveFocus()
  expect(title).toHaveValue('审查 CLI')
  expect(calls).toEqual([])
  await user.selectOptions(manager(), 'pi-durable-manager-2')
  await user.selectOptions(dock(), 'test/other')
  await user.click(button('刷新选项'))
  await ready()
  expect(textbox('快捷标题')).toHaveValue('审查 CLI')
  expect(screen.getByText('仓库探索 · 审查 CLI')).toBeVisible()
  await user.click(button('确认发起'))
  await waitFor(() => expect(props.onClose).toHaveBeenCalledOnce())
  expect(calls).toEqual([{ url: preview, body: {
    expectedMapSource: JSON.stringify(current), expectedManagerTask: tasks.find(task => task.id === 'pi-durable-manager-2'),
    managerTaskId: 'pi-durable-manager-2', dock: 'test/other', userInput: '', quickTitle: '审查 CLI',
  } }, { url: commit, body: { approved: true } }])
})

it('fills loaded Map defaults without replacing selections or refilling cleared fields', async () => {
  const user = userEvent.setup()
  const current = { ...map, variables: [], inputs: {} }
  serve(current)
  const { rerender } = render(<RunLaunchForm {...props} />)
  await ready()
  expect(screen.queryByRole('region', { name: '流程参数' })).not.toBeInTheDocument()
  expect(manager()).toHaveValue('pi-durable-manager')
  expect(dock()).toHaveValue('test/work')
  await user.selectOptions(manager(), 'pi-durable-manager-2')
  await user.selectOptions(dock(), '')
  rerender(<RunLaunchForm {...props} active={false} />)
  current.default_dock = 'test/other'
  rerender(<RunLaunchForm {...props} />)
  await ready()
  expect(manager()).toHaveValue('pi-durable-manager-2')
  expect(dock()).toHaveValue('')
})

it('fixes displayed file defaults before changing manager Dock and restores an entry override separately from a Map default', async () => {
  const user = userEvent.setup()
  const calls = serve()
  render(<RunLaunchForm {...props} map={map} initialParameters={{ target: '指定仓库' }} />)
  await ready()
  const target = textbox('文本输入 target')
  expect(target).toHaveValue('指定仓库')
  const group = screen.getByRole('group', { name: '参数 target' })
  expect(group).toHaveTextContent('入口带入')
  await user.click(screen.getByLabelText('更多操作 target'))
  await user.click(button('使用默认值 target'))
  expect(target).toHaveValue('原始仓库')
  expect(group).toHaveTextContent('Map 默认值')
  expect(group).toHaveTextContent('已修改')
  await user.click(button('恢复原值 target'))
  expect(target).toHaveValue('指定仓库')
  await user.click(screen.getByLabelText('更多操作 target'))
  await user.click(button('使用默认值 target'))
  const config = textbox('文件输入 config')
  expect(config).toHaveValue('C:/work/config/main.json')
  await user.selectOptions(dock(), 'test/other')
  await user.click(button('刷新选项'))
  await ready()
  expect(config).toHaveValue('C:/work/config/main.json')
  expect(textbox('文件输入 brief')).toHaveValue('E:\\files\\docs\\brief.md')
  await user.type(textbox('本次要求'), '本地要求')
  await user.type(textbox('文本输入 optional'), '本地备注')
  await user.click(button('确认发起'))
  await waitFor(() => expect(props.onClose).toHaveBeenCalledOnce())
  expect(calls).toEqual([{ url: preview, body: {
    expectedMapSource: JSON.stringify(map), expectedManagerTask: tasks.find(task => task.id === 'pi-durable-manager'), managerTaskId: 'pi-durable-manager', dock: 'test/other', userInput: '本地要求',
    parameters: { optional: '本地备注' }, fileInputs: [
      { id: 'config', path: 'C:/work/config/main.json' }, { id: 'brief', path: 'E:\\files\\docs\\brief.md' },
    ],
  } }, { url: commit, body: { approved: true } }])
})

it('allows missing required public inputs but locates every invalid execution option and relative file', async () => {
  const user = userEvent.setup()
  const current = { ...map, variables: map.variables.map(({ id }) => ({ id })) }
  const calls = serve(current)
  render(<RunLaunchForm {...props} map={current} />)
  await ready()
  await user.selectOptions(manager(), '')
  await user.selectOptions(dock(), '')
  await user.type(textbox('文件输入 config'), 'relative.json')
  await user.click(button('确认发起'))
  expect(manager()).toHaveFocus()
  expect(manager()).toBeInvalid()
  expect(dock()).toBeInvalid()
  const problems = within(screen.getByRole('alert'))
  expect(problems.getByText(/管理者 Dock/)).toBeVisible()
  await user.click(problems.getByText(/config/))
  expect(textbox('文件输入 config')).toHaveFocus()
  expect(calls).toEqual([])
  await user.selectOptions(manager(), 'pi-durable-manager')
  await user.selectOptions(dock(), 'test/work')
  await user.clear(textbox('文件输入 config'))
  await user.type(textbox('文件输入 config'), 'D:/outside/custom.json')
  for (const id of ['target', 'brief']) expect(screen.getByRole('group', { name: `参数 ${id}` })).toHaveTextContent('未提供，管理者可稍后补交')
  await user.click(button('确认发起'))
  await waitFor(() => expect(props.onClose).toHaveBeenCalledOnce())
  expect(calls).toEqual([{ url: preview, body: {
    expectedMapSource: JSON.stringify(current), expectedManagerTask: tasks.find(task => task.id === 'pi-durable-manager'), managerTaskId: 'pi-durable-manager', dock: 'test/work', userInput: '',
    fileInputs: [{ id: 'config', path: 'D:/outside/custom.json' }],
  } }, { url: commit, body: { approved: true } }])
})

it('locates a rejected default file by variable and never commits the invalid configuration', async () => {
  const user = userEvent.setup()
  const calls = serve(map, { code: 'run-preflight-rejected', message: '预检失败', issues: [
    { code: 'file-unreadable', target: 'file', variableId: 'document', message: '默认文件不可读' },
  ] })
  render(<RunLaunchForm {...props} />)
  await ready()
  await user.click(button('确认发起'))
  expect(await screen.findByRole('alert')).toHaveTextContent('默认文件不可读')
  expect(textbox('文件输入 brief')).toHaveFocus()
  expect(calls.map(call => call.url)).toEqual([preview])
})

it('AH19 lists only pi-durable manager Tasks and submits the selected manager unchanged', async () => {
  const user = userEvent.setup()
  const current: WorkflowMap = { ...map,
    inputs: { brief: { variable: 'document', mode: 'file', required: true } },
    variables: [{ id: 'document', description: '业务委托及约束。' }],
    description: '# 输入材料\n\n请提供 **背景**。\n\n<script>window.unsafe = true</script>',
  }
  const calls = serve(current)
  render(<RunLaunchForm {...props} map={current} />)
  await ready()
  expect(screen.getByRole('heading', { name: '输入材料' })).toBeInTheDocument()
  expect(screen.getByText('背景').tagName).toBe('STRONG')
  expect(document.querySelector('script')).toBeNull()
  const brief = screen.getByRole('textbox', { name: '文件输入 brief', description: '业务委托及约束。' })
  await user.type(brief, 'C:/work/brief.md')
  expect(within(manager()).getAllByRole('option').map(option => option.textContent)).toEqual(['请选择管理者 Task', 'pi-durable manager', 'pi-durable manager 2'])
  await user.selectOptions(manager(), 'pi-durable-manager-2')
  await user.type(textbox('本次要求'), 'Pi 原始要求')
  await user.click(button('确认发起'))
  await waitFor(() => expect(window.location.hash).toBe('#workflow/github-run'))
  expect(calls).toEqual([
    { url: preview, body: { expectedMapSource: JSON.stringify(current), expectedManagerTask: tasks.find(task => task.id === 'pi-durable-manager-2'), managerTaskId: 'pi-durable-manager-2', dock: 'test/work',
      userInput: 'Pi 原始要求', fileInputs: [{ id: 'brief', path: 'C:/work/brief.md' }] } },
    { url: commit, body: { approved: true } },
  ])
})

it('keeps chief input edits in memory across dismissal and approves only the final selection', async () => {
  const user = userEvent.setup()
  const calls = serve()
  const review: DelegationReview<'map'> = {
    busy: false, error: null, onApprove: vi.fn(), onReject: vi.fn(), onDismiss: vi.fn(),
    delegation: { kind: 'map', botName: '仓库助手', botId: 'explore', mapName: map.title, mapFile: file,
      managerTaskId: 'pi-durable-manager-2', managerTaskName: 'pi-durable manager 2', managerSource: 'chief',
      dockId: 'test/other', dockSource: 'chief', cwd: 'D:/other/', userInput: '检查原文', parameters: { target: 'chief 的仓库' },
      materials: [{ id: 'brief', dockId: 'test/files', path: 'brief.md' }], files: [{ id: 'brief', dockId: 'test/files', path: 'E:/files/brief.md' }],
      inputs: [{ id: 'target', mode: 'text', required: true }, { id: 'brief', mode: 'file', required: true }], outputRule: [],
    },
  }
  const form = (active: boolean) => <RunLaunchForm file={file} review={review} active={active} onClose={review.onDismiss} />
  const { rerender } = render(form(true))
  await ready()
  expect(screen.queryByRole('textbox', { name: '快捷标题' })).not.toBeInTheDocument()
  expect(screen.queryByText('仓库探索 · 自动分配短编号')).not.toBeInTheDocument()
  expect(manager()).toHaveValue('pi-durable-manager-2')
  expect(dock()).toHaveValue('test/other')
  expect(textbox('文本输入 target')).toHaveValue('chief 的仓库')
  expect(textbox('文件输入 brief')).toHaveValue('E:/files/brief.md')
  await user.selectOptions(manager(), 'pi-durable-manager')
  await user.selectOptions(dock(), 'test/work')
  await user.clear(textbox('文本输入 target'))
  await user.type(textbox('本次要求'), '，添加摘要')
  fireEvent(screen.getByRole('dialog'), new Event('cancel', { cancelable: true }))
  expect(review.onDismiss).toHaveBeenCalledOnce()
  expect(review.onReject).not.toHaveBeenCalled()
  rerender(form(false))
  rerender(form(true))
  await ready()
  expect(textbox('文本输入 target')).toHaveValue('')
  expect(textbox('文件输入 config')).toHaveValue('D:/other/config/main.json')
  expect(textbox('本次要求')).toHaveValue('检查原文，添加摘要')
  await user.click(button('确认发起'))
  await waitFor(() => expect(review.onApprove).toHaveBeenCalledOnce())
  expect(vi.mocked(review.onApprove).mock.calls[0][0]).not.toHaveProperty('quickTitle')
  expect(review.onApprove).toHaveBeenCalledWith({ kind: 'map', mapFile: file, expectedMapSource: JSON.stringify(map), expectedManagerTask: tasks.find(task => task.id === 'pi-durable-manager'), managerTaskId: 'pi-durable-manager', dock: 'test/work', userInput: '检查原文，添加摘要', parameters: { target: '' },
    fileInputs: [{ id: 'config', path: 'D:/other/config/main.json' }, { id: 'brief', path: 'E:/files/brief.md' }] })
  expect(review.delegation.parameters).toEqual({ target: 'chief 的仓库' })
  expect(calls).toEqual([])
})
