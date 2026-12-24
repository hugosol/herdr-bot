import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { RunLaunchForm } from '../../src/workflow/launch/RunLaunchForm'

const file = 'review.json'
const props = { file, onClose: vi.fn(), onConsoleLaunched: vi.fn() }
const previewUrl = `/api/scheduler/maps/${file}/launch-preview`
const receiptUrl = '/api/workflow/launches/owned-preview'
const preview = { previewId: 'owned-preview', title: '确认 Map 发起', message: '隔离执行', expiresAt: null }
const consoleLaunch = { kind: 'console', agent: { agentId: 'owned-agent', runId: 'owned-process', conversationId: 7, name: 'Manager', model: 'fixture/model', thinking: 'off', status: 'ready' } }

function serve() {
  const manager = { id: 'manager', taskType: 'manager', name: 'Reviewer', harness: 'pi-durable', model: 'default', thinking: 'default', skill: null, prompt: '原始规则' }
  const current = { title: '审批流程', variables: [{ id: 'document', description: '原说明' }], default_manager_task_id: manager.id, default_dock: 'work',
    inputs: { brief: { mode: 'text', variable: 'document', required: true } } }
  const launch = vi.fn().mockImplementation(async (url: string) => Response.json(url === previewUrl ? preview : consoleLaunch))
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    if (url === '/api/tasks') return Response.json({ tasks: [manager], options: { harnesses: ['pi-durable'], models: ['default'], thinking: {}, skills: [], suites: [] } })
    if (url === '/api/docks') return Response.json({ docks: [{ id: 'work', path: 'C:/work' }] })
    if (url === `/api/scheduler/maps/${file}/inputs`) {
      const { title, ...rules } = current
      return Response.json({ ...rules, revision: { file, original: JSON.stringify({ title, ...rules }) } })
    }
    return launch(url, init)
  })
  return { launch, current, manager }
}

async function open() {
  const view = render(<RunLaunchForm {...props} />)
  const submit = screen.getByRole('button', { name: '确认发起' })
  await waitFor(() => expect(submit).toBeEnabled())
  return { ...view, submit }
}

afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals(); vi.clearAllMocks(); localStorage.clear() })

it('keeps an open draft for a day and opens the manager once after a double click', async () => {
  const user = userEvent.setup()
  const { launch } = serve()
  const { submit } = await open()
  await user.type(screen.getByRole('textbox', { name: '文本输入 brief' }), 'original')
  vi.setSystemTime(Date.now() + 24 * 60 * 60 * 1000)
  expect(screen.getByRole('textbox', { name: '文本输入 brief' })).toHaveValue('original')
  expect(launch).not.toHaveBeenCalled()
  await user.dblClick(submit)
  await waitFor(() => expect(props.onConsoleLaunched).toHaveBeenCalledWith(consoleLaunch.agent))
  expect(props.onConsoleLaunched).toHaveBeenCalledOnce()
  expect(launch.mock.calls.map(([url]) => url)).toEqual([previewUrl, receiptUrl + '/commit'])
  expect(launch).toHaveBeenCalledWith(receiptUrl + '/commit', expect.objectContaining({ method: 'POST', body: JSON.stringify({ approved: true }) }))
})

it.each(['escape', '关闭', '取消'])('cancels without submitting on %s', async action => {
  const user = userEvent.setup()
  const { launch } = serve()
  await open()
  await user.type(screen.getByRole('textbox', { name: '快捷标题' }), '已取消')
  if (action === 'escape') fireEvent(screen.getByRole('dialog'), new Event('cancel', { cancelable: true }))
  else await user.click(screen.getByRole('button', { name: action }))
  expect(props.onClose).toHaveBeenCalledOnce()
  expect(launch).not.toHaveBeenCalled()
})

it('locks the quick title while submitting and restores the draft after rejection', async () => {
  const user = userEvent.setup()
  const { launch } = serve()
  const pending = Promise.withResolvers<Response>()
  launch.mockReturnValueOnce(pending.promise)
  const { submit } = await open()
  const title = screen.getByRole('textbox', { name: '快捷标题' })
  await user.type(title, '复审')
  await user.click(submit)
  expect(title).toBeDisabled()
  pending.resolve(Response.json({ code: 'run-preflight-rejected', message: '预检失败' }, { status: 400 }))
  expect(await screen.findByRole('alert')).toHaveTextContent('预检失败')
  expect(title).toBeEnabled()
  expect(title).toHaveValue('复审')
  expect(screen.getByText('审批流程 · 复审')).toBeVisible()
})

