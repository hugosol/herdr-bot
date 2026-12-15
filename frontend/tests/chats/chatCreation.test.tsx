/// <reference lib="es2024.promise" />
import { act, render, screen, within } from '@testing-library/react'
import userEvent, { type UserEvent } from '@testing-library/user-event'
import { afterEach, describe, expect, it, vi } from 'vitest'

import App from '../../src/app/App'
import { announceGroupChange } from '../../src/app/entityGroups'
import { ChatCreationDialog } from '../../src/chats/ChatCreationDialog'
import { previewChat, type NativeSessionRecord } from '../../src/controllers/chatController'
import type { Task, TaskOptions } from '../../src/controllers/taskController'
import { FakeSessionEventSource, resetFakeEventSources } from '../support/fakeSessionEventSource'

function jsonResponse(status: number, body: unknown): Response {
  return {
    ok: status >= 200 && status < 300,
    status,
    json: async () => body,
  } as unknown as Response
}

type RecordedCall = { url: string; method: string; body: string | null }

function mockFetch(
  reply: (url: string, method: string, body: string | null) => Promise<Response> | Response,
  loadBots: () => Promise<Response> | Response = () => jsonResponse(200, { bots: [] }),
  activeChats: readonly unknown[] = [],
) {
  const calls: RecordedCall[] = []
  const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input)
    const method = init?.method ?? 'GET'
    const body = typeof init?.body === 'string' ? init.body : null
    calls.push({ url, method, body })
    if (url === '/api/chats/orchestrate' && method === 'GET') return jsonResponse(200, { chats: activeChats })
    return url === '/api/scheduler/bots' ? loadBots() : reply(url, method, body)
  })
  vi.stubGlobal('fetch', fetchMock)
  return { calls, fetchMock }
}

const TASK: Task = { id: 'tpl-1',
name: '审查',
chatName: '{zone.name} · {task.name} · {chat.no}',
agent: 'omp',
taskType: 'normal',
model: 'default',
thinking: 'default',
skill: null, prompt: '' }

const PREVIEW = {
  chatNo: 'a7f3c2',
  chatNameRule: TASK.chatName,
  taskName: TASK.name,
  zoneName: 'alpha',
  name: 'alpha · 审查 · a7f3c2',
  zone: 'C:\\work\\alpha',
  taskId: 'tpl-1',
  agent: 'omp',
}

function creation(stage: string, extra: Record<string, unknown> = {}) {
  return {
    id: 'bc-1',
    name: PREVIEW.name,
    zone: PREVIEW.zone,
    taskId: 'tpl-1',
    stage,
    inputSubmitted: stage === 'succeeded',
    ...extra,
  }
}

afterEach(() => {
  vi.unstubAllGlobals()
  resetFakeEventSources()
})

it.each([
  ['旧字段', { ...PREVIEW, chatNo: undefined, chatId: PREVIEW.chatNo }],
  ['大写十六进制', { ...PREVIEW, chatNo: 'A7F3C2' }],
])('拒绝使用%s的 Chat 预览响应', async (_label, body) => {
  mockFetch(() => jsonResponse(200, body))
  expect(await previewChat({ zone: 'test/alpha', taskId: TASK.id })).toEqual({ kind: 'unreachable' })
})

async function openDialog(user: UserEvent, rowIndex = 1) {
  await user.click(screen.getByTestId('tab-files'))
  const list = await screen.findByTestId('zone-list')
  const rows = within(list).getAllByTestId('zone-item')
  await user.click(within(rows[rowIndex]).getByTestId('zone-create-chat'))
  return screen.getByTestId('chat-creation-dialog')
}

/** 打开弹窗后创建立即进入指定的失败结果；用于检查页面侧的失败表述。 */
function mockCreationFailure(failed: Record<string, unknown>) {
  return mockFetch((url, method) => {
    if (url === '/api/zones' && method === 'GET') {
      return jsonResponse(200, { zones: [{ id: 'test/alpha', path: 'C:\\work\\alpha' }] })
    }
    if (url === '/api/zones/overview' && method === 'GET') {
      return jsonResponse(200, { zones: [] })
    }
    if (url === '/api/tasks' && method === 'GET') {
      return jsonResponse(200, {
        tasks: [TASK],
        options: { agents: ['omp'], models: ['default'], thinking: { omp: { default: [] }, pi: { default: [] } }, skills: [], suites: [] },
      })
    }
    if (url === '/api/chats/preview' && method === 'POST') {
      return jsonResponse(200, PREVIEW)
    }
    if (url === '/api/chats' && method === 'POST') {
      return jsonResponse(202, creation('starting'))
    }
    if (url === '/api/chats/bc-1' && method === 'GET') {
      return jsonResponse(200, failed)
    }
    return jsonResponse(404, { code: 'unknown-endpoint', message: '未知请求' })
  })
}

async function submitCreation(user: UserEvent) {
  const dialog = await openDialog(user, 0)
  await vi.waitFor(() =>
    expect(within(dialog).getByTestId('chat-name-preview')).toHaveTextContent(PREVIEW.name),
  )
  await user.click(within(dialog).getByTestId('chat-create-submit'))
  return dialog
}

it('orchestrate:launch selects each new initialized Chat and keeps failed attempts out of the tabs', async () => {
  // S1 / P3, P5, P10: even identically named launches have distinct IDs; pending or failed initialization is not a tab.
  vi.stubGlobal('EventSource', FakeSessionEventSource)
  const user = userEvent.setup()
  window.history.replaceState(null, '', '/?layout=expanded')
  const preset = { ...TASK, id: 'pi-durable-test', name: 'pi-durable-test', agent: 'pi-durable',
    chatName: '{zone.name} · {task.name}', defaultZone: 'test/alpha', model: 'pi-model', thinking: 'high', prompt: '固定指示' }
  let pending = Promise.withResolvers<Response>()
  const activeChats: unknown[] = []
  const answer = (status: number, body: unknown) => {
    if (status === 201) activeChats.push(body)
    pending.resolve(jsonResponse(status, body))
    pending = Promise.withResolvers<Response>()
  }
  const { calls } = mockFetch((url, method) => {
    if (url === '/api/tasks') return jsonResponse(200, { tasks: [preset], options: {
      agents: ['pi', 'pi-durable'], models: ['pi-model'], thinking: { 'pi-durable': { 'pi-model': ['high'] } }, skills: ['teach'], suites: [],
    } })
    if (url === '/api/zones') return jsonResponse(200, { zones: [{ id: 'test/alpha', path: 'C:\\work\\alpha' }] })
    if (url === '/api/chats/preview') return jsonResponse(200, {
      ...PREVIEW, agent: 'pi-durable', zoneName: 'alpha', taskId: 'pi-durable-test', taskName: 'pi-durable-test',
      chatNameRule: '{zone.name} · {task.name}', name: 'alpha · pi-durable-test',
    })
    if (url === '/api/chats/orchestrate' && method === 'POST') return pending.promise
    if (url.startsWith('/api/chats/history')) return jsonResponse(200, { chats: [], hasMore: false })
    return jsonResponse(404, {})
  }, undefined, activeChats)
  render(<App />)
  await user.click(screen.getByRole('tab', { name: 'task' }))
  await user.click(await screen.findByTestId('task-create-chat'))
  const submit = async () => {
    expect(await screen.findByText('alpha · pi-durable-test', { selector: 'output' })).toBeVisible()
    await user.click(screen.getByTestId('chat-create-submit'))
  }
  await submit()
  expect(screen.getByRole('tab', { name: 'task' })).toHaveAttribute('aria-selected', 'true')
  expect(screen.queryByRole('tab', { name: 'alpha · pi-durable-test' })).not.toBeInTheDocument()
  expect(calls.find(call => call.url === '/api/chats/orchestrate' && call.method === 'POST')).toMatchObject({
    body: expect.stringContaining('"zoneId":"test/alpha"'),
  })
  await act(() => answer(201, { chatId: 'first', runId: 'run-first', name: 'alpha · pi-durable-test', status: 'ready', conversationId: 1 }))
  expect(screen.getByRole('tab', { name: 'Orchestrate' })).toHaveAttribute('aria-selected', 'true')
  expect(screen.getByRole('tab', { name: 'alpha · pi-durable-test' })).toHaveAttribute('aria-selected', 'true')
  await user.click(screen.getByRole('button', { name: '发起 Chat' }))
  const second = within(screen.getByRole('dialog', { name: /发起 Chat/ }))
  const send = second.getByRole('checkbox', { name: '发送初始指示' })
  expect(send).toBeChecked()
  const prompt = await second.findByLabelText('Task prompt')
  await user.clear(prompt)
  await user.type(prompt, '本次固定指示')
  await user.type(second.getByTestId('chat-input'), '不应发送的草稿')
  await user.click(send)
  expect(second.queryByLabelText('Task prompt')).not.toBeInTheDocument()
  expect(second.queryByTestId('chat-input')).not.toBeInTheDocument()
  await user.click(send)
  expect(second.getByLabelText('Task prompt')).toHaveValue('本次固定指示')
  expect(second.getByTestId('chat-input')).toHaveValue('不应发送的草稿')
  await user.click(send)
  const start = second.getByRole('button', { name: '仅启动' })
  await vi.waitFor(() => expect(start).toBeEnabled())
  await user.click(start)
  expect(JSON.parse(calls.filter(call => call.url === '/api/chats/orchestrate' && call.method === 'POST').at(-1)!.body!))
    .toMatchObject({ sendInitialMessage: false, input: '', prompt: '本次固定指示', model: 'pi-model', thinking: 'high' })
  await act(() => answer(201, { chatId: 'second', runId: 'run-second', name: 'alpha · pi-durable-test', status: 'ready', conversationId: 1 }))
  const tabs = within(screen.getByRole('tablist', { name: 'Orchestrate Chats' })).getAllByRole('tab')
  expect(tabs).toHaveLength(2)
  expect(tabs[0]).toHaveAttribute('aria-selected', 'false')
  expect(tabs[1]).toHaveAttribute('aria-selected', 'true')
  await user.click(screen.getByRole('button', { name: '发起 Chat' }))
  await submit()
  await act(() => answer(502, { status: 'failed', failure: { code: 'initialization-timeout', message: '未在时限内确认 pi-durable 对话就绪。' } }))
  const dialog = within(screen.getByTestId('chat-creation-dialog'))
  expect(await dialog.findByRole('alert')).toHaveTextContent('未在时限内确认 pi-durable 对话就绪。')
  expect(within(screen.getByRole('tablist', { name: 'Orchestrate Chats' })).getAllByRole('tab')).toHaveLength(2)

  // A reply for a dismissed launch must not discard the next draft or navigate away from it.
  await submit()
  await user.click(dialog.getByRole('button', { name: '关闭' }))
  await user.click(screen.getByRole('button', { name: '发起 Chat' }))
  const draft = screen.getByTestId('chat-input')
  await user.type(draft, '新草稿')
  await act(() => answer(201, { chatId: 'late', runId: 'run-late', name: '迟到结果', status: 'ready', conversationId: 1 }))
  expect(draft).toBeVisible()
  expect(draft).toHaveValue('新草稿')
  expect(tabs[1]).toHaveAttribute('aria-selected', 'true')
  expect(calls.filter(call => call.url === '/api/chats/orchestrate' && call.method === 'POST')).toHaveLength(4)
})

