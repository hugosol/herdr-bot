import { act, render, screen, within } from '@testing-library/react'
import userEvent, { type UserEvent } from '@testing-library/user-event'
import { afterEach, describe, expect, it, vi } from 'vitest'

import App from '../../src/app/App'
import { TasksPanel } from '../../src/tasks/TasksPanel'
import { pickLaunchOption } from '../support/agentLaunch'

/** 一个只提供客户端真正用到的成员的 JSON 答复。 */
function jsonResponse(status: number, body: unknown): Response {
  return {
    ok: status >= 200 && status < 300,
    status,
    json: async () => body,
  } as unknown as Response
}

type RecordedCall = { url: string; method: string; body: string | null }

/** 记录 Task 请求并按用例给定的答复返回。 */
function mockTaskFetch(
  reply: (url: string, method: string, body: string | null) => Promise<Response> | Response,
  loadDocks: () => Promise<Response> | Response = () => jsonResponse(200, { docks: [] }),
  loadBots: () => Promise<Response> | Response = () => jsonResponse(200, { bots: [] }),
) {
  const calls: RecordedCall[] = []
  const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input)
    const method = init?.method ?? 'GET'
    const body = typeof init?.body === 'string' ? init.body : null
    calls.push({ url, method, body })
    if (url === '/api/agents/console' && method === 'GET') return jsonResponse(200, { agents: [] })
    if (url === '/api/scheduler/bots') return loadBots()
    return url === '/api/docks' && method === 'GET' ? loadDocks() : reply(url, method, body)
  })
  vi.stubGlobal('fetch', fetchMock)
  return { calls, fetchMock }
}

/** 页面从后端读取的固定选项：与目标 harness 源码中的能力事实一致。 */
const OPTIONS = {
  harnesses: ['omp', 'pi'],
  models: ['default', 'gpt-6.1-sol', 'deepseek-flash'],
  thinking: {
    omp: {
      default: [],
      'gpt-6.1-sol': ['low', 'medium', 'high', 'xhigh', 'max'],
      'deepseek-flash': ['low', 'high', 'max'],
    },
    pi: {
      default: [],
      'gpt-6.1-sol': ['minimal', 'low', 'medium', 'high', 'xhigh', 'max'],
      'deepseek-flash': ['off', 'low', 'high', 'max'],
    },
  },
  skills: ['teach', 'code-review'],
}

const TASK = {
  id: 'tpl-review', name: '审查',
  harness: 'omp', taskType: 'normal', model: 'default', thinking: 'default', skill: null, prompt: '',
}
const SECOND_TASK = { ...TASK, id: 'tpl-release', name: '发布', defaultDock: 'test/beta' }
const REGISTERED_DOCKS = [
  { id: 'test/alpha', path: 'C:\\work\\alpha' },
  { id: 'test/beta', path: 'C:\\work\\beta' },
  { id: 'test/gamma', path: 'C:\\work\\gamma' },
]

it('Task 定义异常列出文件原因及重号的每个来源，不受搜索和视图切换影响', async () => {
  const user = userEvent.setup()
  const sources = [
    { name: '根定义', path: 'tasks.json', index: 0 },
    { name: '随包定义', path: 'bundle/tasks.json', index: 2 },
    { name: '同文件重号', path: 'bundle/tasks.json', index: 3 },
  ]
  const issues = [
    { code: 'tasks-corrupt', path: 'broken/tasks.json', message: '第 3 行无效' },
    { code: 'tasks-unreadable', path: 'locked/tasks.json', message: '拒绝访问' },
    { code: 'task-id-conflict', id: 'duplicate', sources },
  ]
  mockTaskFetch(() => jsonResponse(200, { tasks: [TASK], options: OPTIONS, issues }))
  render(<TasksPanel active editRequest={null} onEditRequestHandled={() => {}} />)
  const summary = await screen.findByText('Task 定义异常', { selector: 'summary' })
  const panel = within(summary.closest('details')!)
  expect(panel.queryByRole('button', { name: /重读|重新读取/ })).not.toBeInTheDocument()
  expect(panel.getByText('broken/tasks.json').closest('li')).toHaveTextContent(/文件损坏.*第 3 行无效/)
  expect(panel.getByText('locked/tasks.json').closest('li')).toHaveTextContent(/无法读取.*拒绝访问/)
  const conflict = within(panel.getByText('duplicate').closest('li')!)
  expect(conflict.getByText('Task ID 冲突')).toBeVisible()
  for (const source of sources) {
    expect(conflict.getByText(source.name).nextElementSibling).toHaveTextContent(`${source.path} · 第 ${source.index + 1} 项`)
  }

  await user.type(screen.getByRole('searchbox', { name: '搜索 Task' }), '无匹配')
  await user.click(screen.getByRole('button', { name: '切换到列表视图' }))
  expect(screen.getByText(/没有匹配的 Task/)).toBeVisible()
  expect(screen.getByText('拒绝访问')).toBeVisible()
  await user.click(summary)
  await user.click(screen.getByRole('button', { name: '切换到卡片视图' }))
  expect(screen.getByText('拒绝访问')).not.toBeVisible()
  await user.click(summary)
  expect(screen.getByText('拒绝访问')).toBeVisible()
})

it('没有可用 Task 时仍显示定义异常，重新进入后按最新列表移除或恢复提示', async () => {
  const failure = { code: 'tasks-corrupt', path: 'tasks.json', message: '格式无效' }
  let issues = [failure]
  mockTaskFetch(() => jsonResponse(200, { tasks: [], options: OPTIONS, issues }))
  const props = { active: true, editRequest: null, onEditRequestHandled: () => {} }
  const { rerender } = render(<TasksPanel {...props} />)
  expect(await screen.findByText('暂无可用的 Task。')).toBeVisible()
  await userEvent.setup().click(screen.getByText('Task 定义异常'))
  expect(screen.getByText('格式无效')).not.toBeVisible()

  issues = []
  rerender(<TasksPanel {...props} active={false} />)
  rerender(<TasksPanel {...props} />)
  expect(await screen.findByText('尚未保存任何 Task。')).toBeVisible()
  expect(screen.queryByText('Task 定义异常')).not.toBeInTheDocument()

  issues = [failure]
  rerender(<TasksPanel {...props} active={false} />)
  rerender(<TasksPanel {...props} />)
  expect(await screen.findByText('格式无效')).toBeVisible()
})

