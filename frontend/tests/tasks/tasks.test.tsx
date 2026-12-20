import { act, fireEvent, render, screen, within } from '@testing-library/react'
import userEvent, { type UserEvent } from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import App from '../../src/app/App'
import { TasksPanel } from '../../src/tasks/TasksPanel'

beforeEach(() => {
  window.history.replaceState(null, '', '/?layout=expanded')
})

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
  loadZones: () => Promise<Response> | Response = () => jsonResponse(200, { zones: [] }),
  loadBots: () => Promise<Response> | Response = () => jsonResponse(200, { bots: [] }),
) {
  const calls: RecordedCall[] = []
  const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input)
    const method = init?.method ?? 'GET'
    const body = typeof init?.body === 'string' ? init.body : null
    calls.push({ url, method, body })
    if (url === '/api/chats/orchestrate' && method === 'GET') return jsonResponse(200, { chats: [] })
    if (url === '/api/scheduler/bots') return loadBots()
    return url === '/api/zones' && method === 'GET' ? loadZones() : reply(url, method, body)
  })
  vi.stubGlobal('fetch', fetchMock)
  return { calls, fetchMock }
}

/** 页面从后端读取的固定选项：与目标 agent 源码中的能力事实一致。 */
const OPTIONS = {
  agents: ['omp', 'pi'],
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
  id: 'tpl-review', name: '审查', chatName: '{zone.name} · {task.name} · {chat.no}',
  agent: 'omp', taskType: 'normal', model: 'default', thinking: 'default', skill: null, prompt: '',
}
const SECOND_TASK = { ...TASK, id: 'tpl-release', name: '发布', defaultZone: 'test/beta' }
const REGISTERED_ZONES = [
  { id: 'test/alpha', path: 'C:\\work\\alpha' },
  { id: 'test/beta', path: 'C:\\work\\beta' },
  { id: 'test/gamma', path: 'C:\\work\\gamma' },
]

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
  expect(within(hidden).queryByTestId('task-create-chat')).not.toBeInTheDocument()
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
  expect(within(target).queryByTestId('task-create-chat')).not.toBeInTheDocument()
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
])('可发起 Chat 的 Task 卡片点击「$action」只打开管理弹窗', async ({ action, dialog }) => {
  const user = userEvent.setup()
  mockTaskFetch(() => jsonResponse(200, { tasks: [TASK], options: OPTIONS }))
  render(<TasksPanel active editRequest={null} onEditRequestHandled={() => {}} />)
  const card = (await screen.findByRole('button', { name: '发起 Chat：审查' })).closest('li')!
  await user.hover(card)
  await user.click(within(card).getByRole('button', { name: action }))
  expect(await screen.findByRole('dialog', { name: dialog })).toBeVisible()
  expect(screen.queryByTestId('chat-creation-dialog')).not.toBeInTheDocument()
})

it('manager 卡片不提供独立 Chat 入口，仍可管理并打开编辑器', async () => {
  const user = userEvent.setup()
  const manager = { ...TASK, id: 'manager', name: '流程管理', agent: 'pi-durable', taskType: 'manager' }
  const options = { ...OPTIONS, agents: [...OPTIONS.agents, 'pi-durable'],
    thinking: { ...OPTIONS.thinking, 'pi-durable': { default: [] } } }
  mockTaskFetch(() => jsonResponse(200, { tasks: [TASK, manager], options }))
  render(<TasksPanel active editRequest={null} onEditRequestHandled={() => {}} />)
  await screen.findByRole('button', { name: '发起 Chat：审查' })
  const card = screen.getByRole('heading', { name: manager.name }).closest('li')!
  await user.hover(card)
  const actions = within(card)
  expect(actions.queryByRole('button', { name: /发起 Chat/ })).not.toBeInTheDocument()
  expect(actions.getByRole('button', { name: /group：流程管理/ })).toBeEnabled()
  expect(actions.getByRole('button', { name: '删除' })).toBeEnabled()
  await user.click(actions.getByRole('button', { name: '编辑' }))
  const editor = within(await screen.findByRole('dialog', { name: '编辑 Task' }))
  expect(editor.getByTestId('task-type')).toHaveValue('manager')
})