it('orchestrate:launch uses the latest Task default when zones arrive after selection', async () => {
  const user = userEvent.setup()
  const zones = Promise.withResolvers<Response>()
  const preset = { ...TASK, agent: 'pi-durable', defaultZone: 'test/beta', model: 'pi-model', thinking: 'medium' }
  const { calls } = mockFetch(url => {
    if (url === '/api/zones') return zones.promise
    if (url === '/api/tasks') return jsonResponse(200, {
      tasks: [preset, { ...preset, id: 'second', name: 'Second', defaultZone: 'test/alpha' }],
      options: { agents: ['pi-durable'], models: ['pi-model'], thinking: { 'pi-durable': { 'pi-model': ['medium'] } }, skills: [], suites: [] },
    })
    if (url === '/api/chats/preview') return jsonResponse(200, { ...PREVIEW, agent: 'pi-durable', taskId: 'second', taskName: 'Second' })
    return jsonResponse(404, {})
  })
  render(<ChatCreationDialog orchestrateOnly useTaskDefaultZone onOrchestrateLaunched={vi.fn()} onClose={vi.fn()} />)
  await user.selectOptions(screen.getByTestId('task'), await screen.findByRole('option', { name: /Second/ }))
  await act(async () => zones.resolve(jsonResponse(200, { zones: [
    { id: 'test/beta', path: 'C:\\work\\beta' }, { id: 'test/alpha', path: PREVIEW.zone },
  ] })))
  expect(screen.getByTestId('chat-zone')).toHaveValue('test/alpha')
  expect(screen.getByTestId('chat-create-submit')).toBeEnabled()
  expect(calls.filter(call => call.url === '/api/chats/preview').map(call => JSON.parse(call.body!)))
    .toMatchObject([{ taskId: 'second', zone: 'test/alpha' }])
})

it('orchestrate:auth_errors displays a failed startup in the launch alert, not as an unknown result', async () => {
  // S1: a definitive HTTP failure must not read like a lost response; exercise
  // the existing launch form and its real HTTP consumer at their network seam.
  const user = userEvent.setup()
  window.history.replaceState(null, '', '/?layout=expanded')
  const preset = { ...TASK, agent: 'pi-durable', defaultZone: 'test/alpha', chatName: 'Auth feedback', model: 'pi-model', thinking: 'medium' }
  mockFetch((url, method) => {
    if (url === '/api/tasks') return jsonResponse(200, { tasks: [preset], options: {
      agents: ['pi-durable'], models: ['pi-model'], thinking: { 'pi-durable': { 'pi-model': ['medium'] } }, skills: [], suites: [],
    } })
    if (url === '/api/zones') return jsonResponse(200, { zones: [{ id: 'test/alpha', path: PREVIEW.zone }] })
    if (url === '/api/chats/preview') return jsonResponse(200, { ...PREVIEW, agent: 'pi-durable' })
    if (url === '/api/chats/orchestrate' && method === 'POST') return jsonResponse(502, {
      chatId: 'owned-chat', runId: 'owned-run', status: 'failed',
      failure: { code: 'auth-missing', message: '指定的 Pi 认证文件没有所选 provider 的凭据。' },
    })
    return jsonResponse(404, {})
  })

  render(<App />)
  await user.click(screen.getByRole('tab', { name: 'task' }))
  await user.click(await screen.findByTestId('task-create-chat'))
  const dialog = within(screen.getByTestId('chat-creation-dialog'))
  expect(await dialog.findByText(PREVIEW.name, { selector: 'output' })).toBeVisible()
  await user.click(dialog.getByTestId('chat-create-submit'))
  expect(await dialog.findByTestId('chat-request-error')).toHaveTextContent('指定的 Pi 认证文件没有所选 provider 的凭据。')
  expect(dialog.queryByTestId('chat-create-success')).not.toBeInTheDocument()
})

const RERUN_OPTIONS: TaskOptions = {
  agents: ['omp', 'pi'],
  models: ['default', 'pi-model'],
  thinking: { omp: { default: [] }, pi: { default: [], 'pi-model': ['minimal', 'high'] } },
  skills: ['teach'],
}


it('Task 候选按关联 Bot 聚合可见性，不按 Bot 名称或顺序判断', async () => {
  const cases = [
    { id: 'hidden', flags: [false] },
    { id: 'unbound', flags: [] },
    { id: 'visible', flags: [true] },
    { id: 'mixed', flags: [false, true] },
    { id: 'reversed', flags: [true, false] },
    { id: 'all-hidden', flags: [false, false] },
  ]
  const tasks = cases.map(({ id }) => ({ ...TASK, id, name: id }))
  const bots = cases.flatMap(({ id, flags }) => flags.map((visible, index) => ({
    id: id + index, name: 'unbound', task_id: id, visible,
    when: '', description: '', input_rule: '', output_rule: '',
  })))
  mockFetch(url => url === '/api/tasks'
    ? jsonResponse(200, { tasks, options: RERUN_OPTIONS })
    : jsonResponse(200, { zones: [] }), () => jsonResponse(200, { bots }))
  render(<ChatCreationDialog onClose={() => {}} />)
  const select = screen.getByRole('combobox', { name: 'Task' })
  await vi.waitFor(() => expect(select).toBeEnabled())
  expect(within(select).getAllByRole('option').map(option => (option as HTMLOptionElement).value))
    .toEqual(['', 'unbound', 'visible', 'mixed', 'reversed'])
  expect(select).toHaveValue('unbound')
})

it('普通发起入口不选中隐藏的默认 Task', async () => {
  mockFetch(url => url === '/api/tasks'
    ? jsonResponse(200, { tasks: [{ ...TASK, taskType: 'normal' }], options: RERUN_OPTIONS })
    : jsonResponse(200, { zones: [] }), () => jsonResponse(200, { bots: [{
      id: 'hidden', name: 'hidden', task_id: TASK.id, visible: false,
      when: '', description: '', input_rule: '', output_rule: '',
    }] }))
  render(<ChatCreationDialog initialTaskId={TASK.id} onClose={() => {}} />)
  expect(await screen.findByText('默认 Task「tpl-1」不存在或不可选，请选择。')).toBeVisible()
  expect(screen.getByRole('combobox', { name: 'Task' })).toHaveValue('')
  expect(screen.getByRole('option', { name: '没有可用的 Task' })).toBeInTheDocument()
  expect(screen.getByTestId('chat-create-submit')).toBeDisabled()
})

it('Bot 目录失败不会把 Task 当作无关联 Bot 放行', async () => {
  mockFetch(url => url === '/api/tasks'
    ? jsonResponse(200, { tasks: [TASK], options: RERUN_OPTIONS })
    : jsonResponse(200, { zones: [] }), () => jsonResponse(503, { message: 'Bot 目录读取失败' }))
  render(<ChatCreationDialog onClose={() => {}} />)
  expect(await screen.findByTestId('chat-load-error')).toHaveTextContent('Bot 目录读取失败')
  expect(screen.getByRole('combobox', { name: 'Task' })).toBeDisabled()
  expect(screen.queryByRole('option', { name: '审查（omp）' })).not.toBeInTheDocument()
  expect(screen.getByTestId('chat-create-submit')).toBeDisabled()
})