it('Task 可见性筛选与按钮一致，详情跳转取消筛选，重新进入恢复默认', async () => {
  const user = userEvent.setup()
  const tasks = [TASK, SECOND_TASK]
  mockTaskFetch(url => url === '/api/tasks'
    ? jsonResponse(200, { tasks, options: OPTIONS }) : jsonResponse(404, {}), undefined,
    () => jsonResponse(200, { bots: [{
      id: 'hidden', name: 'hidden', task_id: TASK.id, visible: false,
      when: '', description: '', input_rule: '', output_rule: '',
    }] }))
  const props = { active: true, editRequest: null, onEditRequestHandled: () => {} }
  const { rerender } = render(<TasksPanel {...props} />)
  const toggle = await screen.findByRole('button', { name: '仅显示 visible Task' })
  expect(toggle).toHaveAttribute('aria-pressed', 'true')
  await screen.findByRole('heading', { name: SECOND_TASK.name })
  expect(screen.queryByRole('heading', { name: TASK.name })).not.toBeInTheDocument()
  await user.click(toggle)
  const hidden = (await screen.findByRole('heading', { name: TASK.name })).closest('li')!
  expect(within(hidden).queryByTestId('task-launch-agent')).not.toBeInTheDocument()
  expect(within(hidden).getByTestId('task-edit')).toBeEnabled()
  expect(within(hidden).getByTestId('task-delete')).toBeEnabled()
  await user.click(toggle)
  await user.type(screen.getByRole('searchbox', { name: '搜索 Task' }), SECOND_TASK.name)
  rerender(<TasksPanel {...props} detailRequest={{ id: TASK.id }} />)
  await vi.waitFor(() => expect(toggle).toHaveAttribute('aria-pressed', 'false'))
  expect(screen.getByRole('searchbox', { name: '搜索 Task' })).toHaveValue('')
  await screen.findByRole('button', { name: '切换到卡片视图' })
  const target = (await screen.findByRole('heading', { name: TASK.name })).closest('li')!
  await vi.waitFor(() => expect(target.querySelector('details')).toHaveAttribute('open'))
  expect(within(target).queryByTestId('task-launch-agent')).not.toBeInTheDocument()
  rerender(<TasksPanel {...props} active={false} />)
  rerender(<TasksPanel {...props} />)
  await vi.waitFor(() => expect(toggle).toHaveAttribute('aria-pressed', 'true'))
  await screen.findByRole('heading', { name: SECOND_TASK.name })
  expect(screen.getByRole('button', { name: '切换到列表视图' })).toBeEnabled()
  expect(screen.queryByRole('heading', { name: TASK.name })).not.toBeInTheDocument()
})

it.each([
  { action: '编辑', dialog: '编辑 Task' },
  { action: '删除', dialog: '是否删除 Task「审查」？' },
  { action: 'group：审查（未分组）', dialog: '审查 · group' },
])('可发起 Agent 的 Task 卡片点击「$action」只打开管理弹窗', async ({ action, dialog }) => {
  const user = userEvent.setup()
  mockTaskFetch(() => jsonResponse(200, { tasks: [TASK], options: OPTIONS }))
  render(<TasksPanel active editRequest={null} onEditRequestHandled={() => {}} />)
  const card = (await screen.findByRole('button', { name: '发起 Agent：审查' })).closest('li')!
  await user.hover(card)
  await user.click(within(card).getByRole('button', { name: action }))
  expect(await screen.findByRole('dialog', { name: dialog })).toBeVisible()
  expect(screen.queryByTestId('agent-launch-dialog')).not.toBeInTheDocument()
})

it('manager 卡片不提供独立 Agent 入口，仍可管理并打开编辑器', async () => {
  const user = userEvent.setup()
  const manager = { ...TASK, id: 'manager', name: '流程管理', harness: 'pi-durable', taskType: 'manager' }
  const options = { ...OPTIONS, harnesses: [...OPTIONS.harnesses, 'pi-durable'],
    thinking: { ...OPTIONS.thinking, 'pi-durable': { default: [] } } }
  mockTaskFetch(() => jsonResponse(200, { tasks: [TASK, manager], options }))
  render(<TasksPanel active editRequest={null} onEditRequestHandled={() => {}} />)
  await screen.findByRole('button', { name: '发起 Agent：审查' })
  const card = screen.getByRole('heading', { name: manager.name }).closest('li')!
  await user.hover(card)
  const actions = within(card)
  expect(actions.queryByRole('button', { name: /发起 Agent/ })).not.toBeInTheDocument()
  expect(actions.getByRole('button', { name: /group：流程管理/ })).toBeEnabled()
  expect(actions.getByRole('button', { name: '删除' })).toBeEnabled()
  await user.click(actions.getByRole('button', { name: '编辑' }))
  const editor = within(await screen.findByRole('dialog', { name: '编辑 Task' }))
  expect(editor.getByTestId('task-type')).toHaveValue('manager')
})

it('只有未关联的普通 Task 能创建 Bot，关联冲突和管理角色不能发起创建', async () => {
  const user = userEvent.setup()
  const roles = ['manager', 'chief'].map(taskType => ({ ...TASK, id: taskType, name: taskType, taskType, harness: 'pi-durable' }))
  const options = { ...OPTIONS, harnesses: [...OPTIONS.harnesses, 'pi-durable'],
    thinking: { ...OPTIONS.thinking, 'pi-durable': { default: [] } } }
  const bots = ['one', 'two'].map(id => ({ id, name: id, task_id: SECOND_TASK.id, visible: true,
    when: '', description: '', input_rule: '', output_rule: '' }))
  mockTaskFetch(() => jsonResponse(200, { tasks: [TASK, SECOND_TASK, ...roles], options }), undefined, () => jsonResponse(200, { bots }))
  render(<TasksPanel active editRequest={null} onEditRequestHandled={() => {}} onNavigate={vi.fn()} />)
  await user.click(await screen.findByRole('button', { name: '切换到列表视图' }))
  expect(await screen.findByRole('button', { name: '关联冲突' })).toBeDisabled()
  const action = (name: string) => within(screen.getByRole('heading', { name }).closest('li')!).getByRole('button', { name: '无关联 Bot' })
  expect(action(TASK.name)).toBeEnabled()
  for (const role of roles) expect(action(role.name)).toBeDisabled()
})