it('切换 Task 视图保留搜索、Agent、可见性和分组折叠状态', async () => {
  const user = userEvent.setup()
  const tasks = [{ ...TASK, group: '开发' }, SECOND_TASK, { ...TASK, id: 'pi-review', agent: 'pi', name: '代码审查' }]
  mockTaskFetch(() => jsonResponse(200, { tasks, options: OPTIONS }))
  render(<TasksPanel active editRequest={null} onEditRequestHandled={() => {}} />)
  await user.type(await screen.findByRole('searchbox', { name: '搜索 Task' }), '审查')
  await user.selectOptions(screen.getByRole('combobox', { name: 'Agent' }), 'omp')
  await user.click(screen.getByRole('button', { name: '仅显示 visible Task' }))
  await user.click(screen.getByText('组：开发', { selector: 'summary' }))

  for (const name of ['切换到列表视图', '切换到卡片视图']) {
    await user.click(screen.getByRole('button', { name }))
    expect(screen.getByRole('searchbox', { name: '搜索 Task' })).toHaveValue('审查')
    expect(screen.getByRole('combobox', { name: 'Agent' })).toHaveValue('omp')
    expect(screen.getByRole('button', { name: '仅显示 visible Task' })).toHaveAttribute('aria-pressed', 'false')
    expect(screen.getByText('显示 1 / 3 个 Task')).toBeVisible()
    expect(screen.getByText('组：开发', { selector: 'summary' }).closest('details')).not.toHaveAttribute('open')
  }
  await user.click(screen.getByText('组：开发', { selector: 'summary' }))
  expect(screen.getByRole('button', { name: '发起 Chat：审查' })).toBeEnabled()
})

it('组合搜索、Agent 和可见性后可用键盘清除空结果，且不开放隐藏 Task 的发起入口', async () => {
  const user = userEvent.setup()
  const review = { ...TASK, id: 'pi-review', agent: 'pi', name: '代码审查' }
  mockTaskFetch(() => jsonResponse(200, { tasks: [TASK, SECOND_TASK, review], options: OPTIONS }), undefined,
    () => jsonResponse(200, { bots: [{
      id: 'hidden', name: 'hidden', task_id: TASK.id, visible: false,
      when: '', description: '', input_rule: '', output_rule: '',
    }] }))
  render(<TasksPanel active editRequest={null} onEditRequestHandled={() => {}} />)
  await screen.findByRole('heading', { name: review.name })
  const query = screen.getByRole('searchbox', { name: '搜索 Task' })
  const agent = screen.getByRole('combobox', { name: 'Agent' })
  const toggle = screen.getByRole('button', { name: '仅显示 visible Task' })
  await user.type(query, TASK.name)
  expect(screen.getByText('显示 1 / 3 个 Task')).toBeVisible()
  await user.selectOptions(agent, 'omp')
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
  expect(agent).toHaveValue('all')
  expect(screen.getByText('显示 3 / 3 个 Task')).toBeVisible()
  expect(screen.queryByRole('button', { name: '清除筛选' })).not.toBeInTheDocument()
  const hidden = screen.getByRole('heading', { name: TASK.name }).closest('li')!
  expect(within(hidden).queryByTestId('task-create-chat')).not.toBeInTheDocument()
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
  expect(screen.queryByTestId('task-create-chat')).not.toBeInTheDocument()
  await user.click(toggle)
  expect(await screen.findByRole('heading', { name: TASK.name })).toBeVisible()
  expect(screen.getByTestId('task-edit')).toBeEnabled()
  expect(screen.queryByTestId('task-create-chat')).not.toBeInTheDocument()
  await act(async () => settle(jsonResponse(503, { message: 'Bot 不可用' })))
  expect(await screen.findByTestId('task-bot-error')).toHaveTextContent('Bot 不可用')
  expect(screen.queryByTestId('task-create-chat')).not.toBeInTheDocument()
})

async function openTasks(user: UserEvent) {
  await user.click(screen.getByTestId('tab-tasks'))
}