function mockHistoryLaunch(history: Partial<NativeSessionRecord>, getTasks: () => Task[] = () => [TASK], options = RERUN_OPTIONS) {
  return mockFetch((url, method, body) => {
    if (url === '/api/chats/history?page=1') return jsonResponse(200, {
      sessions: [{ chatId: 'past-chat', firstRecordedAt: 1_700_000_000_000, records: [
        { sessionId: 'own-native-history', agentType: 'pi', firstRecordedAt: 1_700_000_000_000, sessionName: '历史会话', cwd: null, ...history },
      ] }],
      page: 1, pageSize: 50, total: 1, totalPages: 1,
    })
    if (url === '/api/zones') return jsonResponse(200, { zones: [{ id: 'test/alpha', path: PREVIEW.zone }] })
    if (url === '/api/tasks' && method === 'GET') return jsonResponse(200, { tasks: getTasks(), options })
    if (url === '/api/chats/preview' && method === 'POST') {
      const { taskId, agent } = JSON.parse(body!)
      const task = getTasks().find(task => task.id === taskId)
      if (task) return jsonResponse(200, { ...PREVIEW, taskId, agent, chatNameRule: task.chatName, taskName: task.name })
    }
    if (url === '/api/chats' && method === 'POST') {
      const { expectedName, taskId, sendInitialMessage } = JSON.parse(body!)
      return jsonResponse(202, creation('succeeded', { name: expectedName, taskId, inputSubmitted: sendInitialMessage !== false }))
    }
    return jsonResponse(404, {})
  })
}

async function openHistoryRerun(user: UserEvent) {
  render(<App />)
  await user.click(screen.getByRole('tab', { name: 'chat' }))
  await user.click(screen.getByRole('button', { name: '查看历史会话' }))
  await user.click(await screen.findByRole('button', { name: 'Rerun' }))
  return within(await screen.findByRole('dialog'))
}

it('Rerun 使用历史快照及本次覆盖，分组刷新不丢失选择或改写 Task', async () => {
  const user = userEvent.setup()
  const prompt = '  历史 prompt\n\t原样显示 <script>文本</script>  '
  const launchOptions = {
    agent: 'pi', suite: null, taskType: 'manager', role: 'manager',
    trigger: { model: 'pi-model', thinking: 'minimal', skill: null, prompt },
    zoneId: 'test/alpha', workspaceTarget: 'default', chatNameRule: 'Rerun {agent} {chat.no}', input: '历史输入\n第二行',
  } as const
  let taskName = TASK.name
  const { calls } = mockHistoryLaunch({
    sourceTaskId: TASK.id, launchOptions,
  }, () => [{ ...TASK, name: taskName, prompt: 'Task 后来保存的 prompt', skill: 'teach', suite: 'omp-tools' }])
  const dialog = await openHistoryRerun(user)
  const summary = dialog.getByText('Task prompt', { selector: 'summary' })
  const details = summary.closest('details')!
  const promptText = details.querySelector('pre')!
  expect(details).not.toHaveAttribute('open')
  expect(promptText).not.toBeVisible()
  await user.click(summary)
  expect(promptText).toBeVisible()
  expect(promptText.textContent).toBe(prompt)
  expect(promptText.querySelector('script')).toBeNull()
  await vi.waitFor(() => expect(dialog.getByTestId('chat-name-preview')).toHaveTextContent('Rerun pi a7f3c2'))
  expect(dialog.getByTestId('task')).toHaveValue(TASK.id)
  expect(dialog.getByTestId('chat-agent')).toHaveValue('pi')
  expect(dialog.getByTestId('chat-model')).toHaveValue('pi-model')
  expect(dialog.getByTestId('chat-thinking')).toHaveValue('minimal')
  expect(dialog.getByTestId('chat-skill')).toHaveValue('')
  expect(dialog.getByTestId('chat-suite')).toHaveValue('')
  expect(dialog.getByRole('combobox', { name: 'Herdr Workspace' })).toHaveValue('default')
  expect(dialog.getByTestId('chat-input')).toHaveValue('历史输入\n第二行')
  await user.selectOptions(dialog.getByTestId('chat-thinking'), 'high')
  taskName = '已分组的 Task'
  act(() => announceGroupChange())
  await dialog.findByRole('option', { name: '已分组的 Task（omp）' })
  expect(dialog.getByTestId('chat-thinking')).toHaveValue('high')
  expect(promptText.textContent).toBe(prompt)
  const submit = dialog.getByTestId('chat-create-submit')
  await vi.waitFor(() => expect(submit).toBeEnabled())
  await user.click(submit)
  expect(await dialog.findByTestId('chat-create-success')).toBeVisible()
  expect(JSON.parse(calls.find(call => call.url === '/api/chats')!.body!)).toEqual({
    zone: 'test/alpha', taskId: TASK.id, chatNo: 'a7f3c2', expectedName: 'Rerun pi a7f3c2',
    chatNameRule: 'Rerun {agent} {chat.no}', input: '历史输入\n第二行', workspaceTarget: 'default',
    agent: 'pi', suite: null, model: 'pi-model', thinking: 'high', skill: null, prompt,
  })
  expect(calls.filter(call => call.url.startsWith('/api/tasks') && call.method !== 'GET')).toEqual([])
  expect(calls.some(call => call.url === '/api/chats/resume')).toBe(false)
})

it('AH07 AH13 Rerun 继承仅启动，参数独立于草稿且不执行失效的初始 Skill', async () => {
  const user = userEvent.setup()
  const { calls } = mockHistoryLaunch({
    sourceTaskId: TASK.id,
    launchOptions: {
      agent: 'omp', zoneId: 'removed/zone', sendInitialMessage: false, skillArgs: '--old  保留',
      trigger: { prompt: '历史固定指示', skill: 'removed-skill' },
    },
  })
  const dialog = await openHistoryRerun(user)
  const send = dialog.getByRole('checkbox', { name: '发送初始指示' })
  expect(send).not.toBeChecked()
  expect(dialog.queryByTestId('chat-skill')).not.toBeInTheDocument()
  expect(dialog.queryByText('Task prompt')).not.toBeInTheDocument()
  expect(dialog.queryByTestId('chat-input')).not.toBeInTheDocument()
  expect(dialog.getByRole('button', { name: '仅启动' })).toBeDisabled()
  await user.selectOptions(dialog.getByTestId('chat-zone'), await dialog.findByRole('option', { name: 'test/alpha' }))
  await vi.waitFor(() => expect(dialog.getByRole('button', { name: '仅启动' })).toBeEnabled())
  await user.click(send)
  expect(dialog.getByRole('button', { name: '创建' })).toBeDisabled()
  expect(dialog.getByTestId('chat-skill')).toHaveValue('removed-skill')
  expect(dialog.getByRole('textbox', { name: 'Skill 参数' })).toHaveValue('--old  保留')
  await user.click(dialog.getByText('Task prompt', { selector: 'summary' }))
  expect(dialog.getByText('历史固定指示', { selector: 'pre' })).toBeVisible()
  await user.type(dialog.getByTestId('chat-input'), '不应发送的本次草稿')
  await user.click(send)
  await user.click(send)
  expect(dialog.getByTestId('chat-input')).toHaveValue('不应发送的本次草稿')
  await user.click(send)
  const start = dialog.getByRole('button', { name: '仅启动' })
  await vi.waitFor(() => expect(start).toBeEnabled())
  await user.click(start)
  expect(await dialog.findByTestId('chat-create-success')).toHaveTextContent('创建成功，无需发送初始指示')
  expect(JSON.parse(calls.find(call => call.url === '/api/chats')!.body!)).toMatchObject({
    zone: 'test/alpha', taskId: TASK.id, sendInitialMessage: false, input: '', skill: 'removed-skill', skillArgs: '--old  保留', prompt: '历史固定指示',
  })
})

it('没有启动快照的历史会话可以手动补齐并创建', async () => {
  const user = userEvent.setup()
  const { calls } = mockHistoryLaunch({ agentType: 'pi', cwd: PREVIEW.zone }, () => [{ ...TASK, prompt: '当前 Task prompt' }])
  const dialog = await openHistoryRerun(user)
  expect(await dialog.findByText('历史记录未保存来源 Task，请选择。')).toBeVisible()
  const task = dialog.getByRole('combobox', { name: 'Task' })
  const zone = dialog.getByRole('combobox', { name: 'zone' })
  const submit = dialog.getByTestId('chat-create-submit')
  expect(task).toHaveValue('')
  expect(zone).toHaveValue('')
  expect(submit).toBeDisabled()
  expect(calls.some(call => call.url === '/api/chats/preview')).toBe(false)
  await user.selectOptions(task, TASK.id)
  expect(submit).toBeDisabled()
  const summary = dialog.getByText('Task prompt', { selector: 'summary' })
  await user.click(summary)
  expect(dialog.getByText('当前 Task prompt', { selector: 'pre' })).toBeVisible()
  await user.selectOptions(zone, await dialog.findByRole('option', { name: 'test/alpha' }))
  await vi.waitFor(() => expect(submit).toBeEnabled())
  await user.click(submit)
  expect(await dialog.findByTestId('chat-create-success')).toBeVisible()
  expect(JSON.parse(calls.find(call => call.url === '/api/chats')!.body!)).toEqual({
    zone: 'test/alpha', taskId: TASK.id, chatNo: 'a7f3c2', expectedName: PREVIEW.name,
    chatNameRule: TASK.chatName, input: '', workspaceTarget: 'current',
    agent: 'omp', suite: null, model: 'default', thinking: 'default', skill: null,
  })
})