it('从创建 Bot 窗口去管理 Task 后，另一条快捷发起不沿用之前的目标或要求', async () => {
  const user = userEvent.setup()
  const fields = ['target_type', 'target_ref']
  mockTaskFetch(url => {
    if (url === '/api/tasks') return jsonResponse(200, { tasks: [TASK, SECOND_TASK], options: OPTIONS })
    if (url === '/api/scheduler/maps') return jsonResponse(200, { files: ['create-bot-v2.json'] })
    const rules = {
      variables: fields.map(id => ({ id })),
      inputs: Object.fromEntries(fields.map(variable => [variable, { variable, mode: 'text', required: true }])),
    }
    const map = { title: '创建bot-V2', description: '', nodes: {}, ...rules }
    if (url === '/api/scheduler/maps/create-bot-v2.json') return jsonResponse(200, map)
    if (url === '/api/scheduler/maps/create-bot-v2.json/inputs') return jsonResponse(200, {
      ...rules, revision: { file: 'create-bot-v2.json', original: JSON.stringify(map) },
    })
    return jsonResponse(404, { message: '未知请求' })
  })
  render(<App />)
  await openTasks(user)
  await user.click(await screen.findByRole('button', { name: '切换到列表视图' }))
  async function launchFor(name: string) {
    const row = (await screen.findByRole('heading', { name })).closest('li')!
    await user.click(await within(row).findByRole('button', { name: '无关联 Bot' }))
    return within(await screen.findByRole('dialog', { name: '发起 Map · 创建bot-V2' }))
  }
  const first = await launchFor(TASK.name)
  expect(await first.findByLabelText('文本输入 target_ref')).toHaveValue(TASK.id)
  await user.type(first.getByLabelText('本次要求'), '只读审查')
  await user.click(await first.findByRole('button', { name: '管理 Task' }))
  const second = await launchFor(SECOND_TASK.name)
  expect(await second.findByLabelText('文本输入 target_ref')).toHaveValue(SECOND_TASK.id)
  expect(second.getByLabelText('本次要求')).toHaveValue('')
})

it('切换 Task 视图保留搜索、Harness、可见性和分组折叠状态', async () => {
  const user = userEvent.setup()
  const tasks = [{ ...TASK, group: '开发' }, SECOND_TASK, { ...TASK, id: 'pi-review', harness: 'pi', name: '代码审查' }]
  mockTaskFetch(() => jsonResponse(200, { tasks, options: OPTIONS }))
  render(<TasksPanel active editRequest={null} onEditRequestHandled={() => {}} />)
  await user.type(await screen.findByRole('searchbox', { name: '搜索 Task' }), '审查')
  await user.selectOptions(screen.getByRole('combobox', { name: 'Harness' }), 'omp')
  await user.click(screen.getByRole('button', { name: '仅显示 visible Task' }))
  await user.click(screen.getByText('组：开发', { selector: 'summary' }))

  for (const name of ['切换到列表视图', '切换到卡片视图']) {
    await user.click(screen.getByRole('button', { name }))
    expect(screen.getByRole('searchbox', { name: '搜索 Task' })).toHaveValue('审查')
    expect(screen.getByRole('combobox', { name: 'Harness' })).toHaveValue('omp')
    expect(screen.getByRole('button', { name: '仅显示 visible Task' })).toHaveAttribute('aria-pressed', 'false')
    expect(screen.getByText('显示 1 / 3 个 Task')).toBeVisible()
    expect(screen.getByText('组：开发', { selector: 'summary' }).closest('details')).not.toHaveAttribute('open')
  }
  await user.click(screen.getByText('组：开发', { selector: 'summary' }))
  expect(screen.getByRole('button', { name: '发起 Agent：审查' })).toBeEnabled()
})

it('组合搜索、Harness 和可见性后可用键盘清除空结果，且不开放隐藏 Task 的发起入口', async () => {
  const user = userEvent.setup()
  const review = { ...TASK, id: 'pi-review', harness: 'pi', name: '代码审查' }
  mockTaskFetch(() => jsonResponse(200, { tasks: [TASK, SECOND_TASK, review], options: OPTIONS }), undefined,
    () => jsonResponse(200, { bots: [{
      id: 'hidden', name: 'hidden', task_id: TASK.id, visible: false,
      when: '', description: '', input_rule: '', output_rule: '',
    }] }))
  render(<TasksPanel active editRequest={null} onEditRequestHandled={() => {}} />)
  await screen.findByRole('heading', { name: review.name })
  const query = screen.getByRole('searchbox', { name: '搜索 Task' })
  const harness = screen.getByRole('combobox', { name: 'Harness' })
  const toggle = screen.getByRole('button', { name: '仅显示 visible Task' })
  await user.type(query, TASK.name)
  expect(screen.getByText('显示 1 / 3 个 Task')).toBeVisible()
  await user.selectOptions(harness, 'omp')
  expect(screen.getByText('显示 0 / 3 个 Task')).toBeVisible()
  expect(screen.getByText(/没有匹配的 Task/)).toBeVisible()
  expect(screen.queryByTestId('task-empty')).not.toBeInTheDocument()
  await user.tab()
  expect(toggle).toHaveFocus()
  await user.tab()
  expect(screen.getByRole('button', { name: '清除筛选' })).toHaveFocus()
  await user.keyboard('{Enter}')
  expect(toggle).toHaveFocus()
  expect(toggle).toHaveAttribute('aria-pressed', 'false')
  expect(query).toHaveValue('')
  expect(harness).toHaveValue('all')
  expect(screen.getByText('显示 3 / 3 个 Task')).toBeVisible()
  expect(screen.queryByRole('button', { name: '清除筛选' })).not.toBeInTheDocument()
  const hidden = screen.getByRole('heading', { name: TASK.name }).closest('li')!
  expect(within(hidden).queryByTestId('task-launch-agent')).not.toBeInTheDocument()
})

it('改名和分组失败在原位提示，删除失败则在列表外提示并保留原 Task', async () => {
  const user = userEvent.setup()
  mockTaskFetch((_, method) => method === 'GET'
    ? jsonResponse(200, { tasks: [TASK], options: OPTIONS })
    : jsonResponse(500, { code: 'tasks-write-failed', message: '磁盘不可写' }))
  render(<TasksPanel active editRequest={null} onEditRequestHandled={() => {}} />)
  await user.click(await screen.findByRole('button', { name: '切换到列表视图' }))
  const row = within(await screen.findByTestId('task-item'))
  await user.click(row.getByRole('button', { name: '修改Task 名称' }))
  await user.keyboard('改名{Enter}')
  expect(await row.findByRole('alert')).toHaveTextContent('磁盘不可写')
  expect(screen.queryByTestId('task-feedback')).toBeNull()
  await user.click(row.getByRole('button', { name: /group：审查/ }))
  const group = within(screen.getByRole('dialog'))
  await user.type(group.getByLabelText('新组名'), '开发{Enter}')
  expect(await group.findByRole('alert')).toHaveTextContent('磁盘不可写')
  expect(screen.queryByTestId('task-feedback')).toBeNull()
  await user.click(group.getByRole('button', { name: '取消' }))
  await user.click(row.getByTestId('task-delete'))
  await user.click(screen.getByTestId('task-delete-confirm'))
  expect(await screen.findByTestId('task-feedback')).toHaveTextContent('磁盘不可写')
  expect(row.getByRole('heading')).toHaveTextContent(TASK.name)
})