async function openTaskLaunch(
  user: UserEvent,
  preference: { defaultZone?: string | null },
  delayed?: 'tasks' | 'zones',
) {
  const tasks = [{ ...TASK, ...preference }, SECOND_TASK]
  const tasksReply = jsonResponse(200, { tasks, options: OPTIONS })
  const zonesReply = jsonResponse(200, { zones: REGISTERED_ZONES })
  let settle!: (response: Response) => void
  const pending = new Promise<Response>(resolve => { settle = resolve })
  let listLoaded = false
  const { calls } = mockTaskFetch((url, method, body) => {
    if (url === '/api/tasks' && method === 'GET') {
      if (listLoaded && delayed === 'tasks') return pending
      listLoaded = true
      return tasksReply
    }
    if (url === '/api/chats/preview' && method === 'POST') {
      const { zone, taskId } = JSON.parse(body!) as { zone: string; taskId: string }
      const task = tasks.find(entry => entry.id === taskId)!
      const zoneName = zone.split('/')[1]
      return jsonResponse(200, {
        chatNo: 'a7f3c2', chatNameRule: task.chatName, taskName: task.name, zoneName,
        name: `${zoneName} · ${task.name} · a7f3c2`, zone, taskId, agent: task.agent,
      })
    }
    return jsonResponse(404, { code: 'unknown-endpoint', message: '未知请求' })
  }, () => delayed === 'zones' ? pending : zonesReply)

  render(<App />)
  await openTasks(user)
  await user.click(await screen.findByRole('button', { name: `发起 Chat：${TASK.name}` }))
  const dialog = within(screen.getByTestId('chat-creation-dialog'))
  return { dialog, calls, release: () => settle(delayed === 'tasks' ? tasksReply : zonesReply) }
}

async function saveTask(user: UserEvent, dialog: HTMLElement) {
  await user.click(within(dialog).getByTestId('task-next'))
  await user.click(within(dialog).getByTestId('task-next'))
  await user.click(within(dialog).getByTestId('save-task'))
}

/** 规整化编辑器 DOM：变量块按占位符读取，固定文字按文本节点读取。 */
function serializedRule(editor: HTMLElement): string {
  return Array.from(editor.childNodes)
    .map((node) =>
      node instanceof HTMLElement && node.dataset.chatNameToken !== undefined
        ? node.dataset.chatNameToken
        : (node.textContent ?? ''),
    )
    .join('')
}

function setRule(editor: HTMLElement, rule: string): void {
  editor.replaceChildren()
  if (rule !== '') editor.append(document.createTextNode(rule))
  fireEvent.input(editor)
}

function selectCollapsedRange(editor: HTMLElement, range: Range): void {
  editor.focus()
  const selection = window.getSelection()
  if (selection === null) throw new Error('测试环境没有 Selection')
  selection.removeAllRanges()
  selection.addRange(range)
}

afterEach(() => {
  vi.unstubAllGlobals()
})