// P31: a known source Task is not evidence of its then-current defaults.
it('Rerun requires a fresh Task choice when the record only knows its source', async () => {
  const user = userEvent.setup()
  const { calls } = mockHistoryLaunch({ sourceTaskId: TASK.id }, () => [
    { ...TASK, prompt: '仅属于当前 Task 的指示' },
  ])
  const dialog = await openHistoryRerun(user)
  expect(await dialog.findByText('来源 Task「tpl-1」已记录，但没有可靠发起选项；请为本次发起选择 Task。')).toBeVisible()
  expect(dialog.getByTestId('task')).toHaveValue('')
  expect(dialog.getByTestId('chat-zone')).toHaveValue('')
  expect(dialog.queryByText('Task prompt')).not.toBeInTheDocument()
  expect(calls.some(call => call.url === '/api/chats/preview' || call.url === '/api/chats')).toBe(false)
  await user.selectOptions(dialog.getByTestId('task'), TASK.id)
  await user.click(dialog.getByText('Task prompt'))
  expect(dialog.getByText('仅属于当前 Task 的指示')).toBeVisible()
})

it('来源 Task 删除后可手动补齐，保留空 prompt 与原先的 Retro 选择', async () => {
  const user = userEvent.setup()
  const retro = { chatId: 'retro-source', sessionId: 'retro-native', agentType: 'omp' } as const
  const { calls } = mockHistoryLaunch({
    sourceTaskId: 'deleted-task',
    launchOptions: { agent: 'pi', zoneId: 'test/alpha', chatNameRule: '历史复盘', trigger: { prompt: '' }, retro },
  }, () => [{ ...TASK, prompt: '不应用于本次的 Task prompt' }])
  const dialog = await openHistoryRerun(user)
  expect(await dialog.findByText('来源 Task「deleted-task」不存在或不可选，请选择。')).toBeVisible()
  expect(dialog.getByText('retro-native')).toBeVisible()
  const task = dialog.getByRole('combobox', { name: 'Task' })
  expect(task).toHaveValue('')
  const summary = dialog.getByText('Task prompt', { selector: 'summary' })
  await user.click(summary)
  expect(summary.closest('details')!.querySelector('pre')!.textContent).toBe('')
  await user.selectOptions(task, TASK.id)
  expect(summary.closest('details')!.querySelector('pre')!.textContent).toBe('')
  const submit = dialog.getByTestId('chat-create-submit')
  await vi.waitFor(() => expect(submit).toBeEnabled())
  await user.click(submit)
  expect(await dialog.findByTestId('chat-create-success')).toBeVisible()
  expect(JSON.parse(calls.find(call => call.url === '/api/chats')!.body!)).toMatchObject({
    taskId: TASK.id, zone: 'test/alpha', agent: 'pi', prompt: '', retro, expectedName: '历史复盘',
  })
})

it('Rerun 主动切换 Task 后使用新 Task 的默认值', async () => {
  const user = userEvent.setup()
  const other = { ...TASK, id: 'tpl-2', name: '另一 Task', prompt: '另一 Task 的 prompt' }
  const { calls } = mockHistoryLaunch({
    sourceTaskId: TASK.id,
    launchOptions: { agent: 'pi', zoneId: 'test/alpha', chatNameRule: '历史名称', trigger: { prompt: '历史 prompt' } },
  }, () => [TASK, other])
  const dialog = await openHistoryRerun(user)
  const task = dialog.getByRole('combobox', { name: 'Task' })
  await dialog.findByRole('option', { name: '另一 Task（omp）' })
  expect(task).toHaveValue(TASK.id)
  await user.selectOptions(task, other.id)
  await user.click(dialog.getByText('Task prompt', { selector: 'summary' }))
  expect(dialog.getByText(other.prompt, { selector: 'pre' })).toBeVisible()
  const submit = dialog.getByTestId('chat-create-submit')
  await vi.waitFor(() => expect(submit).toBeEnabled())
  await user.click(submit)
  expect(await dialog.findByTestId('chat-create-success')).toBeVisible()
  const body = JSON.parse(calls.find(call => call.url === '/api/chats')!.body!)
  expect(body).toMatchObject({ taskId: other.id, agent: 'omp', chatNameRule: other.chatName })
  expect(body).not.toHaveProperty('prompt')
})

it('保留不可用的历史选项，修正每项后才允许预览和创建', async () => {
  const user = userEvent.setup()
  const { calls } = mockHistoryLaunch({
    sourceTaskId: TASK.id,
    launchOptions: {
      zoneId: 'removed/zone', agent: 'pi', suite: 'removed-suite',
      trigger: { model: 'removed-model', thinking: 'removed-thinking', skill: 'removed-skill' },
    },
  }, undefined, { ...RERUN_OPTIONS, agents: ['omp'] })
  const dialog = await openHistoryRerun(user)
  const agent = await dialog.findByTestId('chat-agent')
  const zone = dialog.getByTestId('chat-zone')
  const model = dialog.getByTestId('chat-model')
  const skill = dialog.getByTestId('chat-skill')
  const suite = dialog.getByTestId('chat-suite')
  const submit = dialog.getByTestId('chat-create-submit')
  for (const [select, label, value] of [
    [zone, 'removed/zone', 'removed/zone'],
    [agent, 'pi（不可用）', 'pi'],
    [model, 'removed-model（不可用）', 'removed-model'],
    [dialog.getByTestId('chat-thinking'), 'removed-thinking（不可用）', 'removed-thinking'],
    [skill, '/removed-skill（不可用）', 'removed-skill'],
    [suite, 'removed-suite（不可用，保留引用）', 'removed-suite'],
  ] as const) {
    expect(select).toHaveValue(value)
    expect(within(select).getByRole('option', { name: label })).toBeDisabled()
  }
  expect(await dialog.findByText('zone「removed/zone」不可用，请选择已登记 zone。')).toBeVisible()
  expect(submit).toBeDisabled()
  expect(calls.some(call => call.url === '/api/chats/preview' || call.url === '/api/chats')).toBe(false)
  await user.selectOptions(zone, 'test/alpha')
  await user.selectOptions(model, 'default')
  await user.selectOptions(skill, '')
  await user.selectOptions(suite, '')
  expect(dialog.getByRole('alert')).toHaveTextContent('agent「pi」不可用')
  expect(submit).toBeDisabled()
  expect(calls.some(call => call.url === '/api/chats/preview' || call.url === '/api/chats')).toBe(false)
  await user.selectOptions(agent, 'omp')
  await vi.waitFor(() => expect(submit).toBeEnabled())
  await user.click(submit)
  expect(await dialog.findByTestId('chat-create-success')).toBeVisible()
  expect(JSON.parse(calls.find(call => call.url === '/api/chats')!.body!)).toMatchObject({
    zone: 'test/alpha', agent: 'omp', model: 'default', thinking: 'default', skill: null, suite: null,
  })
})

it('复盘没有历史目录时不使用 Task 的默认 zone', async () => {
  const task = { ...TASK, id: 'task-retro', defaultZone: 'test/alpha' }
  const { calls } = mockFetch((url, method) => {
    if (url === '/api/zones' && method === 'GET') {
      return jsonResponse(200, { zones: [{ id: 'test/alpha', path: PREVIEW.zone }] })
    }
    if (url === '/api/tasks' && method === 'GET') {
      return jsonResponse(200, {
        tasks: [task],
        options: { agents: ['omp'], models: ['default'], thinking: { omp: { default: [] }, pi: { default: [] } }, skills: [], suites: [] },
      })
    }
    return jsonResponse(404, { code: 'unknown-endpoint', message: '未知请求' })
  })

  render(<ChatCreationDialog initialTaskId={task.id} retro={{ selector: { chatId: "retro-chat", sessionId: "retro-native", agentType: "omp" }, cwd: null }} onClose={() => {}} />)
  const zone = screen.getByTestId('chat-zone')
  await within(zone).findByRole('option', { name: 'test/alpha' })
  await within(screen.getByTestId('task')).findByRole('option', { name: '审查（omp）' })
  expect(zone).toHaveValue('')
  expect(calls.some(call => call.url === '/api/chats/preview')).toBe(false)
})