it('编辑中的新组名只提交一次，等待回执时禁用操作，不推进 Task 步骤或覆盖草稿', async () => {
  const user = userEvent.setup()
  const { promise: pending, resolve: resolveGroup } = Promise.withResolvers<Response>()
  const { calls } = mockTaskFetch((url, method) => {
    if (method === 'PATCH') return pending
    return url === '/api/tasks' ? jsonResponse(200, { tasks: [TASK], options: OPTIONS }) : jsonResponse(404, {})
  })
  render(<TasksPanel active editRequest={null} onEditRequestHandled={() => {}} />)
  await user.click(await screen.findByTestId('task-edit'))
  const editor = within(await screen.findByRole('dialog', { name: '编辑 Task' }))
  await user.type(editor.getByTestId('task-name'), '草稿')
  await user.click(editor.getByRole('button', { name: /审查（未分组）/ }))
  const group = within(screen.getByRole('dialog', { name: /审查/ }))
  await user.type(group.getByLabelText('新组名'), '开发{Enter}')
  expect(group.getByRole('button', { name: '保存新组名' })).toBeDisabled()
  expect(group.getByRole('button', { name: '取消' })).toBeDisabled()
  expect(calls.filter(call => call.method !== 'GET')).toEqual([
    { method: 'PATCH', url: `/api/tasks/${TASK.id}/group`, body: JSON.stringify({ group: '开发' }) },
  ])
  await act(async () => resolveGroup(jsonResponse(200, { tasks: [{ ...TASK, group: '开发' }], options: OPTIONS })))
  expect(screen.queryByLabelText('新组名')).not.toBeInTheDocument()
  expect(editor.getByRole('button', { name: /审查（开发）/ })).toBeEnabled()
  expect(editor.getByTestId('task-feedback')).toHaveTextContent('已将「审查」移至「开发」')
  expect(editor.getByTestId('task-name')).toHaveValue('审查草稿')
  expect(editor.getByTestId('task-step')).toHaveTextContent('1 / 3')
})

it('Bot 关联未读到或读取失败时不显示发起按钮，仍可取消筛选管理 Task', async () => {
  const user = userEvent.setup()
  let settle!: (response: Response) => void
  const pending = new Promise<Response>(resolve => { settle = resolve })
  mockTaskFetch(url => url === '/api/tasks'
    ? jsonResponse(200, { tasks: [TASK], options: OPTIONS }) : jsonResponse(404, {}), undefined, () => pending)
  render(<TasksPanel active editRequest={null} onEditRequestHandled={() => {}} />)
  const toggle = await screen.findByRole('button', { name: '仅显示 visible Task' })
  expect(await screen.findByText('正在读取关联 Bot……')).toBeVisible()
  expect(screen.queryByTestId('task-launch-agent')).not.toBeInTheDocument()
  await user.click(toggle)
  expect(await screen.findByRole('heading', { name: TASK.name })).toBeVisible()
  expect(screen.getByTestId('task-edit')).toBeEnabled()
  expect(screen.queryByTestId('task-launch-agent')).not.toBeInTheDocument()
  await act(async () => settle(jsonResponse(503, { message: 'Bot 不可用' })))
  expect(await screen.findByTestId('task-bot-error')).toHaveTextContent('Bot 不可用')
  expect(screen.queryByTestId('task-launch-agent')).not.toBeInTheDocument()
})

async function openTasks(user: UserEvent) {
  await user.click(screen.getByTestId('tab-tasks'))
}

async function openTaskLaunch(
  user: UserEvent,
  preference: { defaultDock?: string | null },
  delayed?: 'tasks' | 'docks',
) {
  const tasks = [{ ...TASK, ...preference }, SECOND_TASK]
  const tasksReply = jsonResponse(200, { tasks, options: OPTIONS })
  const docksReply = jsonResponse(200, { docks: REGISTERED_DOCKS })
  let settle!: (response: Response) => void
  const pending = new Promise<Response>(resolve => { settle = resolve })
  let listLoaded = false
  const { calls } = mockTaskFetch((url, method, body) => {
    if (url === '/api/tasks' && method === 'GET') {
      if (listLoaded && delayed === 'tasks') return pending
      listLoaded = true
      return tasksReply
    }
    if (url === '/api/agents/preview' && method === 'POST') {
      const { dock, taskId } = JSON.parse(body!) as { dock: string; taskId: string }
      const task = tasks.find(entry => entry.id === taskId)!
      const dockName = dock.split('/').at(-1)
      return jsonResponse(200, {
        agentNo: 'a7f3c2', taskName: task.name, dockName,
        name: `[${task.name}] ${dockName} · a7f3c2`, dock, taskId, harness: task.harness,
      })
    }
    return jsonResponse(404, { code: 'unknown-endpoint', message: '未知请求' })
  }, () => delayed === 'docks' ? pending : docksReply)

  render(<App />)
  await openTasks(user)
  await user.click(await screen.findByRole('button', { name: `发起 Agent：${TASK.name}` }))
  const dialog = within(screen.getByTestId('agent-launch-dialog'))
  return { dialog, calls, release: () => settle(delayed === 'tasks' ? tasksReply : docksReply) }
}

async function saveTask(user: UserEvent, dialog: HTMLElement) {
  await user.click(within(dialog).getByTestId('task-next'))
  await user.click(within(dialog).getByTestId('task-next'))
  await user.click(within(dialog).getByTestId('save-task'))
}

afterEach(() => {
  vi.unstubAllGlobals()
})