it('keeps only the submitted identity across refresh and queries it until the original manager is found', async () => {
  const user = userEvent.setup()
  const { launch } = serve()
  launch.mockResolvedValueOnce(Response.json(preview)).mockRejectedValueOnce(new TypeError('lost response'))
    .mockResolvedValueOnce(Response.json({ code: 'launch-not-found', message: '尚未找到接纳回执' }, { status: 404 }))
  const { submit, unmount } = await open()
  await user.type(screen.getByRole('textbox', { name: '本次要求' }), 'unpersisted draft')
  await user.type(screen.getByRole('textbox', { name: '快捷标题' }), '不保存的标题')
  await user.click(submit)
  await screen.findByText(/未确认启动结果/)
  expect(screen.queryByRole('textbox', { name: '快捷标题' })).not.toBeInTheDocument()
  expect(screen.queryByRole('button', { name: '确认发起' })).not.toBeInTheDocument()
  await user.click(screen.getByRole('button', { name: '关闭' }))
  expect(props.onClose).toHaveBeenCalledOnce()
  unmount()
  expect(JSON.stringify(localStorage)).not.toContain('unpersisted draft')
  expect(JSON.stringify(localStorage)).not.toContain('不保存的标题')
  const reloaded = render(<RunLaunchForm {...props} />)
  expect(screen.getByRole('region', { name: '待核实的 Map 发起' })).toHaveTextContent('owned-preview')
  expect(launch).toHaveBeenCalledTimes(2)
  await user.click(screen.getByRole('button', { name: '核实启动结果' }))
  expect(await screen.findByRole('alert')).toHaveTextContent('尚未找到接纳回执')
  expect(props.onConsoleLaunched).not.toHaveBeenCalled()
  await user.click(screen.getByRole('button', { name: '核实启动结果' }))
  await waitFor(() => expect(props.onConsoleLaunched).toHaveBeenCalledWith(consoleLaunch.agent))
  expect(launch.mock.calls.map(([url, init]) => [url, init?.method ?? 'GET'])).toEqual([
    [previewUrl, 'POST'], [receiptUrl + '/commit', 'POST'], [receiptUrl, 'GET'], [receiptUrl, 'GET'],
  ])
  reloaded.unmount()
  await open()
  expect(screen.getByRole('textbox', { name: '本次要求' })).toHaveValue('')
})

it.each(['preview', 'commit'])('shows the changed Map after a stale %s and waits for explicit reconfirmation', async step => {
  const user = userEvent.setup()
  const { current, launch, manager } = serve()
  if (step === 'commit') launch.mockResolvedValueOnce(Response.json(preview))
  launch.mockResolvedValueOnce(Response.json({ code: 'launch-preview-stale', message: '配置已变化，请重新确认。' }, { status: 409 }))
  const { submit } = await open()
  const original = JSON.stringify(current)
  const brief = screen.getByRole('textbox', { name: '文本输入 brief' })
  await user.type(brief, '已编辑')
  await user.type(screen.getByRole('textbox', { name: '快捷标题' }), '  第二轮  ')
  current.title = ' 新审批流程 '
  current.variables[0].description = '新说明'
  await user.click(submit)
  expect(await screen.findByRole('alert')).toHaveTextContent('配置已变化')
  await screen.findByText('新说明')
  expect(brief).toHaveValue('已编辑')
  expect(screen.getByRole('textbox', { name: '快捷标题' })).toHaveValue('第二轮')
  expect(screen.getByText(' 新审批流程  · 第二轮', { trim: false, collapseWhitespace: false })).toBeVisible()
  expect(props.onConsoleLaunched).not.toHaveBeenCalled()
  expect(props.onClose).not.toHaveBeenCalled()
  expect(launch).toHaveBeenCalledTimes(step === 'commit' ? 2 : 1)
  await user.click(submit)
  await waitFor(() => expect(props.onConsoleLaunched).toHaveBeenCalledWith(consoleLaunch.agent))
  const previews = launch.mock.calls.filter(([url]) => url === previewUrl).map(([, init]) => JSON.parse(init.body))
  expect(previews).toEqual([original, JSON.stringify(current)].map(expectedMapSource => ({
    expectedMapSource, expectedManagerTask: manager, parameters: { brief: '已编辑' }, managerTaskId: 'manager', dock: 'work', userInput: '', quickTitle: '第二轮',
  })))
})

it('requires a new confirmation when the selected manager Task changes without changing its ID', async () => {
  const user = userEvent.setup()
  const { manager, launch } = serve()
  const { submit } = await open()
  manager.prompt = '新规则'
  launch.mockResolvedValueOnce(Response.json({ code: 'launch-preview-stale', message: '管理者 Task 已变化' }, { status: 409 }))
  await user.click(submit)
  await screen.findByText('新规则')
  expect(await screen.findByRole('alert')).toHaveTextContent('管理者 Task 已变化')
  expect(launch.mock.calls.map(([url]) => url)).toEqual([previewUrl])
  expect(JSON.parse(launch.mock.calls[0][1].body).expectedManagerTask.prompt).toBe('原始规则')
  await user.click(submit)
  await waitFor(() => expect(props.onConsoleLaunched).toHaveBeenCalledWith(consoleLaunch.agent))
})