it.each(['code-review', ''])('本次 Skill %s 可替换或取消，切换 Task 和重新打开重载默认值', async (choice) => {
  const user = userEvent.setup()
  let savedSkill = 'teach'
  const first = { ...TASK, chatName: '{task.name} · {agent}' }
  const second = { ...first, id: 'tpl-2', name: '另一 Task', agent: 'pi', suite: 'pi-tools', model: 'pi-model', thinking: 'minimal', skill: 'code-review' }
  const { calls } = mockFetch((url, method, body) => {
    if (url === '/api/zones') return jsonResponse(200, { zones: [{ id: 'test/alpha', path: PREVIEW.zone }] })
    if (url === '/api/zones/overview') return jsonResponse(200, { zones: [] })
    if (url === '/api/tasks') return jsonResponse(200, {
      tasks: [{ ...first, skill: savedSkill }, second],
      options: {
        agents: ['omp', 'pi'], models: ['default', 'pi-model'],
        thinking: { omp: { default: [] }, pi: { default: [], 'pi-model': ['minimal'] } }, skills: ['teach', 'code-review'],
        suites: [{ id: 'pi-tools', name: '工具', harness: 'pi', skills: [], extensions: [], prompts: [], codemode: 'on' }],
      },
    })
    if (url === '/api/chats/preview') {
      const { taskId, agent } = JSON.parse(body!)
      const task = taskId === second.id ? second : first
      return jsonResponse(200, { ...PREVIEW, taskId, agent, chatNameRule: task.chatName, taskName: task.name })
    }
    if (url === '/api/chats' && method === 'POST') return jsonResponse(202, creation('succeeded'))
    return jsonResponse(404, {})
  })
  render(<App />)
  let dialog = await openDialog(user, 0)
  let skill = await within(dialog).findByRole('combobox', { name: '初始 Skill' })
  await vi.waitFor(() => expect(skill).toHaveValue('teach'))
  const agent = within(dialog).getByTestId('chat-agent')
  const suite = within(dialog).getByTestId('chat-suite')
  const model = within(dialog).getByTestId('chat-model')
  const thinking = within(dialog).getByTestId('chat-thinking')
  const preview = within(dialog).getByTestId('chat-name-preview')
  const rule = within(dialog).getByRole('textbox', { name: /本次 Chat 名称/ })
  await vi.waitFor(() => expect(preview).toHaveTextContent('审查 · omp'))
  await user.clear(rule)
  await user.paste('本次名称 · {agent}')
  await user.selectOptions(agent, 'pi')
  await vi.waitFor(() => expect(preview).toHaveTextContent('本次名称 · pi'))
  await user.selectOptions(suite, 'pi-tools')
  await user.selectOptions(model, 'pi-model')
  await user.selectOptions(thinking, 'minimal')
  await user.selectOptions(skill, '')
  await user.selectOptions(within(dialog).getByTestId('task'), second.id)
  expect(agent).toHaveValue('pi')
  expect(suite).toHaveValue('pi-tools')
  expect(model).toHaveValue('pi-model')
  expect(thinking).toHaveValue('minimal')
  expect(skill).toHaveValue('code-review')
  await user.selectOptions(within(dialog).getByTestId('task'), TASK.id)
  expect(agent).toHaveValue('omp')
  expect(suite).toHaveValue('')
  expect(model).toHaveValue('default')
  expect(thinking).toHaveValue('default')
  expect(skill).toHaveValue('teach')
  await user.selectOptions(skill, choice)
  await user.type(within(dialog).getByTestId('chat-input'), '本次输入')
  await vi.waitFor(() => expect(within(dialog).getByTestId('chat-create-submit')).toBeEnabled())
  await user.click(within(dialog).getByTestId('chat-create-submit'))
  expect(await within(dialog).findByTestId('chat-create-success')).toBeVisible()
  expect(skill).toBeDisabled()
  const body = JSON.parse(calls.find(call => call.url === '/api/chats')?.body ?? '{}')
  expect(body).toMatchObject({ taskId: TASK.id, skill: choice || null, input: '本次输入' })
  expect(calls.filter(call => call.url.startsWith('/api/tasks') && call.method !== 'GET')).toEqual([])
  await user.click(within(dialog).getByTestId('chat-create-close'))
  savedSkill = 'code-review'
  dialog = await openDialog(user, 0)
  skill = await within(dialog).findByRole('combobox', { name: '初始 Skill' })
  await vi.waitFor(() => expect(skill).toHaveValue('code-review'))
})

it.each(['pi-tools', ''])('切换 agent 保留不兼容的 Suite，显式选择 %s 后才预览和创建', async (choice) => {
  const user = userEvent.setup()
  const task = { ...TASK, chatName: '{task.name} / {agent}', suite: 'omp-tools', model: 'omp-model', thinking: 'high', skill: 'teach' }
  const options = {
    agents: ['omp', 'pi'],
    models: ['default', 'omp-model', 'pi-model'],
    thinking: { omp: { default: [], 'omp-model': ['high'] }, pi: { default: [], 'pi-model': ['minimal'] } },
    skills: ['teach'],
    suites: [
      { id: 'omp-tools', name: '工具', harness: 'omp', skills: [], extensions: [] },
      { id: 'pi-tools', name: '工具', harness: 'pi', skills: [], extensions: [], prompts: [], codemode: 'on' },
    ],
  }
  const { calls } = mockFetch((url, method, body) => {
    if (url === '/api/zones') return jsonResponse(200, { zones: [{ id: 'test/alpha', path: PREVIEW.zone }] })
    if (url === '/api/tasks') return jsonResponse(200, { tasks: [task], options })
    if (url === '/api/chats/preview') {
      const { agent } = JSON.parse(body!)
      return jsonResponse(200, { ...PREVIEW, agent, chatNameRule: task.chatName })
    }
    if (url === '/api/chats' && method === 'POST') return jsonResponse(202, creation('succeeded'))
    return jsonResponse(404, {})
  })
  render(<ChatCreationDialog zone="test/alpha" onClose={() => {}} />)
  const preview = screen.getByTestId('chat-name-preview')
  await vi.waitFor(() => expect(preview).toHaveTextContent('审查 / omp'))
  const agent = screen.getByTestId('chat-agent')
  const suite = screen.getByTestId('chat-suite')
  const model = screen.getByTestId('chat-model')
  const thinking = screen.getByTestId('chat-thinking')
  const skill = screen.getByRole('combobox', { name: '初始 Skill' })
  const submit = screen.getByTestId('chat-create-submit')
  expect(agent).toHaveValue('omp')
  expect(suite).toHaveValue('omp-tools')
  expect(model).toHaveValue('omp-model')
  expect(thinking).toHaveValue('high')

  await user.selectOptions(agent, 'pi')
  expect(model).toHaveValue('default')
  expect(thinking).toHaveValue('default')
  expect(skill).toHaveValue('teach')
  expect(suite).toHaveValue('omp-tools')
  expect(within(suite).getByRole('option', { name: /保留引用/ })).toBeDisabled()
  expect(screen.getByTestId('chat-suite-issue')).toHaveTextContent('不适用于 pi')
  expect(preview).toHaveAttribute('data-state', 'unavailable')
  expect(submit).toBeDisabled()
  expect(calls.filter(call => call.url === '/api/chats/preview').map(call => JSON.parse(call.body!))).toEqual([
    { zone: 'test/alpha', taskId: TASK.id, agent: 'omp', suite: 'omp-tools' },
  ])
  expect(calls.some(call => call.url === '/api/chats')).toBe(false)

  await user.selectOptions(suite, choice)
  await vi.waitFor(() => expect(preview).toHaveTextContent('审查 / pi'))
  expect(within(model).queryByRole('option', { name: 'omp-model' })).toBeNull()
  await user.selectOptions(model, 'pi-model')
  await user.selectOptions(thinking, 'minimal')
  await user.click(submit)
  expect(await screen.findByTestId('chat-create-success')).toBeVisible()
  expect(JSON.parse(calls.filter(call => call.url === '/api/chats/preview').at(-1)!.body!)).toEqual({
    zone: 'test/alpha', taskId: TASK.id, agent: 'pi', suite: choice || null,
  })
  expect(JSON.parse(calls.find(call => call.url === '/api/chats')!.body!)).toMatchObject({
    taskId: TASK.id, agent: 'pi', suite: choice || null, model: 'pi-model', thinking: 'minimal', skill: 'teach', expectedName: '审查 / pi',
  })
  expect(calls.filter(call => call.url.startsWith('/api/tasks') && call.method !== 'GET')).toEqual([])
})