describe('从 Task 卡片发起 Agent：默认 Dock', () => {
  it.each([
    { name: 'Task 先返回', delayed: 'docks', manual: false },
    { name: 'Dock 先返回', delayed: 'tasks', manual: false },
    { name: 'Task 未返回时手动选择 Dock', delayed: 'tasks', manual: true },
  ] as const)('$name 时初始化一次且尊重手动选择', async ({ delayed, manual }) => {
    const user = userEvent.setup()
    const { dialog, calls, release } = await openTaskLaunch(user, { defaultDock: 'test/alpha' }, delayed)
    const task = dialog.getByTestId('task')
    const dock = dialog.getByTestId('agent-dock')
    if (delayed === 'tasks') {
      expect(dock).toBeEnabled()
      expect(task).toBeDisabled()
    } else {
      expect(task).toBeEnabled()
      expect(task).toHaveValue(TASK.id)
      expect(dock).toBeDisabled()
    }
    expect(dock).toHaveValue('')
    if (manual) await pickLaunchOption(user, dock, 'test/gamma')
    expect(calls.some(call => call.url === '/api/agents/preview')).toBe(false)

    await act(async () => release())

    const expectedDock = manual ? 'test/gamma' : 'test/alpha'
    expect(task).toHaveValue(TASK.id)
    expect(dock).toHaveValue(expectedDock)
    expect(dialog.getByTestId('agent-launch-submit')).toBeEnabled()
    const preview = calls.find(call => call.url === '/api/agents/preview')
    expect(JSON.parse(preview?.body ?? 'null')).toEqual({ dock: expectedDock, taskId: TASK.id, harness: 'omp', suite: null })
  })

  it.each([
    { name: '省略', preference: {} },
    { name: '为空', preference: { defaultDock: null } },
    { name: '未登记', preference: { defaultDock: 'test/retired' } },
  ])('默认 Dock $name 时留空且不提示错误', async ({ preference }) => {
    const { dialog, calls } = await openTaskLaunch(userEvent.setup(), preference)
    const dock = dialog.getByTestId('agent-dock')
    expect(dialog.getByTestId('task')).toHaveValue(TASK.id)
    expect(dock).toBeEnabled()
    expect(dock).toHaveValue('')
    expect(dialog.queryByRole('alert')).toBeNull()
    expect(dialog.getByTestId('agent-launch-submit')).toBeDisabled()
    expect(calls.some(call => call.url === '/api/agents/preview')).toBe(false)
  })

  it('Dock 未返回时切换 Task 不会在返回后选中任何默认 Dock', async () => {
    const user = userEvent.setup()
    const { dialog, calls, release } = await openTaskLaunch(user, { defaultDock: 'test/alpha' }, 'docks')
    const task = dialog.getByTestId('task')
    const dock = dialog.getByTestId('agent-dock')
    expect(dock).toBeDisabled()
    await pickLaunchOption(user, task, SECOND_TASK.id)

    await act(async () => release())

    expect(task).toHaveValue(SECOND_TASK.id)
    expect(dock).toBeEnabled()
    expect(dock).toHaveValue('')
    expect(calls.some(call => call.url === '/api/agents/preview')).toBe(false)
  })

  it('手动覆盖或清空后切换 Task 不会重选默认 Dock', async () => {
    const user = userEvent.setup()
    const { dialog, release } = await openTaskLaunch(user, { defaultDock: 'test/alpha' }, 'docks')
    const dock = dialog.getByTestId('agent-dock')
    const task = dialog.getByTestId('task')
    await act(async () => release())
    expect(dock).toHaveValue('test/alpha')

    await pickLaunchOption(user, dock, 'test/gamma')
    await pickLaunchOption(user, task, SECOND_TASK.id)
    expect(task).toHaveValue(SECOND_TASK.id)
    expect(dock).toHaveValue('test/gamma')

    await pickLaunchOption(user, dock, '')
    await pickLaunchOption(user, task, TASK.id)
    expect(task).toHaveValue(TASK.id)
    expect(dock).toHaveValue('')
    expect(dialog.getByTestId('agent-launch-submit')).toBeDisabled()
  })
})