describe('从 Task 卡片发起 Chat：默认 zone', () => {
  it.each([
    { name: 'Task 先返回', delayed: 'zones', manual: false },
    { name: 'zone 先返回', delayed: 'tasks', manual: false },
    { name: 'Task 未返回时手动选择 zone', delayed: 'tasks', manual: true },
  ] as const)('$name 时初始化一次且尊重手动选择', async ({ delayed, manual }) => {
    const user = userEvent.setup()
    const { dialog, calls, release } = await openTaskLaunch(user, { defaultZone: 'test/alpha' }, delayed)
    const task = dialog.getByTestId('task')
    const zone = dialog.getByTestId('chat-zone')
    if (delayed === 'tasks') {
      expect(zone).toBeEnabled()
      expect(task).toBeDisabled()
    } else {
      expect(task).toBeEnabled()
      expect(task).toHaveValue(TASK.id)
      expect(zone).toBeDisabled()
    }
    expect(zone).toHaveValue('')
    if (manual) await user.selectOptions(zone, 'test/gamma')
    expect(calls.some(call => call.url === '/api/chats/preview')).toBe(false)

    await act(async () => release())

    const expectedZone = manual ? 'test/gamma' : 'test/alpha'
    expect(task).toHaveValue(TASK.id)
    expect(zone).toHaveValue(expectedZone)
    expect(dialog.getByTestId('chat-create-submit')).toBeEnabled()
    const preview = calls.find(call => call.url === '/api/chats/preview')
    expect(JSON.parse(preview?.body ?? 'null')).toEqual({ zone: expectedZone, taskId: TASK.id, agent: 'omp', suite: null })
  })

  it.each([
    { name: '省略', preference: {} },
    { name: '为空', preference: { defaultZone: null } },
    { name: '未登记', preference: { defaultZone: 'test/retired' } },
  ])('默认 zone $name 时留空且不提示错误', async ({ preference }) => {
    const { dialog, calls } = await openTaskLaunch(userEvent.setup(), preference)
    const zone = dialog.getByTestId('chat-zone')
    expect(dialog.getByTestId('task')).toHaveValue(TASK.id)
    expect(zone).toBeEnabled()
    expect(zone).toHaveValue('')
    expect(dialog.queryByRole('alert')).toBeNull()
    expect(dialog.getByTestId('chat-create-submit')).toBeDisabled()
    expect(calls.some(call => call.url === '/api/chats/preview')).toBe(false)
  })

  it('zone 未返回时切换 Task 不会在返回后选中任何默认 zone', async () => {
    const user = userEvent.setup()
    const { dialog, calls, release } = await openTaskLaunch(user, { defaultZone: 'test/alpha' }, 'zones')
    const task = dialog.getByTestId('task')
    const zone = dialog.getByTestId('chat-zone')
    expect(zone).toBeDisabled()
    await user.selectOptions(task, SECOND_TASK.id)

    await act(async () => release())

    expect(task).toHaveValue(SECOND_TASK.id)
    expect(zone).toBeEnabled()
    expect(zone).toHaveValue('')
    expect(calls.some(call => call.url === '/api/chats/preview')).toBe(false)
  })

  it('手动覆盖或清空后切换 Task 不会重选默认 zone', async () => {
    const user = userEvent.setup()
    const { dialog, release } = await openTaskLaunch(user, { defaultZone: 'test/alpha' }, 'zones')
    const zone = dialog.getByTestId('chat-zone')
    const task = dialog.getByTestId('task')
    await act(async () => release())
    expect(zone).toHaveValue('test/alpha')

    await user.selectOptions(zone, 'test/gamma')
    await user.selectOptions(task, SECOND_TASK.id)
    expect(task).toHaveValue(SECOND_TASK.id)
    expect(zone).toHaveValue('test/gamma')

    await user.selectOptions(zone, '')
    await user.selectOptions(task, TASK.id)
    expect(task).toHaveValue(TASK.id)
    expect(zone).toHaveValue('')
    expect(dialog.getByTestId('chat-create-submit')).toBeDisabled()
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

  it('编辑其他字段时保留未登记的默认 zone', async () => {
    const user = userEvent.setup()
    const original = { ...TASK, defaultZone: 'test/retired' }
    const { calls } = mockTaskFetch((url, method, body) => {
      if (url === '/api/tasks' && method === 'GET') return jsonResponse(200, { tasks: [original], options: OPTIONS })
      if (url === `/api/tasks/${TASK.id}` && method === 'PUT') {
        return jsonResponse(200, { tasks: [{ id: TASK.id, ...JSON.parse(body!) }], options: OPTIONS })
      }
      return jsonResponse(404, { code: 'unknown-endpoint', message: '未知请求' })
    }, () => jsonResponse(200, { zones: REGISTERED_ZONES }))

    render(<App />)
    await openTasks(user)
    await user.click(await screen.findByTestId('task-edit'))
    const dialog = screen.getByTestId('task-dialog')
    const select = within(dialog).getByRole('combobox', { name: '默认 zone' })
    await within(select).findByRole('option', { name: /test\/alpha/ })
    expect(select).toHaveValue('test/retired')
    await user.type(within(dialog).getByTestId('task-name'), '（修订）')
    await saveTask(user, dialog)

    expect(await screen.findByTestId('task-feedback')).toHaveAttribute('data-kind', 'success')
    expect(JSON.parse(calls.find(call => call.method === 'PUT')?.body ?? 'null')).toMatchObject({
      name: '审查（修订）', defaultZone: 'test/retired',
    })
  })
  it('默认显示 Task 卡片，切换列表可查看共享字段与 chat-name 示例，离开再返回仍显示列表', async () => {
    const user = userEvent.setup()
    const literal = { id: 'tpl-literal-1',
    name: '发布检查',
    chatName: '{zone.name} · {task.name} · {chat.no}',
    agent: 'pi',
    taskType: 'normal',
    model: 'deepseek-flash',
    thinking: 'max',
    skill: 'code-review', prompt: '第一行：检查登录\n第二行：保留 "引号" 与反斜杠 \\' }
    mockTaskFetch((url, method) => {
      if (url === '/api/tasks' && method === 'GET') {
        return jsonResponse(200, { tasks: [literal], options: OPTIONS })
      }
      return jsonResponse(404, { code: 'unknown-endpoint', message: '未知请求' })
    })

    render(<App />)

    await openTasks(user)
    const card = await screen.findByTestId('task-item')
    expect(within(card).getByRole('heading', { name: literal.name })).toBeVisible()
    expect(card).toHaveAttribute('title', literal.name)
    expect(within(card).getByRole('button', { name: '发起 Chat：发布检查' })).toBeEnabled()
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
    expect(row).toHaveTextContent('alpha · 发布检查 · a7f3c2')
    expect(row).not.toHaveTextContent('{zone.name}')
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
    await openTasks(user)
    expect(await screen.findByRole('button', { name: '切换到卡片视图' })).toBeEnabled()
    expect(await screen.findByText('查看配置与提示词')).toBeVisible()
  })

  it('按 agent/model 能力限制 thinking，并在切换时保留或重置', async () => {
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
    const agent = within(dialog).getByTestId('task-agent') as HTMLSelectElement
    const model = within(dialog).getByTestId('task-model') as HTMLSelectElement
    const thinking = within(dialog).getByTestId('task-thinking') as HTMLSelectElement
    const skill = within(dialog).getByTestId('task-skill') as HTMLSelectElement
    const optionValues = (select: HTMLSelectElement) =>
      Array.from(select.options).map((option) => option.value)

    // 固定选项：agent、model、Skill 都只有已确认值，Skill 仍保留“无”。
    expect(optionValues(agent)).toEqual(['omp', 'pi'])
    expect(optionValues(model)).toEqual(['default', 'gpt-6.1-sol', 'deepseek-flash'])
    expect(optionValues(skill)).toEqual(['', 'teach', 'code-review'])
    expect(Array.from(skill.options).map((option) => option.textContent)).toEqual([
      '无',
      '/teach',
      '/code-review',
    ])

    // model 默认时 thinking 只能沿用默认值；选中项文本必须与控件当前值一致。
    expect(optionValues(thinking)).toEqual(['default'])
    expect(agent.selectedOptions[0].textContent).toBe('omp')
    expect(model.selectedOptions[0].textContent).toBe('沿用 Agent 默认值')
    expect(thinking.selectedOptions[0].textContent).toBe('沿用 Agent 默认值')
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
      '当前思考级别「xhigh」不适用于 omp / deepseek-flash，已重置为「沿用 Agent 默认值」。',
    )

    // 更换 agent：model 与 thinking 都重置，提示清除。
    await user.selectOptions(model, 'gpt-6.1-sol')
    await user.selectOptions(thinking, 'medium')
    await user.selectOptions(skill, 'teach')
    await user.selectOptions(agent, 'pi')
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
      '当前思考级别「max」不适用于 pi / default，已重置为「沿用 Agent 默认值」。',
    )
  })

  it.each(['omp', 'pi'] as const)('%s 的 chief 与 manager 类型已退役且不可选', async (agent) => {
    const user = userEvent.setup()
    const suite = agent === 'omp'
      ? { id: 'role-omp', name: '角色工具', harness: 'omp', skills: [], extensions: [] }
      : { id: 'role-pi', name: '角色工具', harness: 'pi', skills: [], extensions: [], prompts: [], codemode: 'on' }
    const original = { id: 'role-task', name: '角色编辑', chatName: '{chat.no}', agent,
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
    expect(JSON.parse(calls.find(call => call.method === 'PUT')!.body!)).toMatchObject({ taskType: 'normal', agent })
  })

  it('orchestrate:launch disables Suite, extensions and Skill without silently dropping prior selections', async () => {
    // S1 / P8: changing the agent while editing a valid Pi Task must not erase its choices to make the save pass.
    const user = userEvent.setup()
    const suite = { id: 'pi-tools', name: '场景工具', harness: 'pi', skills: [], extensions: [], prompts: [], codemode: 'on' }
    const options = { ...OPTIONS, agents: ['omp', 'pi', 'pi-durable'], suites: [suite],
      thinking: { ...OPTIONS.thinking, 'pi-durable': { 'gpt-6.1-sol': ['high'] } } }
    const { calls } = mockTaskFetch(() => jsonResponse(200, {
      tasks: [{ ...TASK, agent: 'pi', skill: 'teach', suite: suite.id }], options,
    }))
    render(<App />)
    await openTasks(user)
    await user.click(await screen.findByTestId('task-edit'))
    const dialog = screen.getByTestId('task-dialog')
    await user.selectOptions(within(dialog).getByTestId('task-agent'), 'pi-durable')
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

  it('新增 Task 时插入四个命名占位符、查看示例并保存完整字面值', async () => {
    const user = userEvent.setup()
    const prompt = '第一行\n第二行：保留 "引号" 与反斜杠 \\'
    const saved = { id: 'tpl-created',
    name: '审查',
    chatName: '{zone.name} · {task.name} · {agent} · {chat.no}',
    agent: 'pi',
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
    const chatName = within(dialog).getByTestId('task-chat-name') as HTMLElement
    expect(within(dialog).getAllByTestId('chat-name-token')).toHaveLength(3)
    expect(serializedRule(chatName)).toBe('{zone.name} · {task.name} · {chat.no}')

    // 编辑命名规则：只提供四个已承诺字段，每次插入都能在规则中观察到对应占位符。
    setRule(chatName, '')
    await user.click(within(dialog).getByTestId('insert-zone-name'))
    expect(serializedRule(chatName)).toBe('{zone.name}')
    expect(within(dialog).getAllByTestId('chat-name-token')).toHaveLength(1)
    await user.click(within(dialog).getByTestId('insert-task-name'))
    expect(serializedRule(chatName)).toBe('{zone.name}{task.name}')
    await user.click(within(dialog).getByTestId('insert-agent'))
    await user.click(within(dialog).getByTestId('insert-chat-no'))
    expect(serializedRule(chatName)).toBe('{zone.name}{task.name}{agent}{chat.no}')
    expect(within(dialog).getAllByTestId('chat-name-token')).toHaveLength(4)
    expect(within(dialog).getByTestId('chat-name-preview')).toHaveTextContent(
      'alpha审查ompa7f3c2',
    )

    setRule(chatName, '{zone.name} · {task.name} · {agent} · {chat.no}')
    expect(serializedRule(chatName)).toBe(
      '{zone.name} · {task.name} · {agent} · {chat.no}',
    )

    await user.type(within(dialog).getByTestId('task-name'), '审查')
    expect(within(dialog).getByTestId('chat-name-preview')).toHaveTextContent(
      'alpha · 审查 · omp · a7f3c2',
    )

    await user.selectOptions(within(dialog).getByTestId('task-agent'), 'pi')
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
    chatName: '{zone.name} · {task.name} · {agent} · {chat.no}',
    agent: 'pi',
    taskType: 'normal',
    model: 'deepseek-flash',
    thinking: 'max',
    skill: 'code-review', prompt, suite: null, defaultZone: null })
    await user.click(screen.getByRole('button', { name: '切换到列表视图' }))
    const row = screen.getByTestId('task-item')
    expect(row).toHaveTextContent('审查')
    expect(row).toHaveTextContent('alpha · 审查 · pi · a7f3c2')
    expect(row).not.toHaveTextContent('{task.name}')
    expect(row).toHaveTextContent('deepseek-flash')
    expect(row).toHaveTextContent('/code-review')
    expect(screen.getByTestId('task-feedback')).toHaveAttribute('data-kind', 'success')
  })

  it('变量块可按退格或 × 整块删除，插入位置跟随光标而不是固定追加', async () => {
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
    const chatName = within(dialog).getByTestId('task-chat-name') as HTMLElement

    // 退格紧跟在变量块之后：整个 {task.name} 消失，固定分隔符仍留给用户编辑。
    const tokens = within(dialog).getAllByTestId('chat-name-token')
    expect(tokens).toHaveLength(3)
    const afterTaskToken = document.createRange()
    afterTaskToken.setStartAfter(tokens[1])
    afterTaskToken.collapse(true)
    selectCollapsedRange(chatName, afterTaskToken)
    fireEvent.keyDown(chatName, { key: 'Backspace' })

    expect(within(dialog).getAllByTestId('chat-name-token')).toHaveLength(2)
    expect(serializedRule(chatName)).toBe('{zone.name} ·  · {chat.no}')

    // 普通文字中的光标位置决定插入点，而不是总追加到末尾。
    setRule(chatName, '前缀后缀')
    const text = chatName.firstChild
    expect(text?.nodeType).toBe(Node.TEXT_NODE)
    const middle = document.createRange()
    middle.setStart(text as Text, 2)
    middle.collapse(true)
    selectCollapsedRange(chatName, middle)
    fireEvent.click(within(dialog).getByTestId('insert-zone-name'))
    expect(serializedRule(chatName)).toBe('前缀{zone.name}后缀')
    expect(within(dialog).getAllByTestId('chat-name-token')).toHaveLength(1)

    // × 只删除变量块，不影响前后固定文字。
    const token = within(dialog).getByTestId('chat-name-token')
    fireEvent.click(within(token).getByRole('button', { name: '删除变量 zone.name' }))
    expect(serializedRule(chatName)).toBe('前缀后缀')
    expect(within(dialog).queryByTestId('chat-name-token')).toBeNull()
  })

  it('编辑 Task，只有后端确认后才更新列表', async () => {
    const user = userEvent.setup()
    const first = { id: 'tpl-a',
    name: '旧名字',
    chatName: '{zone.name}',
    agent: 'omp',
    taskType: 'normal',
    model: 'default',
    thinking: 'default',
    skill: null, prompt: '旧 prompt' }
    const second = { id: 'tpl-b',
    name: '待删除',
    chatName: '{task.name}',
    agent: 'pi',
    taskType: 'normal',
    model: 'gpt-6.1-sol',
    thinking: 'off',
    skill: 'teach', prompt: '' }
    const edited = { ...first,
    name: '新名字',
    chatName: '{task.name} · {agent} · {chat.no}',
    agent: 'pi',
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
    const chatName = within(dialog).getByTestId('task-chat-name') as HTMLElement
    expect(serializedRule(chatName)).toBe('{zone.name}')
    expect(within(dialog).getAllByTestId('chat-name-token')).toHaveLength(1)
    expect((within(dialog).getByTestId('task-prompt') as HTMLTextAreaElement).value).toBe(
      '旧 prompt',
    )
    await user.clear(within(dialog).getByTestId('task-name'))
    await user.type(within(dialog).getByTestId('task-name'), '新名字')
    setRule(chatName, '{task.name} · {agent} · {chat.no}')
    await user.selectOptions(within(dialog).getByTestId('task-agent'), 'pi')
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
    chatName: '{task.name} · {agent} · {chat.no}',
    agent: 'pi',
    taskType: 'normal',
    model: 'gpt-6.1-sol',
    thinking: 'medium',
    skill: 'code-review', prompt: '第一行\n第二行', suite: null, defaultZone: null })
    expect(screen.getAllByTestId('task-item')[0]).toHaveTextContent('新名字')
    expect(screen.getAllByTestId('task-item')[0]).toHaveTextContent(
      '新名字 · pi · a7f3c2',
    )

  })

  it('保存失败不表示已保存，列表保持此前读取到的值', async () => {
    const user = userEvent.setup()
    const existing = { id: 'tpl-existing',
    name: '已保存',
    chatName: '{zone.name}',
    agent: 'omp',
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