describe('从 zone 发起 Chat：名称预览与阶段', () => {
  it.each([
    { label: '空白规则', chatNameRule: '   ', taskName: '审查' },
    { label: '多行规则', chatNameRule: '第一行\n第二行', taskName: '审查' },
    { label: '空白渲染结果', chatNameRule: '{task.name}', taskName: '   ' },
    { label: '多行渲染结果', chatNameRule: '{task.name}', taskName: '第一行\n第二行' },
  ])('$label 禁止提交且不发送创建请求', async ({ chatNameRule, taskName }) => {
    const user = userEvent.setup()
    const { calls } = mockFetch((url) => {
      if (url === '/api/zones') return jsonResponse(200, { zones: [{ id: 'test/alpha', path: 'C:\\work\\alpha' }] })
      if (url === '/api/tasks') return jsonResponse(200, { tasks: [TASK], options: { agents: ['omp'], models: ['default'], thinking: { omp: { default: [] }, pi: { default: [] } }, skills: [], suites: [] } })
      if (url === '/api/chats/preview') return jsonResponse(200, { ...PREVIEW, chatNameRule, taskName })
      return jsonResponse(404, { code: 'unknown-endpoint', message: '未知请求' })
    })
    render(<ChatCreationDialog zone="test/alpha" onClose={() => {}} />)
    expect(await screen.findByRole('alert')).toHaveTextContent('名称必须是非空单行文字。')
    expect(screen.getByTestId('chat-create-submit')).toBeDisabled()
    await user.click(screen.getByTestId('chat-create-submit'))
    expect(calls.some((call) => call.url === '/api/chats')).toBe(false)
  })

  it('从 zone 行发起 Chat，弹窗绑定所选 zone，名称规则仅本地编辑并实时预览', async () => {
    const user = userEvent.setup()
    const { calls } = mockFetch((url, method) => {
      if (url === '/api/zones' && method === 'GET') {
        return jsonResponse(200, {
          zones: [{ id: 'test/alpha', path: 'C:\\work\\alpha' }, { id: 'test/beta', path: 'D:\\work\\beta' }],
        })
      }
      if (url === '/api/zones/overview' && method === 'GET') {
        return jsonResponse(200, { zones: [] })
      }
      if (url === '/api/tasks' && method === 'GET') {
        return jsonResponse(200, {
          tasks: [{ ...TASK, defaultZone: 'test/alpha' }],
          options: { agents: ['omp', 'pi'], models: ['default'], thinking: { omp: { default: [] }, pi: { default: [] } }, skills: [], suites: [] },
        })
      }
      if (url === '/api/chats/preview' && method === 'POST') {
        return jsonResponse(200, PREVIEW)
      }
      return jsonResponse(404, { code: 'unknown-endpoint', message: '未知请求' })
    })

    render(<App />)
    await user.click(screen.getByTestId('tab-files'))
    const list = await screen.findByTestId('zone-list')
    const rows = within(list).getAllByTestId('zone-item')

    await user.click(within(rows[1]).getByTestId('zone-create-chat'))
    const dialog = screen.getByTestId('chat-creation-dialog')
    expect(within(dialog).getByTestId('chat-zone')).toHaveValue('test/beta')

    const preview = await within(dialog).findByTestId('chat-name-preview')
    await vi.waitFor(() => expect(preview).toHaveTextContent(PREVIEW.name))
    expect(within(dialog).getByTestId('chat-zone')).toHaveValue('test/beta')
    const rule = within(dialog).getByRole('textbox', { name: '本次 Chat 名称（可编辑规则）' })
    expect(rule).toHaveValue(TASK.chatName)
    const requestCount = calls.length
    await user.clear(rule)
    expect(within(dialog).getByTestId('chat-create-submit')).toBeDisabled()
    expect(within(dialog).getByRole('alert')).toHaveTextContent('名称必须是非空单行文字。')
    await user.paste('  {zone.name} / 发布 / {agent} / {chat.no} / {unknown}  ')
    expect(preview.textContent).toBe('  alpha / 发布 / omp / a7f3c2 / {unknown}  ')
    expect(within(dialog).getByTestId('chat-create-submit')).toBeEnabled()
    expect(calls).toHaveLength(requestCount)
    expect(TASK.chatName).toBe(PREVIEW.chatNameRule)

    const previewCall = calls.find((call) => call.url === '/api/chats/preview')
    expect(previewCall?.method).toBe('POST')
    expect(JSON.parse(previewCall?.body ?? '{}')).toEqual({
      zone: 'test/beta',
      taskId: 'tpl-1',
      agent: 'omp',
      suite: null,
    })
  })

  it('切换 Task 重置规则，使用真实上下文和稳定标识提交本次编辑，拒绝后可重试', async () => {
    const user = userEvent.setup()
    const second = { ...TASK, id: 'tpl-2', name: '发布', agent: 'pi', chatName: '{task.name}/{zone.name}/{chat.no}' }
    const secondPreview = { ...PREVIEW, taskId: second.id, taskName: second.name, agent: second.agent, chatNameRule: second.chatName, zoneName: '实际目录', chatNo: 'b8c9d0', name: '发布/实际目录/b8c9d0' }
    let attempts = 0
    const { calls } = mockFetch((url, method, body) => {
      if (url === '/api/zones') return jsonResponse(200, { zones: [{ id: 'test/alpha', path: PREVIEW.zone }] })
      if (url === '/api/zones/overview') return jsonResponse(200, { zones: [] })
      if (url === '/api/tasks') return jsonResponse(200, { tasks: [TASK, second], options: { agents: ['omp', 'pi'], models: ['default'], thinking: { omp: { default: [] }, pi: { default: [] } }, skills: [], suites: [] } })
      if (url === '/api/chats/preview') return jsonResponse(200, JSON.parse(body ?? '{}').taskId === second.id ? secondPreview : PREVIEW)
      if (url === '/api/chats' && method === 'POST') {
        attempts += 1
        return attempts === 1
          ? jsonResponse(409, { code: 'name-conflict', message: '名称已过期，请重试。' })
          : jsonResponse(202, creation('succeeded'))
      }
      return jsonResponse(404, { code: 'unknown-endpoint', message: '未知请求' })
    })
    render(<App />)
    const dialog = await openDialog(user, 0)
    const rule = within(dialog).getByRole('textbox', { name: '本次 Chat 名称（可编辑规则）' })
    await vi.waitFor(() => expect(rule).toHaveValue(TASK.chatName))
    await user.clear(rule)
    await user.paste('临时名称')
    await user.selectOptions(within(dialog).getByTestId('task'), second.id)
    await vi.waitFor(() => expect(rule).toHaveValue(second.chatName))
    expect(within(dialog).getByTestId('chat-name-preview').textContent).toBe(secondPreview.name)
    const requestCount = calls.length
    await user.clear(rule)
    await user.paste('  {zone.name} / {agent} / {chat.no} / {unknown}  ')
    expect(calls).toHaveLength(requestCount)
    const submit = within(dialog).getByTestId('chat-create-submit')
    await user.click(submit)
    expect(JSON.parse(calls.find((call) => call.url === '/api/chats')?.body ?? '{}')).toEqual({
      zone: 'test/alpha', taskId: second.id, chatNo: secondPreview.chatNo,
      chatNameRule: '  {zone.name} / {agent} / {chat.no} / {unknown}  ',
      expectedName: '  实际目录 / pi / b8c9d0 / {unknown}  ', input: '', workspaceTarget: 'current',
      agent: 'pi', suite: null, model: 'default', thinking: 'default', skill: null,
    })
    expect(await within(dialog).findByTestId('chat-request-error')).toHaveTextContent('名称已过期')
    await vi.waitFor(() => expect(rule).toHaveValue(second.chatName))
    expect(rule).toBeEnabled()
    await user.click(submit)
    expect(await within(dialog).findByTestId('chat-create-success')).toBeVisible()
    expect(rule).toBeDisabled()
    expect(calls.filter((call) => call.url === '/api/chats/preview')).toHaveLength(3)
    expect(calls.filter((call) => call.url === '/api/tasks')).toHaveLength(1)
  })

  it('接受后分别呈现正在启动与正在提交，两者确认后才显示成功并保留在弹窗', async () => {
    const user = userEvent.setup()
    let polls = 0
    const { calls } = mockFetch((url, method) => {
      if (url === '/api/zones' && method === 'GET') {
        return jsonResponse(200, { zones: [{ id: 'test/alpha', path: 'C:\\work\\alpha' }] })
      }
      if (url === '/api/zones/overview' && method === 'GET') {
        return jsonResponse(200, { zones: [] })
      }
      if (url === '/api/tasks' && method === 'GET') {
        return jsonResponse(200, {
          tasks: [TASK],
          options: { agents: ['omp'], models: ['default'], thinking: { omp: { default: [] }, pi: { default: [] } }, skills: [], suites: [] },
        })
      }
      if (url === '/api/chats/preview' && method === 'POST') {
        return jsonResponse(200, PREVIEW)
      }
      if (url === '/api/chats' && method === 'POST') {
        return jsonResponse(202, creation('starting'))
      }
      if (url === '/api/chats/bc-1' && method === 'GET') {
        polls += 1
        return jsonResponse(
          200,
          polls === 1
            ? creation('submitting')
            : creation('succeeded', {
                tabId: 'w-target:t9',
                paneId: 'w-target:p9',
                agentName: 'chat-000000000009',
              }),
        )
      }
      return jsonResponse(404, { code: 'unknown-endpoint', message: '未知请求' })
    })

    render(<App />)
    const dialog = await openDialog(user, 0)
    await user.type(within(dialog).getByTestId('chat-input'), '检查登录逻辑')
    await vi.waitFor(() =>
      expect(within(dialog).getByTestId('chat-name-preview')).toHaveTextContent(PREVIEW.name),
    )
    await user.click(within(dialog).getByTestId('chat-create-submit'))

    expect(await within(dialog).findByText('正在启动')).toBeVisible()
    expect(await within(dialog).findByText('正在提交初始指示')).toBeVisible()
    expect(
      await within(dialog).findByText('创建成功，初始指示已提交'),
    ).toBeVisible()
    expect(within(dialog).getByTestId('chat-result-tab')).toHaveTextContent('w-target:t9')
    expect(within(dialog).getByTestId('chat-result-pane')).toHaveTextContent('w-target:p9')

    // 结果留在创建弹窗，文件列表仍是当前 tab；只有用户关闭才收起。
    expect(screen.getByTestId('tab-files')).toHaveAttribute('aria-selected', 'true')
    expect(screen.getByTestId('chat-creation-dialog')).toBeVisible()
    await user.click(within(dialog).getByTestId('chat-create-close'))
    expect(screen.queryByTestId('chat-creation-dialog')).toBeNull()

    const createCall = calls.find((call) => call.url === '/api/chats')
    const body = JSON.parse(createCall?.body ?? '{}')
    expect(body).toEqual({
      zone: 'test/alpha',
      taskId: 'tpl-1',
      chatNo: PREVIEW.chatNo,
      expectedName: PREVIEW.name,
      chatNameRule: PREVIEW.chatNameRule,
      input: '检查登录逻辑',
      workspaceTarget: 'current', agent: 'omp', suite: null, model: 'default', thinking: 'default', skill: null,
    })
    expect(body).not.toHaveProperty('workspace')
  })

  it('Workspace 每次打开初始为当前，选择随创建发送，并在提交和结果期间锁定', async () => {
    const user = userEvent.setup()
    let resolveCreate!: (response: Response) => void
    const createResponse = new Promise<Response>((resolve) => {
      resolveCreate = resolve
    })
    const { calls } = mockFetch((url, method) => {
      if (url === '/api/zones' && method === 'GET') {
        return jsonResponse(200, { zones: [{ id: 'test/alpha', path: PREVIEW.zone }] })
      }
      if (url === '/api/zones/overview' && method === 'GET') {
        return jsonResponse(200, { zones: [] })
      }
      if (url === '/api/tasks' && method === 'GET') {
        return jsonResponse(200, {
          tasks: [TASK],
          options: { agents: ['omp'], models: ['default'], thinking: { omp: { default: [] }, pi: { default: [] } }, skills: [], suites: [] },
        })
      }
      if (url === '/api/chats/preview' && method === 'POST') {
        return jsonResponse(200, PREVIEW)
      }
      if (url === '/api/chats' && method === 'POST') return createResponse
      if (url === '/api/chats/bc-1' && method === 'GET') {
        return jsonResponse(200, creation('succeeded'))
      }
      return jsonResponse(404, { code: 'unknown-endpoint', message: '未知请求' })
    })

    render(<App />)
    let dialog = await openDialog(user, 0)
    let workspace = within(dialog).getByRole('combobox', { name: 'Herdr Workspace' })
    expect(workspace).toHaveValue('current')
    expect(workspace).toHaveAccessibleDescription(/当前按 zone 目录名匹配/)
    await user.selectOptions(workspace, 'default')
    await user.click(within(dialog).getByTestId('chat-create-close'))

    dialog = await openDialog(user, 0)
    workspace = within(dialog).getByRole('combobox', { name: 'Herdr Workspace' })
    expect(workspace).toHaveValue('current')
    await user.selectOptions(workspace, 'current')
    await vi.waitFor(() =>
      expect(within(dialog).getByTestId('chat-name-preview')).toHaveTextContent(PREVIEW.name),
    )
    await user.click(within(dialog).getByTestId('chat-create-submit'))
    expect(workspace).toBeDisabled()
    expect(within(dialog).getByRole('textbox', { name: /本次 Chat 名称/ })).toBeDisabled()
    expect(within(dialog).getByTestId('task')).toBeDisabled()
    expect(within(dialog).getByTestId('chat-input')).toBeDisabled()
    expect(workspace).toHaveValue('current')
    expect(JSON.parse(calls.find((call) => call.url === '/api/chats')?.body ?? '{}')).toEqual({
      zone: 'test/alpha',
      taskId: PREVIEW.taskId,
      chatNo: PREVIEW.chatNo,
      expectedName: PREVIEW.name,
      chatNameRule: PREVIEW.chatNameRule,
      input: '',
      workspaceTarget: 'current', agent: 'omp', suite: null, model: 'default', thinking: 'default', skill: null,
    })

    resolveCreate(jsonResponse(202, creation('starting')))
    expect(await within(dialog).findByText('正在启动')).toBeVisible()
    expect(workspace).toBeDisabled()
    expect(within(dialog).getByRole('textbox', { name: /本次 Chat 名称/ })).toBeDisabled()
    expect(await within(dialog).findByText('创建成功，初始指示已提交')).toBeVisible()
    expect(workspace).toBeDisabled()
    expect(within(dialog).getByRole('textbox', { name: /本次 Chat 名称/ })).toBeDisabled()
    await user.click(within(dialog).getByTestId('chat-create-close'))
    dialog = await openDialog(user, 0)
    expect(within(dialog).getByRole('combobox', { name: 'Herdr Workspace' })).toHaveValue('current')
  })

  it.each([
    ['workspace-not-found', 'current'],
    ['workspace-ambiguous', 'default'],
    ['herdr-command-failed', 'default'],
  ] as const)('Workspace 查询失败 %s 后保留表单并允许主动重试到 %s', async (code, target) => {
    const user = userEvent.setup()
    let attempts = 0
    let resolveRetry!: (response: Response) => void
    const retryResponse = new Promise<Response>((resolve) => { resolveRetry = resolve })
    const { calls } = mockFetch((url, method) => {
      if (url === '/api/zones') return jsonResponse(200, { zones: [{ id: 'test/alpha', path: 'C:\\work\\alpha' }] })
      if (url === '/api/tasks') {
        return jsonResponse(200, {
          tasks: [TASK],
          options: { agents: ['omp'], models: ['default'], thinking: { omp: { default: [] }, pi: { default: [] } }, skills: [], suites: [] },
        })
      }
      if (url === '/api/chats/preview') return jsonResponse(200, PREVIEW)
      if (url === '/api/chats' && method === 'POST') {
        attempts += 1
        return attempts === 1 ? jsonResponse(202, creation('starting')) : retryResponse
      }
      if (url === '/api/chats/bc-1') {
        return jsonResponse(200, creation('failed', {
          failure: { stage: 'workspace', code, message: 'Workspace 查询失败' },
        }))
      }
      if (url === '/api/chats/bc-2') {
        return jsonResponse(200, creation('succeeded', { id: 'bc-2' }))
      }
      return jsonResponse(404, {})
    })
    render(<ChatCreationDialog zone="test/alpha" onClose={() => {}} />)
    const dialog = screen.getByTestId('chat-creation-dialog')
    const rule = within(dialog).getByRole('textbox', { name: /本次 Chat 名称/ })
    const input = within(dialog).getByTestId('chat-input')
    const workspace = within(dialog).getByRole('combobox', { name: 'Herdr Workspace' })
    const submit = within(dialog).getByTestId('chat-create-submit')
    await vi.waitFor(() => expect(submit).toBeEnabled())
    await user.type(input, '保留我的初始指示')
    await user.clear(rule)
    await user.type(rule, '保留名称 {{chat.no}')
    const expectedRule = '保留名称 {chat.no}'
    const expectedName = '保留名称 a7f3c2'
    expect(rule).toHaveValue(expectedRule)
    await user.click(submit)
    expect(await within(dialog).findByTestId('chat-create-failure')).toHaveTextContent('查找 Workspace')
    expect(submit).toBeEnabled()
    expect(workspace).toBeEnabled()
    expect(rule).toBeEnabled()
    expect(input).toBeEnabled()
    expect(within(dialog).getByTestId('task')).toBeEnabled()
    expect(within(dialog).getByTestId('task')).toHaveValue(TASK.id)
    expect(input).toHaveValue('保留我的初始指示')
    expect(rule).toHaveValue(expectedRule)
    expect(within(dialog).getByTestId('chat-name-preview')).toHaveTextContent(expectedName)
    expect(attempts).toBe(1)
    if (target !== 'current') await user.selectOptions(workspace, target)
    await user.dblClick(submit)
    expect(attempts).toBe(2)
    expect(submit).toBeDisabled()
    expect(workspace).toBeDisabled()
    resolveRetry(jsonResponse(202, creation('starting', { id: 'bc-2' })))
    expect(await within(dialog).findByText('正在启动')).toBeVisible()
    expect(submit).toBeDisabled()
    expect(await within(dialog).findByTestId('chat-create-success')).toBeVisible()
    const bodies = calls.filter((call) => call.url === '/api/chats').map((call) => JSON.parse(call.body ?? '{}'))
    expect(bodies).toEqual([
      { zone: 'test/alpha', taskId: TASK.id, chatNo: PREVIEW.chatNo,
        expectedName, chatNameRule: expectedRule, input: '保留我的初始指示', workspaceTarget: 'current', agent: 'omp', suite: null, model: 'default', thinking: 'default', skill: null },
      { zone: 'test/alpha', taskId: TASK.id, chatNo: PREVIEW.chatNo,
        expectedName, chatNameRule: expectedRule, input: '保留我的初始指示', workspaceTarget: target, agent: 'omp', suite: null, model: 'default', thinking: 'default', skill: null },
    ])
    expect(calls.filter((call) => call.url === '/api/chats/preview')).toHaveLength(1)
  })

  it.each(['tab', 'start', 'submit'])('%s 阶段失败仍锁定表单且不能重复创建', async (stage) => {
    const user = userEvent.setup()
    const { calls } = mockCreationFailure(creation('failed', {
      failure: { stage, code: 'herdr-command-failed', message: '保留失败现场' },
    }))
    render(<App />)
    const dialog = await submitCreation(user)
    await within(dialog).findByTestId('chat-create-failure')
    for (const control of [
      within(dialog).getByTestId('chat-create-submit'),
      within(dialog).getByTestId('task'),
      within(dialog).getByTestId('chat-input'),
      within(dialog).getByRole('textbox', { name: /本次 Chat 名称/ }),
      within(dialog).getByRole('combobox', { name: 'Herdr Workspace' }),
    ]) expect(control).toBeDisabled()
    await user.click(within(dialog).getByTestId('chat-create-submit'))
    expect(calls.filter((call) => call.url === '/api/chats')).toHaveLength(1)
  })

  it('就绪或提交任一失败都不显示成功，并保留已知定位信息', async () => {
    const user = userEvent.setup()
    mockFetch((url, method) => {
      if (url === '/api/zones' && method === 'GET') {
        return jsonResponse(200, { zones: [{ id: 'test/alpha', path: 'C:\\work\\alpha' }] })
      }
      if (url === '/api/zones/overview' && method === 'GET') {
        return jsonResponse(200, { zones: [] })
      }
      if (url === '/api/tasks' && method === 'GET') {
        return jsonResponse(200, {
          tasks: [TASK],
          options: { agents: ['omp'], models: ['default'], thinking: { omp: { default: [] }, pi: { default: [] } }, skills: [], suites: [] },
        })
      }
      if (url === '/api/chats/preview' && method === 'POST') {
        return jsonResponse(200, PREVIEW)
      }
      if (url === '/api/chats' && method === 'POST') {
        return jsonResponse(202, creation('starting'))
      }
      if (url === '/api/chats/bc-1' && method === 'GET') {
        return jsonResponse(
          200,
          creation('failed', {
            tabId: 'w-target:t9',
            paneId: 'w-target:p9',
            failure: {
              stage: 'start',
              code: 'herdr-command-failed',
              message: 'agent 没有在时限内就绪。',
            },
          }),
        )
      }
      return jsonResponse(404, { code: 'unknown-endpoint', message: '未知请求' })
    })

    render(<App />)
    const dialog = await openDialog(user, 0)
    await vi.waitFor(() =>
      expect(within(dialog).getByTestId('chat-name-preview')).toHaveTextContent(PREVIEW.name),
    )
    await user.click(within(dialog).getByTestId('chat-create-submit'))

    const failure = await within(dialog).findByTestId('chat-create-failure')
    expect(failure).toHaveTextContent('启动 agent')
    expect(failure).toHaveTextContent('agent 没有在时限内就绪。')
    expect(within(dialog).getByRole('combobox', { name: 'Herdr Workspace' })).toBeDisabled()
    expect(within(dialog).queryByTestId('chat-create-success')).toBeNull()
    expect(within(dialog).getByTestId('chat-result-tab')).toHaveTextContent('w-target:t9')
    expect(within(dialog).getByTestId('chat-result-pane')).toHaveTextContent('w-target:p9')
    expect(screen.getByTestId('tab-files')).toHaveAttribute('aria-selected', 'true')
  })

  it('AH07 空正文仍可启动，成功时明确无需发送', async () => {
    const user = userEvent.setup()
    const { calls } = mockFetch((url, method) => {
      if (url === '/api/zones' && method === 'GET') {
        return jsonResponse(200, { zones: [{ id: 'test/alpha', path: 'C:\\work\\alpha' }] })
      }
      if (url === '/api/zones/overview' && method === 'GET') {
        return jsonResponse(200, { zones: [] })
      }
      if (url === '/api/tasks' && method === 'GET') {
        return jsonResponse(200, {
          tasks: [TASK],
          options: { agents: ['omp'], models: ['default'], thinking: { omp: { default: [] }, pi: { default: [] } }, skills: [], suites: [] },
        })
      }
      if (url === '/api/chats/preview' && method === 'POST') {
        return jsonResponse(200, PREVIEW)
      }
      if (url === '/api/chats' && method === 'POST') {
        return jsonResponse(202, creation('starting'))
      }
      if (url === '/api/chats/bc-1' && method === 'GET') {
        return jsonResponse(
          200,
          creation('succeeded', { agentStartOutcome: 'started', chatId: 'online', inputSubmitted: false }),
        )
      }
      return jsonResponse(404, { code: 'unknown-endpoint', message: '未知请求' })
    })

    render(<App />)
    const dialog = await openDialog(user, 0)
    await vi.waitFor(() =>
      expect(within(dialog).getByTestId('chat-name-preview')).toHaveTextContent(PREVIEW.name),
    )
    expect(within(dialog).getByTestId('chat-input')).toHaveValue('')
    await user.click(within(dialog).getByTestId('chat-create-submit'))

    expect(await within(dialog).findByTestId('chat-create-success')).toHaveTextContent('无需发送初始指示')
    expect(within(dialog).queryByTestId('chat-create-failure')).toBeNull()
    const createCall = calls.find(
      (call) => call.url === '/api/chats' && call.method === 'POST',
    )
    const body = JSON.parse(createCall?.body ?? '{}')
    expect(body.input).toBe('')
    expect(body).not.toHaveProperty('workspace')
  })

  it('保留未确认接入的启动目标，不宣称创建成功', async () => {
    const user = userEvent.setup()
    mockCreationFailure(creation('failed', {
      tabId: 'w-target:t9',
      paneId: 'w-target:p9',
      agentStartOutcome: 'started',
      inputOutcome: 'not-submitted',
      failure: { stage: 'start', code: 'herdr-timeout', message: '未收到 Chat 接入确认。' },
    }))

    render(<App />)
    const dialog = within(await submitCreation(user))
    // Page + HTTP seam (P45): a terminal alone cannot establish either fact.
    expect(await dialog.findByTestId('chat-create-failure')).toHaveTextContent('初始指示尚未提交；不会自动重发')
    const facts = within(dialog.getByTestId('chat-result'))
    expect(facts.getByText('agent 已启动', { exact: true })).toBeVisible()
    expect(facts.getByText('Chat 接入未确认', { exact: true })).toBeVisible()
    expect(facts.getByText('初始指示未提交', { exact: true })).toBeVisible()
    expect(dialog.getByTestId('chat-result-pane')).toHaveTextContent('w-target:p9')
    expect(dialog.queryByTestId('chat-create-success')).not.toBeInTheDocument()
  })

  it('AH07 AH13 接入后明确拒绝初始 Skill，说明原因且不会自动重发', async () => {
    const user = userEvent.setup()
    mockCreationFailure(
      creation('failed', {
        tabId: 'w-target:t9',
        paneId: 'w-target:p9',
        agentName: 'chat-000000000009',
        chatId: 'connected', agentStartOutcome: 'started', inputOutcome: 'rejected',
        failure: {
          stage: 'submit',
          code: 'initial-input-rejected',
          message: '缺少 Skill 授权',
        },
      }),
    )

    render(<App />)
    const dialog = await submitCreation(user)

    const failure = await within(dialog).findByTestId('chat-create-failure')
    expect(failure).toHaveTextContent('提交初始指示')
    expect(failure).toHaveTextContent('缺少 Skill 授权')
    expect(failure).toHaveTextContent('不会自动重发')
    expect(within(dialog).getByTestId('chat-result')).toHaveTextContent('初始指示被拒绝')
    expect(failure).not.toHaveTextContent('投递结果未确认')
    expect(within(dialog).queryByTestId('chat-create-success')).toBeNull()
    expect(within(dialog).getByTestId('chat-result-tab')).toHaveTextContent('w-target:t9')
    expect(within(dialog).getByTestId('chat-result-pane')).toHaveTextContent('w-target:p9')
    expect(within(dialog).getByTestId('chat-result-agent')).toHaveTextContent(
      'chat-000000000009',
    )
    expect(screen.getByTestId('tab-files')).toHaveAttribute('aria-selected', 'true')
  })

  it('AH07 AH13 改选 Space 后投递超时，仍显示实际位置，不宣称未发送或创建成功', async () => {
    const user = userEvent.setup()
    mockCreationFailure(
      creation('failed', {
        workspace: {
          id: 'space-shared',
          label: '共享空间',
          kind: 'Space',
          degradation: { reason: '找不到 alpha', strategy: '改选唯一默认 Space' },
        },
        tabId: 'w-target:t9',
        paneId: 'w-target:p9',
        inputOutcome: 'unknown',
        failure: {
          stage: 'submit',
          code: 'herdr-timeout',
          message:
            'agent 已就绪；初始指示的投递结果未确认，不能据此断定未发送。Tab、Pane 与 agent 已保留。',
        },
      }),
    )

    render(<App />)
    const dialog = await submitCreation(user)

    const failure = await within(dialog).findByTestId('chat-create-failure')
    expect(failure).toHaveTextContent('提交初始指示')
    expect(failure).toHaveTextContent(
      '现场已存在：agent 已就绪；初始指示的投递结果未确认，可能已发送；不会自动重发。',
    )
    expect(failure).not.toHaveTextContent('确定未发送')
    const result = within(within(dialog).getByTestId('chat-result'))
    expect(result.getByText(/共享空间.*space-shared/)).toBeVisible()
    expect(result.getByText(/alpha.*改选唯一默认 Space/)).toBeVisible()
    expect(within(dialog).queryByTestId('chat-create-success')).toBeNull()
    expect(within(dialog).getByTestId('chat-result-tab')).toHaveTextContent('w-target:t9')
    expect(within(dialog).getByTestId('chat-result-pane')).toHaveTextContent('w-target:p9')
    expect(screen.getByTestId('tab-files')).toHaveAttribute('aria-selected', 'true')
  })
})