describe('Task tab：读取与展示', () => {
  it('切换步骤并更改背面样式时保留不可用的正面样式', async () => {
    const user = userEvent.setup()
    const original = { ...TASK, cardStyle: { front: 'future/aurora' } }
    const { calls } = mockTaskFetch((url, method, body) => {
      if (url === '/api/tasks' && method === 'GET') return jsonResponse(200, { tasks: [original], options: OPTIONS })
      if (url === `/api/tasks/${TASK.id}` && method === 'PUT') {
        return jsonResponse(200, { tasks: [{ id: TASK.id, ...JSON.parse(body!) }], options: OPTIONS })
      }
      return jsonResponse(404, { code: 'unknown-endpoint', message: '未知请求' })
    })
    render(<TasksPanel active editRequest={null} onEditRequestHandled={() => {}} />)
    await user.click(await screen.findByTestId('task-edit'))
    const dialog = await screen.findByRole('dialog', { name: '编辑 Task' })
    const editor = within(dialog)
    const front = editor.getByRole('combobox', { name: '正面样式' })
    const back = editor.getByRole('combobox', { name: '背面样式' })
    expect(front).toHaveDisplayValue('future/aurora（不可用）')
    expect(back).toHaveDisplayValue('浮光')
    await user.selectOptions(back, '星空')
    expect(editor.getByText('背面预览')).toBeVisible()
    await user.click(front)
    expect(editor.getByText('正面预览')).toBeVisible()
    await user.click(editor.getByRole('button', { name: '下一步' }))
    await user.click(editor.getByRole('button', { name: '上一步' }))
    expect(editor.getByRole('combobox', { name: '背面样式' })).toHaveDisplayValue('星空')
    expect(editor.getByRole('combobox', { name: '正面样式' })).toHaveValue('future/aurora')
    await saveTask(user, dialog)
    expect(JSON.parse(calls.find(call => call.method === 'PUT')!.body!).cardStyle).toEqual({
      front: 'future/aurora', back: 'starfield',
    })
  })

  it('编辑其他字段时保留未登记的默认 Dock', async () => {
    const user = userEvent.setup()
    const original = { ...TASK, defaultDock: 'test/retired' }
    const { calls } = mockTaskFetch((url, method, body) => {
      if (url === '/api/tasks' && method === 'GET') return jsonResponse(200, { tasks: [original], options: OPTIONS })
      if (url === `/api/tasks/${TASK.id}` && method === 'PUT') {
        return jsonResponse(200, { tasks: [{ id: TASK.id, ...JSON.parse(body!) }], options: OPTIONS })
      }
      return jsonResponse(404, { code: 'unknown-endpoint', message: '未知请求' })
    }, () => jsonResponse(200, { docks: REGISTERED_DOCKS }))

    render(<App />)
    await openTasks(user)
    await user.click(await screen.findByTestId('task-edit'))
    const dialog = screen.getByTestId('task-dialog')
    const select = within(dialog).getByRole('combobox', { name: '默认 Dock' })
    await within(select).findByRole('option', { name: /test\/alpha/ })
    expect(select).toHaveValue('test/retired')
    await user.type(within(dialog).getByTestId('task-name'), '（修订）')
    await saveTask(user, dialog)

    expect(await screen.findByTestId('task-feedback')).toHaveAttribute('data-kind', 'success')
    expect(JSON.parse(calls.find(call => call.method === 'PUT')?.body ?? 'null')).toMatchObject({
      name: '审查（修订）', defaultDock: 'test/retired',
    })
  })
  it('默认显示 Task 卡片，切换列表可查看共享字段，离开再返回仍显示列表', async () => {
    const user = userEvent.setup()
    const literal = { id: 'tpl-literal-1',
    name: '发布检查',
    harness: 'pi',
    taskType: 'normal',
    model: 'deepseek-flash',
    thinking: 'max',
    skill: 'code-review', prompt: '第一行：检查登录\n第二行：保留 "引号" 与反斜杠 \\' }
    mockTaskFetch((url, method) => {
      if (url === '/api/tasks' && method === 'GET') {
        return jsonResponse(200, { tasks: [literal], options: OPTIONS })
      }
      if (url === '/api/docks/overview?offset=0' && method === 'GET') {
        return jsonResponse(200, {
          docks: REGISTERED_DOCKS.map(({ path }) => ({ path, repository: false, conflict: false })),
        })
      }
      return jsonResponse(404, { code: 'unknown-endpoint', message: '未知请求' })
    }, () => jsonResponse(200, { docks: REGISTERED_DOCKS }))

    render(<App />)

    await openTasks(user)
    const card = await screen.findByTestId('task-item')
    expect(within(card).getByRole('heading', { name: literal.name })).toBeVisible()
    expect(card).toHaveAttribute('title', literal.name)
    expect(within(card).getByRole('button', { name: '发起 Agent：发布检查' })).toBeEnabled()
    expect(card).not.toHaveTextContent('第一行：检查登录')
    expect(within(card).queryByText('查看配置与提示词')).not.toBeInTheDocument()
    expect(within(card).queryByTestId('task-linked-bot')).not.toBeInTheDocument()
    await user.hover(card)
    expect(card).toHaveTextContent('deepseek-flash')
    expect(card).toHaveTextContent('max')

    await user.click(screen.getByRole('button', { name: '切换到列表视图' }))
    const list = await screen.findByTestId('task-list')
    const row = within(list).getByTestId('task-item')
    expect(row).toHaveTextContent('发布检查')
    expect(row).toHaveTextContent('pi')
    expect(row).toHaveTextContent('deepseek-flash')
    expect(row).toHaveTextContent('max')
    expect(row).toHaveTextContent('/code-review')
    // prompt 按字面呈现（多行内容不丢失）。
    expect(row.textContent).toContain('第一行：检查登录')
    expect(row.textContent).toContain('第二行：保留 "引号" 与反斜杠 \\')

    // 既有 tab 仍可操作。
    await user.click(screen.getByTestId('server-button'))
    expect(screen.getByTestId('server-page')).toBeVisible()
    expect(screen.getByTestId('start-button')).toBeEnabled()
    await user.click(screen.getByTestId('server-back'))
    await user.click(screen.getByTestId('tab-files'))
    expect(screen.getByTestId('panel-files')).toBeVisible()
    expect(await screen.findByTestId('dock-list')).toBeVisible()
    await openTasks(user)
    expect(await screen.findByRole('button', { name: '切换到卡片视图' })).toBeEnabled()
    expect(await screen.findByText('查看配置与提示词')).toBeVisible()
  })

  it('按 harness/model 能力限制 thinking，并在切换时保留或重置', async () => {
    const user = userEvent.setup()
    mockTaskFetch((url, method) => {
      if (url === '/api/tasks' && method === 'GET') {
        return jsonResponse(200, { tasks: [], options: OPTIONS })
      }
      return jsonResponse(404, { code: 'unknown-endpoint', message: '未知请求' })
    })

    render(<App />)
    await openTasks(user)
    await screen.findByTestId('task-empty')
    await user.click(screen.getByTestId('task-create-open'))
    const dialog = screen.getByTestId('task-dialog')
    const harness = within(dialog).getByTestId('task-harness') as HTMLSelectElement
    const model = within(dialog).getByTestId('task-model') as HTMLSelectElement
    const thinking = within(dialog).getByTestId('task-thinking') as HTMLSelectElement
    const skill = within(dialog).getByTestId('task-skill') as HTMLSelectElement
    const optionValues = (select: HTMLSelectElement) =>
      Array.from(select.options).map((option) => option.value)

    // 固定选项：harness、model、Skill 都只有已确认值，Skill 仍保留“无”。
    expect(optionValues(harness)).toEqual(['omp', 'pi'])
    expect(optionValues(model)).toEqual(['default', 'gpt-6.1-sol', 'deepseek-flash'])
    expect(optionValues(skill)).toEqual(['', 'teach', 'code-review'])
    expect(Array.from(skill.options).map((option) => option.textContent)).toEqual([
      '无',
      '/teach',
      '/code-review',
    ])

    // model 默认时 thinking 只能沿用默认值；选中项文本必须与控件当前值一致。
    expect(optionValues(thinking)).toEqual(['default'])
    expect(harness.selectedOptions[0].textContent).toBe('omp')
    expect(model.selectedOptions[0].textContent).toBe('沿用 Harness 默认值')
    expect(thinking.selectedOptions[0].textContent).toBe('沿用 Harness 默认值')
    expect(skill.selectedOptions[0].textContent).toBe('无')

    await user.selectOptions(model, 'gpt-6.1-sol')
    expect(optionValues(thinking)).toEqual([
      'default',
      'low',
      'medium',
      'high',
      'xhigh',
      'max',
    ])
    await user.selectOptions(thinking, 'high')

    // 更换 model：仍适用的 thinking 保留。
    await user.selectOptions(model, 'deepseek-flash')
    expect(optionValues(thinking)).toEqual(['default', 'low', 'high', 'max'])
    expect(thinking.value).toBe('high')
    expect(screen.queryByTestId('thinking-notice')).toBeNull()

    await user.selectOptions(thinking, 'max')
    await user.selectOptions(model, 'gpt-6.1-sol')
    expect(thinking.value).toBe('max')

    // 更换为不适用的 model：重置为默认并提示。
    await user.selectOptions(thinking, 'xhigh')
    await user.selectOptions(model, 'deepseek-flash')
    expect(thinking.value).toBe('default')
    expect(screen.getByTestId('thinking-notice')).toHaveTextContent(
      '当前思考级别「xhigh」不适用于 omp / deepseek-flash，已重置为「沿用 Harness 默认值」。',
    )

    // 更换 harness：model 与 thinking 都重置，提示清除。
    await user.selectOptions(model, 'gpt-6.1-sol')
    await user.selectOptions(thinking, 'medium')
    await user.selectOptions(skill, 'teach')
    await user.selectOptions(harness, 'pi')
    expect(model.value).toBe('default')
    expect(thinking.value).toBe('default')
    expect(skill).toHaveValue('teach')
    expect(optionValues(thinking)).toEqual(['default'])
    expect(screen.queryByTestId('thinking-notice')).toBeNull()

    // Pi 的能力表与 OMP 不同：gpt-6.1-sol 不支持 off 但支持 xhigh / max。
    await user.selectOptions(model, 'gpt-6.1-sol')
    expect(optionValues(thinking)).toEqual([
      'default',
      'minimal',
      'low',
      'medium',
      'high',
      'xhigh',
      'max',
    ])
    await user.selectOptions(model, 'deepseek-flash')
    expect(optionValues(thinking)).toEqual(['default', 'off', 'low', 'high', 'max'])

    // 从显式模型改回默认模型：thinking 必须重置并提示。
    await user.selectOptions(thinking, 'max')
    await user.selectOptions(model, 'default')
    expect(thinking.value).toBe('default')
    expect(optionValues(thinking)).toEqual(['default'])
    expect(screen.getByTestId('thinking-notice')).toHaveTextContent(
      '当前思考级别「max」不适用于 pi / default，已重置为「沿用 Harness 默认值」。',
    )
  })

  it.each(['omp', 'pi'] as const)('%s 的 chief 与 manager 类型已退役且不可选', async (harness) => {
    const user = userEvent.setup()
    const suite = harness === 'omp'
      ? { id: 'role-omp', name: '角色工具', harness: 'omp', skills: [], extensions: [] }
      : { id: 'role-pi', name: '角色工具', harness: 'pi', skills: [], extensions: [], prompts: [], codemode: 'on' }
    const original = { id: 'role-task', name: '角色编辑', harness,
      taskType: 'normal', model: 'deepseek-flash', thinking: 'high', skill: null, prompt: '', suite: suite.id }
    const options = { ...OPTIONS, suites: [suite] }
    const { calls } = mockTaskFetch((url, method) => {
      if (url === '/api/tasks' && method === 'GET') return jsonResponse(200, { tasks: [original], options })
      if (url === '/api/tasks/role-task' && method === 'PUT') return jsonResponse(200, { tasks: [original], options })
      return jsonResponse(404, { code: 'unknown-endpoint', message: '未知请求' })
    })
    render(<App />)
    await openTasks(user)
    await user.click(await screen.findByTestId('task-edit'))
    const dialog = screen.getByTestId('task-dialog')
    const type = within(dialog).getByTestId('task-type')
    expect(within(type).getByRole('option', { name: '流程管理者（manager）' })).toBeDisabled()
    expect(within(type).getByRole('option', { name: '需求分流者（chief）' })).toBeDisabled()
    expect(within(type).getByRole('option', { name: '普通（normal）' })).toBeEnabled()
    await user.click(within(dialog).getByTestId('task-next'))
    expect(within(dialog).getByTestId('task-suite')).toHaveValue(suite.id)
    await user.click(within(dialog).getByTestId('task-back'))
    await saveTask(user, dialog)
    expect(JSON.parse(calls.find(call => call.method === 'PUT')!.body!)).toMatchObject({ taskType: 'normal', harness })
  })

  it('console:launch disables Suite, extensions and Skill without silently dropping prior selections', async () => {
    // S1 / P8: changing the harness while editing a valid Pi Task must not erase its choices to make the save pass.
    const user = userEvent.setup()
    const suite = { id: 'pi-tools', name: '场景工具', harness: 'pi', skills: [], extensions: [], prompts: [], codemode: 'on' }
    const options = { ...OPTIONS, harnesses: ['omp', 'pi', 'pi-durable'], suites: [suite],
      thinking: { ...OPTIONS.thinking, 'pi-durable': { 'gpt-6.1-sol': ['high'] } } }
    const { calls } = mockTaskFetch(() => jsonResponse(200, {
      tasks: [{ ...TASK, harness: 'pi', skill: 'teach', suite: suite.id }], options,
    }))
    render(<App />)
    await openTasks(user)
    await user.click(await screen.findByTestId('task-edit'))
    const dialog = screen.getByTestId('task-dialog')
    await user.selectOptions(within(dialog).getByTestId('task-harness'), 'pi-durable')
    expect(within(dialog).getByTestId('task-skill')).toBeDisabled()
    expect(within(dialog).getByTestId('task-skill')).toHaveValue('teach')
    await user.click(within(dialog).getByTestId('task-next'))
    expect(within(dialog).getByTestId('task-suite')).toBeDisabled()
    expect(within(dialog).getByTestId('task-suite')).toHaveValue('pi-tools')
    expect(within(dialog).getByText('pi-durable 不支持扩展选择。')).toBeVisible()
    expect(within(dialog).queryByRole('checkbox')).not.toBeInTheDocument()
    await user.click(within(dialog).getByTestId('task-next'))
    expect(within(dialog).getByTestId('save-task')).toBeDisabled()
    expect(calls.some(call => call.method === 'PUT')).toBe(false)
  })

  it('新增 Task 时保存选项与多行 prompt 原文', async () => {
    const user = userEvent.setup()
    const prompt = '第一行\n第二行：保留 "引号" 与反斜杠 \\'
    const saved = { id: 'tpl-created',
    name: '审查',
    harness: 'pi',
    taskType: 'normal',
    model: 'deepseek-flash',
    thinking: 'max',
    skill: 'code-review', prompt }
    const { calls } = mockTaskFetch((url, method) => {
      if (url === '/api/tasks' && method === 'GET') {
        return jsonResponse(200, { tasks: [], options: OPTIONS })
      }
      if (url === '/api/tasks' && method === 'POST') {
        return jsonResponse(200, { tasks: [saved], options: OPTIONS })
      }
      return jsonResponse(404, { code: 'unknown-endpoint', message: '未知请求' })
    })

    render(<App />)
    await openTasks(user)
    await screen.findByTestId('task-empty')
    await user.click(screen.getByTestId('task-create-open'))

    const dialog = screen.getByTestId('task-dialog')
    await user.type(within(dialog).getByTestId('task-name'), '审查')
    await user.selectOptions(within(dialog).getByTestId('task-harness'), 'pi')
    await user.selectOptions(within(dialog).getByTestId('task-model'), 'deepseek-flash')
    await user.selectOptions(within(dialog).getByTestId('task-thinking'), 'max')
    await user.selectOptions(within(dialog).getByTestId('task-skill'), 'code-review')
    await user.type(within(dialog).getByTestId('task-prompt'), prompt)
    await saveTask(user, dialog)

    await screen.findByTestId('task-list')
    expect(screen.queryByTestId('task-dialog')).toBeNull()
    const post = calls.find((call) => call.method === 'POST')
    expect(post?.url).toBe('/api/tasks')
    expect(post?.body).not.toBeNull()
    expect(JSON.parse(post?.body ?? 'null')).toEqual({ name: '审查',
    harness: 'pi',
    taskType: 'normal',
    model: 'deepseek-flash',
    thinking: 'max',
    skill: 'code-review', prompt, suite: null, defaultDock: null })
    await user.click(screen.getByRole('button', { name: '切换到列表视图' }))
    const row = screen.getByTestId('task-item')
    expect(row).toHaveTextContent('审查')
    expect(row).toHaveTextContent('deepseek-flash')
    expect(row).toHaveTextContent('/code-review')
    expect(screen.getByTestId('task-feedback')).toHaveTextContent('已创建 Task：审查')
  })

  it('编辑 Task，只有后端确认后才更新列表', async () => {
    const user = userEvent.setup()
    const first = { id: 'tpl-a',
    name: '旧名字',
    harness: 'omp',
    taskType: 'normal',
    model: 'default',
    thinking: 'default',
    skill: null, prompt: '旧 prompt' }
    const second = { id: 'tpl-b',
    name: '待删除',
    harness: 'pi',
    taskType: 'normal',
    model: 'gpt-6.1-sol',
    thinking: 'off',
    skill: 'teach', prompt: '' }
    const edited = { ...first,
    name: '新名字',
    harness: 'pi',
    taskType: 'normal',
    model: 'gpt-6.1-sol',
    thinking: 'medium',
    skill: 'code-review', prompt: '第一行\n第二行' }
    const { calls } = mockTaskFetch((url, method) => {
      if (url === '/api/tasks' && method === 'GET') {
        return jsonResponse(200, { tasks: [first, second], options: OPTIONS })
      }
      if (url === '/api/tasks/tpl-a' && method === 'PUT') {
        return jsonResponse(200, { tasks: [edited, second], options: OPTIONS })
      }
      return jsonResponse(404, { code: 'unknown-endpoint', message: '未知请求' })
    })

    render(<App />)
    await openTasks(user)
    await user.click(await screen.findByRole('button', { name: '切换到列表视图' }))
    const list = await screen.findByTestId('task-list')
    const rows = within(list).getAllByTestId('task-item')
    expect(rows.map((row) => row.getAttribute('data-task-id'))).toEqual(['tpl-a', 'tpl-b'])

    // 编辑：表单带回全部已保存值。
    await user.click(within(rows[0]).getByTestId('task-edit'))
    const dialog = screen.getByTestId('task-dialog')
    expect((within(dialog).getByTestId('task-name') as HTMLInputElement).value).toBe('旧名字')
    expect((within(dialog).getByTestId('task-prompt') as HTMLTextAreaElement).value).toBe(
      '旧 prompt',
    )
    await user.clear(within(dialog).getByTestId('task-name'))
    await user.type(within(dialog).getByTestId('task-name'), '新名字')
    await user.selectOptions(within(dialog).getByTestId('task-harness'), 'pi')
    await user.selectOptions(within(dialog).getByTestId('task-model'), 'gpt-6.1-sol')
    await user.selectOptions(within(dialog).getByTestId('task-thinking'), 'medium')
    await user.selectOptions(within(dialog).getByTestId('task-skill'), 'code-review')
    await user.clear(within(dialog).getByTestId('task-prompt'))
    await user.type(within(dialog).getByTestId('task-prompt'), '第一行\n第二行')
    await saveTask(user, dialog)

    await screen.findByTestId('task-list')
    const put = calls.find((call) => call.method === 'PUT')
    expect(put?.url).toBe('/api/tasks/tpl-a')
    expect(JSON.parse(put?.body ?? 'null')).toEqual({ name: '新名字',
    harness: 'pi',
    taskType: 'normal',
    model: 'gpt-6.1-sol',
    thinking: 'medium',
    skill: 'code-review', prompt: '第一行\n第二行', suite: null, defaultDock: null })
    expect(screen.getAllByTestId('task-item')[0]).toHaveTextContent('新名字')
    expect(screen.getByTestId('task-feedback')).toHaveTextContent('已保存 Task：新名字')
  })

  it('保存失败不表示已保存，列表保持此前读取到的值', async () => {
    const user = userEvent.setup()
    const existing = { id: 'tpl-existing',
    name: '已保存',
    harness: 'omp',
    taskType: 'normal',
    model: 'default',
    thinking: 'default',
    skill: null, prompt: '' }
    mockTaskFetch((url, method) => {
      if (url === '/api/tasks' && method === 'GET') {
        return jsonResponse(200, { tasks: [existing], options: OPTIONS })
      }
      if (url === '/api/tasks' && method === 'POST') {
        return jsonResponse(500, {
          code: 'tasks-write-failed',
          message: '保存 Task 失败：磁盘不可写；此前已保存的 Task 保持不变。',
        })
      }
      return jsonResponse(404, { code: 'unknown-endpoint', message: '未知请求' })
    })

    render(<App />)
    await openTasks(user)
    await screen.findByTestId('task-list')
    await user.click(screen.getByTestId('task-create-open'))
    const dialog = screen.getByTestId('task-dialog')
    await user.type(within(dialog).getByTestId('task-name'), '不应保存')
    await saveTask(user, dialog)

    expect(await within(dialog).findByTestId('task-form-error')).toHaveTextContent(
      '保存 Task 失败：磁盘不可写；此前已保存的 Task 保持不变。',
    )
    expect(screen.getByTestId('task-dialog')).toBeVisible()
    expect(screen.queryByTestId('task-feedback')).toBeNull()
    const list = screen.getByTestId('task-list')
    expect(list).toHaveTextContent('已保存')
    expect(list).not.toHaveTextContent('不应保存')
  })

  it('空值与多行 prompt 都能保存，Skill 可保持不选', async () => {
    const user = userEvent.setup()
    const { calls } = mockTaskFetch((url, method, body) => {
      if (url === '/api/tasks' && method === 'GET') {
        return jsonResponse(200, { tasks: [], options: OPTIONS })
      }
      if (url === '/api/tasks' && method === 'POST') {
        const payload = JSON.parse(body ?? '{}')
        return jsonResponse(200, {
          tasks: [{ id: 'tpl-empty', ...payload }],
          options: OPTIONS,
        })
      }
      return jsonResponse(404, { code: 'unknown-endpoint', message: '未知请求' })
    })

    render(<App />)
    await openTasks(user)
    await screen.findByTestId('task-empty')
    await user.click(screen.getByTestId('task-create-open'))
    const dialog = screen.getByTestId('task-dialog')
    await user.type(within(dialog).getByTestId('task-name'), '空 prompt Bot')
    expect((within(dialog).getByTestId('task-prompt') as HTMLTextAreaElement).value).toBe('')
    expect((within(dialog).getByTestId('task-skill') as HTMLSelectElement).value).toBe('')
    await saveTask(user, dialog)

    await screen.findByTestId('task-list')
    const post = calls.find((call) => call.method === 'POST')
    expect(JSON.parse(post?.body ?? 'null')).toMatchObject({
      name: '空 prompt Bot',
      skill: null,
      prompt: '',
      model: 'default',
      thinking: 'default',
    })
    expect(screen.getByTestId('task-item')).toHaveTextContent('空 prompt Bot')
  })
})
