import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import userEvent, { type UserEvent } from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import App from '../../src/app/App'
import type { ScriptOutputObservation } from '../../src/controllers/agentController'
import { pickLaunchOption, showLaunchOptions } from '../support/agentLaunch'
import { FakeSessionEventSource, resetFakeEventSources } from '../support/fakeSessionEventSource'

const base = '/api/agents/console'
const alpha = { agentId: 'alpha', runId: 'run-alpha', conversationId: 1, name: 'Alpha', model: 'fixture/alpha-model', thinking: 'high', status: 'ready', messages: [] }
const beta = { agentId: 'beta', runId: 'run-beta', conversationId: 1, name: 'Beta', model: 'fixture/beta-model', thinking: 'off', status: 'ready', messages: [] }
const launches = [alpha, beta]
const firstPage = base + '/history?page=1'

const firstRecordedAt = new Date(2025, 0, 3, 8, 4, 59).getTime()

function historyPage(agents: object[], page = 1, total = agents.length) {
  return Response.json({ agents: agents.map(agent => ({ firstRecordedAt, ...agent })),
    page, pageSize: 50, total, totalPages: Math.max(1, Math.ceil(total / 50)) })
}

function openApp(onFetch?: (url: string, init?: RequestInit) => Response | Promise<Response> | undefined) {
  window.history.replaceState(null, '', '/')
  vi.stubGlobal('EventSource', FakeSessionEventSource)
  let launch = 0
  vi.stubGlobal('fetch', vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input)
    const custom = onFetch?.(url, init)
    if (custom) return custom
    if (url === '/api/tasks') return Response.json({
      tasks: [{ id: 'preset', name: 'Preset', harness: 'pi-durable', taskType: 'normal', defaultDock: 'dock',
        model: 'fixture/model', thinking: 'medium', skill: null, prompt: '' }],
      options: { harnesses: ['pi-durable'], models: ['fixture/model'], thinking: { 'pi-durable': { 'fixture/model': ['medium'] } }, skills: [], suites: [] },
    })
    if (url === '/api/scheduler/bots') return Response.json({ bots: [] })
    if (url === '/api/docks') return Response.json({ docks: [{ id: 'dock', path: 'C:\\owned' }] })
    if (url === '/api/agents/preview') return Response.json({ agentNo: 'a7f3c2', name: 'Agent · a7f3c2', dock: 'C:\\owned',
      taskId: 'preset', harness: 'pi-durable', taskName: 'Preset', dockName: 'dock' })
    if (url === base && !init?.method) return Response.json({ agents: [] })
    if (url === base && init?.method === 'POST' && launch < launches.length) return Response.json(launches[launch++], { status: 201 })
    if (url.startsWith('/api/agents/history')) return Response.json({ sessions: [], page: 1, pageSize: 50, total: 0, totalPages: 1 })
    return Response.json({}, { status: 404 })
  }))
  render(<App />)
  fireEvent.click(screen.getByRole('tab', { name: 'console' }))
  return userEvent.setup()
}

async function submitLaunch(user: UserEvent) {
  await user.click(screen.getByRole('button', { name: '发起 Agent' }))
  await vi.waitFor(() => expect(screen.getByTestId('agent-name-preview')).toHaveTextContent('Agent · a7f3c2'))
  await user.click(screen.getByTestId('agent-launch-submit'))
}

async function launch(user: UserEvent, name: string) {
  await submitLaunch(user)
  return screen.findByRole('tab', { name })
}

function agentSource(agent: typeof alpha) {
  const source = FakeSessionEventSource.instances.find(item => {
    const url = new URL(item.url, window.location.href)
    return !item.closed && url.pathname === base + '/events' && url.searchParams.get('ids')?.split(',').includes(agent.agentId)
  })
  expect(source, `missing SSE for ${agent.agentId}`).toBeDefined()
  return source!
}

it('console:abort_release keeps pending and failed operations on their run, then selects an adjacent tab after confirmed exit', async () => {
  // S1/P16/P18/P20/P21/P50: a receipt cannot remove its selected sibling,
  // and neither an in-flight abort nor an unconfirmed release says success.
  let finishAbort!: (response: Response) => void
  let finishRelease!: (response: Response) => void
  const abort = new Promise<Response>(resolve => { finishAbort = resolve })
  const release = new Promise<Response>(resolve => { finishRelease = resolve })
  const calls: [string, string][] = []
  let releases = 0
  const user = openApp((url, init) => {
    if (!url.endsWith('/abort') && !url.endsWith('/release')) return
    const { runId } = JSON.parse(String(init?.body))
    calls.push([url, runId])
    if (url.endsWith('/abort')) return abort
    if (url.includes('/alpha/')) {
      if (++releases === 1) return release
      return Response.json({ agentId: 'alpha', runId: 'run-alpha', outcome: 'released' })
    }
    return Response.json({ agentId: 'beta', runId: 'run-beta', outcome: 'released' })
  })
  const alphaTab = await launch(user, 'Alpha')
  const betaTab = await launch(user, 'Beta')
  const button = (name: string) => screen.getByRole('button', { name })
  expect(screen.getByText('模型：fixture/beta-model')).toBeVisible()
  expect(screen.getByText('思考强度：off')).toBeVisible()
  await user.click(alphaTab)
  expect(screen.getByText('模型：fixture/alpha-model')).toBeVisible()
  expect(screen.getByText('思考强度：high')).toBeVisible()
  expect(screen.getByText('模型：fixture/beta-model')).not.toBeVisible()
  emitSnapshot(alpha, { working: true })
  await user.click(button('中止'))
  expect(alphaTab).toHaveTextContent('中止中')
  expect(alphaTab).not.toHaveTextContent('已中止')
  expect(screen.getByRole('textbox', { name: '消息' })).toBeDisabled()
  await user.click(button('释放会话'))
  await user.click(betaTab)
  await act(() => finishRelease(Response.json({ code: 'console-release-unconfirmed', message: '未确认 Alpha 进程树退出' }, { status: 502 })))
  expect(betaTab).toHaveAttribute('aria-selected', 'true')
  expect(betaTab).not.toHaveTextContent('失败')
  await user.click(alphaTab)
  expect(screen.getByText('未确认 Alpha 进程树退出')).toBeVisible()
  await user.click(button('释放会话'))
  expect(screen.queryByRole('tab', { name: 'Alpha' })).not.toBeInTheDocument()
  expect(betaTab).toHaveAttribute('aria-selected', 'true')
  await act(() => finishAbort(Response.json({ agentId: 'alpha', runId: 'run-alpha', outcome: 'aborted' })))
  expect(betaTab).not.toHaveTextContent('已中止')
  await user.click(button('释放会话'))
  expect(screen.getByText('尚无打开的 Console Agent。')).toBeVisible()
  await user.click(screen.getByRole('tab', { name: '历史' }))
  expect(screen.getByRole('tab', { name: 'console' })).toHaveAttribute('aria-selected', 'true')
  expect(calls).toEqual([
    [base + '/alpha/abort', 'run-alpha'], [base + '/alpha/release', 'run-alpha'],
    [base + '/alpha/release', 'run-alpha'], [base + '/beta/release', 'run-beta'],
  ])
})

function emitSnapshot(agent: typeof alpha, update: object) {
  act(() => agentSource(agent).emit('snapshot', { ...agent, ...update }))
}

it('console:history_resume reads released history and focuses the right run without accepting old events or receipts', async () => {
  const released = { ...alpha, dockId: 'history-dock', status: 'released' }
  const reopened = { ...alpha, runId: 'run-alpha-reopened' }
  const history = { ...released, working: false, messages: [{ entryId: 5, role: 'assistant', text: 'Committed Alpha reply' }] }
  const release = Promise.withResolvers<Response>()
  let resumes = 0
  const user = openApp((url) => {
    if (url === firstPage) return historyPage([released])
    if (url === base + '/history/alpha') return Response.json(history)
    if (url === base + '/alpha/release') return release.promise
    if (url === base + '/alpha/resume') {
      if (++resumes === 1) return Response.json({ code: 'console-agent-occupied', message: '原存储仍被占用' }, { status: 409 })
      return Response.json(reopened, { status: resumes === 2 ? 201 : 200 })
    }
  })
  const tab = (name: string) => screen.getByRole('tab', { name })
  const alphaTab = await launch(user, 'Alpha')
  await launch(user, 'Beta')
  await user.click(alphaTab)
  const workflow = { calls: [{ callId: 'same-call', mapTitle: '同名流程', conversationId: 1, status: 'active',
    nodes: [{ nodeId: 'review', status: 'completed', attemptId: 'same-attempt' }] }] }
  emitSnapshot(alpha, { working: false, workflow })
  await user.click(screen.getByText('调用信息'))
  await user.click(screen.getByLabelText('节点 review 已交接'))
  expect(screen.getByText('same-call')).toBeVisible()
  await user.click(screen.getByText('技术详情'))
  expect(screen.getByText('same-attempt')).toBeVisible()
  await user.click(screen.getByRole('button', { name: '释放会话' }))
  emitSnapshot(alpha, { status: 'released', working: false })
  expect(tab('Beta')).toHaveAttribute('aria-selected', 'true')
  await user.click(screen.getByRole('tab', { name: '历史' }))
  const section = within(await screen.findByRole('region', { name: 'Console 历史' }))
  expect(await section.findByText('history-dock')).toBeVisible()
  const row = within(section.getByRole('listitem'))
  expect(row.getByText('08:04')).toHaveAttribute('datetime', new Date(firstRecordedAt).toISOString())
  expect(row.getByText('Chat')).toBeVisible()
  expect(row.getByText(alpha.model)).toBeVisible()
  expect(row.getByText('· high')).toBeVisible()
  expect(row.queryByText('已释放')).toBeNull()
  expect(row.getByRole('button', { name: 'Resume Alpha' })).toBeVisible()
  expect(row.getByRole('button', { name: '新增备注' })).toBeVisible()
  expect(screen.queryByRole('textbox', { name: '消息' })).not.toBeInTheDocument()
  const resume = () => section.getByRole('button', { name: 'Resume Alpha' })
  await user.click(resume())
  expect(await section.findByRole('alert')).toHaveTextContent('原存储仍被占用')
  await user.click(resume())
  expect(await screen.findByRole('tab', { name: 'Alpha', selected: true })).toBeVisible()
  await act(() => release.resolve(Response.json({ agentId: 'alpha', runId: alpha.runId, outcome: 'released' })))
  act(() => agentSource(reopened).emit('snapshot', { ...alpha, working: true,
    messages: [{ entryId: 6, role: 'assistant', text: 'Late old reply' }] }))
  expect(screen.queryByText('Late old reply')).not.toBeInTheDocument()
  emitSnapshot(reopened, { working: false, messages: history.messages, workflow })
  expect(screen.getByText('Committed Alpha reply')).toBeVisible()
  expect(screen.getByText('same-call')).not.toBeVisible()
  expect(screen.getByLabelText('节点 review 的详情')).not.toBeVisible()
  await user.click(screen.getByLabelText('节点 review 已交接'))
  await user.click(screen.getByText('技术详情'))
  expect(screen.getByText('same-attempt')).toBeVisible()
  await user.click(screen.getByRole('textbox', { name: '消息' }))
  await user.paste('Retain this draft')
  await user.click(tab('Beta'))
  await user.click(screen.getByRole('tab', { name: '历史' }))
  await user.click(await section.findByRole('button', { name: 'Resume Alpha' }))
  expect(await screen.findByRole('tab', { name: 'Alpha', selected: true })).toBeVisible()
  expect(screen.getAllByRole('tab', { name: 'Alpha' })).toHaveLength(1)
  expect(screen.getByRole('textbox', { name: '消息' })).toHaveValue('Retain this draft')
})

it('saves multiline Console remarks in place and keeps the draft until the right Agent confirms', async () => {
  const receipt = Promise.withResolvers<Response>()
  const writes: unknown[] = []
  let reads = 0
  const user = openApp((url, init) => {
    if (url === firstPage) {
      reads++
      return historyPage([{ ...alpha, dockId: 'dock', status: 'released' }])
    }
    if (url === base + '/history/memo' && init?.method === 'PUT') {
      const body = JSON.parse(String(init.body))
      writes.push(body)
      return writes.length === 1 ? receipt.promise : Response.json(body)
    }
  })
  await user.click(screen.getByRole('tab', { name: '历史' }))
  const log = within(screen.getByRole('region', { name: 'Console 历史' }))
  const row = within(await log.findByRole('listitem'))
  await user.click(row.getByRole('button', { name: '新增备注' }))
  const editor = row.getByRole('textbox', { name: 'Alpha的备注' })
  const memo = '  第一行\n第二行  '
  fireEvent.change(editor, { target: { value: memo } })
  await user.click(row.getByRole('button', { name: '保存' }))
  expect(editor).toBeDisabled()
  expect(row.getByRole('button', { name: '取消' })).toBeDisabled()
  await act(async () => receipt.resolve(Response.json({ agentId: 'beta', memo })))
  expect(await row.findByRole('alert')).toHaveTextContent('保存备注失败，草稿已保留')
  expect(editor).toHaveValue(memo)
  await user.click(row.getByRole('button', { name: '保存' }))
  expect((await row.findByText('第一行 第二行')).textContent).toBe(memo)
  await user.click(row.getByRole('button', { name: '编辑备注' }))
  expect(row.getByRole('textbox')).toHaveValue(memo)
  await user.clear(row.getByRole('textbox'))
  await user.click(row.getByRole('button', { name: '取消' }))
  expect(row.getByText('第一行 第二行')).toBeVisible()
  await user.click(row.getByRole('button', { name: '编辑备注' }))
  await user.clear(row.getByRole('textbox'))
  await user.click(row.getByRole('button', { name: '保存' }))
  expect(await row.findByRole('button', { name: '编辑备注' })).toBeVisible()
  expect(row.queryByText('第一行 第二行')).toBeNull()
  expect(writes).toEqual([{ agentId: 'alpha', memo }, { agentId: 'alpha', memo }, { agentId: 'alpha', memo: '' }])
  expect(reads).toBe(1)
})

it('rechecks the filtered search on save, keeping displaced drafts through late responses and refresh failures', async () => {
  const chief = { ...alpha, purpose: 'chief', dockId: 'dock', memo: 'old A' }
  const second = { ...beta, purpose: 'chief', dockId: 'dock', memo: 'old B' }
  const stale = Promise.withResolvers<Response>()
  const responses = [historyPage([chief, second]), stale.promise, Response.error(), historyPage([]), historyPage([{ ...second, memo: 'old 保留草稿' }])]
  const user = openApp((url, init) => {
    if (url === firstPage || url === firstPage + '&purpose=chief') return historyPage([])
    if (url === firstPage + '&q=old&purpose=chief') return responses.shift()
    if (url === base + '/history/memo') return Response.json(JSON.parse(String(init?.body)))
  })
  await user.click(screen.getByRole('tab', { name: '历史' }))
  const log = within(screen.getByRole('region', { name: 'Console 历史' }))
  await user.click(log.getByRole('button', { name: 'Chief' }))
  fireEvent.change(log.getByPlaceholderText('搜索会话名称或备注'), { target: { value: 'old' } })
  const [first, other] = (await log.findAllByRole('listitem')).map(node => within(node))
  await user.click(other.getByRole('button', { name: '编辑备注' }))
  fireEvent.change(other.getByRole('textbox'), { target: { value: '保留草稿' } })
  async function saveFirst(memo: string) {
    await user.click(first.getByRole('button', { name: '编辑备注' }))
    fireEvent.change(first.getByRole('textbox'), { target: { value: memo } })
    await user.click(first.getByRole('button', { name: '保存' }))
  }
  await saveFirst('old revision')
  expect(await first.findByText('old revision')).toBeVisible()
  await saveFirst('old next')
  expect(await log.findByRole('alert')).toHaveTextContent('刷新 Console 历史失败')
  expect(first.getByText('old next')).toBeVisible()
  expect(other.getByRole('textbox')).toHaveValue('保留草稿')
  await saveFirst('done')
  expect(await log.findByText(/此会话已不在当前页/)).toBeVisible()
  await act(async () => stale.resolve(historyPage([chief, second])))
  expect(log.queryByText('Alpha')).toBeNull()
  expect(log.queryByRole('button', { name: 'Resume Beta' })).toBeNull()
  const editor = log.getByRole('textbox', { name: 'Beta的备注' })
  expect(editor).toHaveValue('保留草稿')
  fireEvent.change(editor, { target: { value: 'old 保留草稿' } })
  await user.click(log.getByRole('button', { name: '保存' }))
  expect(await log.findByText('old 保留草稿')).toBeVisible()
  expect(log.getByRole('button', { name: 'Resume Beta' })).toBeEnabled()
  expect(log.queryByRole('alert')).toBeNull()
})

it('drops Console memo drafts when navigating even when the same Agent appears again', async () => {
  const manager = { ...alpha, purpose: 'manager', dockId: 'dock', memo: 'persisted' }
  const user = openApp(url => {
    if (url === firstPage || url === firstPage + '&purpose=manager') return historyPage([manager])
    if (url === firstPage + '&q=Alpha&purpose=manager') return historyPage([manager], 1, 51)
    if (url === base + '/history?page=2&q=Alpha&purpose=manager') return historyPage([manager], 2, 51)
  })
  const history = () => user.click(screen.getByRole('tab', { name: '历史' }))
  await history()
  const log = within(screen.getByRole('region', { name: 'Console 历史' }))
  async function edit() {
    await user.click(await log.findByRole('button', { name: '编辑备注' }))
    expect(log.getByRole('textbox')).toHaveValue('persisted')
    fireEvent.change(log.getByRole('textbox'), { target: { value: 'draft' } })
  }
  await edit()
  await user.click(log.getByRole('button', { name: 'Map' }))
  await edit()
  fireEvent.change(log.getByRole('searchbox'), { target: { value: 'Alpha' } })
  await edit()
  const bottom = within(log.getByRole('navigation', { name: '历史分页（底部）' }))
  await user.click(bottom.getByRole('button', { name: '下一页' }))
  await edit()
  await user.click(screen.getByRole('tab', { name: '对话' }))
  await history()
  expect(await log.findByText('persisted')).toBeVisible()
  expect(log.queryByRole('textbox')).toBeNull()
})

it('rejects a Console directory with a non-text memo', async () => {
  const user = openApp(url => url === firstPage ? historyPage([{ ...alpha, dockId: 'dock', memo: 42 }]) : undefined)
  await user.click(screen.getByRole('tab', { name: '历史' }))
  expect(await screen.findByRole('alert')).toHaveTextContent('无法读取 Console 历史目录。')
})

it('reports a history read failure when the recording time is outside the Date range', async () => {
  const user = openApp(url => url === firstPage
    ? historyPage([{ ...alpha, dockId: 'dock', firstRecordedAt: Number.MAX_SAFE_INTEGER }]) : undefined)
  await user.click(screen.getByRole('tab', { name: '历史' }))
  expect(await screen.findByRole('alert')).toHaveTextContent('无法读取 Console 历史目录。')
})

it.each([0, 1, 50])('shows all %i console records without phantom pagination', async count => {
  const agents = Array.from({ length: count }, (_, index) => ({ ...alpha, name: 'Report ' + index, dockId: 'dock', agentId: 'agent-' + index }))
  const user = openApp(url => url === firstPage ? historyPage(agents) : undefined)
  await user.click(screen.getByRole('tab', { name: '历史' }))
  const history = within(screen.getByRole('region', { name: 'Console 历史' }))
  if (count === 0) {
    expect(await history.findByText('暂无 Console 历史。')).toBeVisible()
    expect(history.queryByRole('list')).toBeNull()
  } else {
    expect(await history.findByText(count + ' 条 Agent')).toBeVisible()
    expect(history.getAllByRole('listitem')).toHaveLength(count)
    expect(history.getByText('Report ' + (count - 1))).toBeVisible()
  }
  expect(history.queryByRole('navigation')).toBeNull()
})

it('searches the whole console catalog from the last page and resets paging when cleared', async () => {
  const agents = Array.from({ length: 51 }, (_, index) => ({
    ...alpha, name: `Report ${index}`, dockId: `project-${index}`, agentId: `agent-${index}`,
  }))
  const user = openApp(url => {
    if (url === firstPage) return historyPage(agents.slice(0, 50), 1, 51)
    if (url === base + '/history?page=2') return historyPage([agents[50]], 2, 51)
    if (url === firstPage + '&q=Report+0') return historyPage([agents[0]])
    if (url === base + '/agent-50/resume') return Response.json(agents[50])
  })
  await user.click(screen.getByRole('tab', { name: '历史' }))
  const bottom = within(await screen.findByRole('navigation', { name: '历史分页（底部）' }))
  await user.click(bottom.getByRole('button', { name: '末页' }))
  expect(screen.getByRole('region', { name: 'Console 历史' })).toHaveFocus()
  const top = within(await screen.findByRole('navigation', { name: '历史分页（顶部）' }))
  expect(top.getByText('第 2 / 2 页 · 共 51 条')).toBeVisible()
  expect(top.getByRole('button', { name: '下一页' })).toBeDisabled()
  expect(screen.getByText('Report 50')).toBeVisible()
  expect(screen.queryByText('Report 0')).toBeNull()
  const search = screen.getByRole('searchbox', { name: '查找历史' })
  await user.click(search)
  await user.paste('Report 0')
  expect(await screen.findByText('Report 0')).toBeVisible()
  expect(search).toHaveFocus()
  expect(screen.queryByText('Report 50')).toBeNull()
  await user.click(screen.getByRole('button', { name: '清空搜索' }))
  expect(search).toHaveFocus()
  const first = within(await screen.findByRole('navigation', { name: '历史分页（顶部）' }))
  expect(first.getByRole('button', { name: '首页' })).toBeDisabled()
  await user.click(first.getByRole('button', { name: '下一页' }))
  expect(await screen.findByText('Report 50')).toBeVisible()
  await user.click(screen.getByRole('button', { name: 'Resume Report 50' }))
  expect(await screen.findByRole('tab', { name: 'Report 50', selected: true })).toBeVisible()
})

it('console history waits for composition and 300 ms of idle input and ignores stale responses', async () => {
  const stale = Promise.withResolvers<Response>()
  const reads: string[] = []
  const user = openApp(url => {
    if (!url.startsWith(base + '/history?')) return
    reads.push(url)
    if (url === firstPage) return historyPage([{ ...alpha, dockId: 'dock' }])
    if (url === firstPage + '&q=%E6%8A%A5%E5%91%8A') return stale.promise
    if (url === firstPage + '&q=%25_%2B%26') return historyPage([{ ...beta, name: 'Beta %_+&', dockId: 'dock' }])
  })
  await user.click(screen.getByRole('tab', { name: '历史' }))
  await screen.findByText('Alpha')
  const search = screen.getByRole('searchbox', { name: '查找历史' })
  search.focus()
  vi.useFakeTimers()
  const advance = (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms) })
  fireEvent.change(search, { target: { value: 'b' } })
  await advance(200)
  fireEvent.compositionStart(search)
  fireEvent.change(search, { target: { value: 'baogao' } })
  await advance(600)
  fireEvent.change(search, { target: { value: '报告' } })
  fireEvent.compositionEnd(search)
  await advance(299)
  expect(reads).toEqual([firstPage])
  await advance(1)
  expect(reads).toEqual([firstPage, firstPage + '&q=%E6%8A%A5%E5%91%8A'])
  fireEvent.change(search, { target: { value: '%' } })
  await advance(200)
  fireEvent.change(search, { target: { value: '  %_+&  ' } })
  await advance(299)
  expect(reads).toHaveLength(2)
  await advance(1)
  expect(screen.getByText('Beta %_+&')).toBeVisible()
  await act(async () => { stale.resolve(historyPage([{ ...alpha, name: '报告', dockId: 'dock' }])) })
  expect(screen.getByText('Beta %_+&')).toBeVisible()
  expect(screen.queryByText('报告')).toBeNull()
  expect(search).toHaveFocus()
})

it('groups Console records by local calendar day across midnight and shows purpose independently of the title', async () => {
  vi.setSystemTime(new Date(2026, 0, 1, 12))
  const records = [
    { ...alpha, purpose: 'chief', firstRecordedAt: new Date(2026, 0, 1, 10).getTime() },
    { ...beta, purpose: 'manager', firstRecordedAt: new Date(2026, 0, 1, 0, 1).getTime(), status: 'starting' },
    { ...alpha, agentId: 'prev', name: 'Chief · same', firstRecordedAt: new Date(2025, 11, 31, 23, 59).getTime(), status: 'occupied' },
    { ...beta, agentId: 'older', name: 'Older', firstRecordedAt, status: 'failed' },
  ]
  const user = openApp(url => url === firstPage ? historyPage(records.map(row => ({ ...row, dockId: 'dock' }))) : undefined)
  await user.click(screen.getByRole('tab', { name: '历史' }))
  const log = within(screen.getByRole('region', { name: 'Console 历史' }))
  expect((await log.findAllByRole('heading')).map(node => node.textContent)).toEqual(['今天1月1日', '昨天2025年12月31日', '2025年1月3日'])
  const rows = log.getAllByRole('listitem').map(node => within(node))
  expect(rows[0].getByText('Chief')).toBeVisible()
  expect(rows[0].getByTitle('已打开')).toBeVisible()
  expect(rows[1].getByText('Map')).toBeVisible()
  expect(rows[1].getByText('00:01')).toBeVisible()
  expect(rows[1].getByText('启动中')).toBeVisible()
  expect(rows[2].getByText('Chat')).toBeVisible()
  expect(rows[2].getByText('运行存储已占用')).toBeVisible()
  expect(rows[3].getByText('运行失败')).toBeVisible()
})

it('combines purpose with name search without fetching transcripts or resuming on title clicks', async () => {
  const chief = { ...alpha, purpose: 'chief', dockId: 'Project-One' }
  const ordinary = { ...beta, dockId: 'Project-Two' }
  const calls: string[] = []
  const user = openApp(url => {
    calls.push(url)
    if (url === firstPage) return historyPage([chief, ordinary])
    if (url === firstPage + '&purpose=chief' || url === firstPage + '&q=ALPHA&purpose=chief') return historyPage([chief])
    if (url === firstPage + '&q=ALPHA&purpose=manager') return historyPage([])
    if (url === firstPage + '&q=ALPHA') return historyPage([chief])
    if (url === firstPage + '&purpose=normal') return historyPage([ordinary])
  })
  await user.click(screen.getByRole('tab', { name: '历史' }))
  const log = within(screen.getByRole('region', { name: 'Console 历史' }))
  const search = log.getByRole('searchbox', { name: '查找历史' })
  await user.click(await log.findByText('Beta'))
  await user.click(log.getByRole('button', { name: 'Chief' }))
  expect(await log.findByText('匹配 1 条 Agent')).toBeVisible()
  expect(log.queryByText('Beta')).toBeNull()
  await user.type(search, ' ALPHA ')
  await vi.waitFor(() => expect(calls).toContain(firstPage + '&q=ALPHA&purpose=chief'))
  await user.click(log.getByRole('button', { name: 'Map' }))
  expect(await log.findByText('没有匹配的历史。试试其他名称、备注或用途。')).toBeVisible()
  await user.click(log.getByRole('button', { name: '全部' }))
  expect(await log.findByText('Alpha')).toBeVisible()
  expect(log.queryByText('Beta')).toBeNull()
  await user.click(log.getByRole('button', { name: '清空搜索' }))
  await log.findByText('Beta')
  await user.click(log.getByRole('button', { name: 'Chat' }))
  expect(await log.findByText('Beta')).toBeVisible()
  expect(log.queryByText('Alpha')).toBeNull()
  expect(log.queryByText('标识信息')).toBeNull()
  expect(calls.some(url => url.includes(base + '/history/') || url.endsWith('/resume'))).toBe(false)
})

it('console:tools updates the original row through all native states and restores history without duplicates', async () => {
  // S1 view fixture only (P28/P30), not evidence of tool execution. A view
  // appending snapshots, keying by state/callId alone, or translating native
  // statuses cannot preserve the original row through progress and replay.
  const user = openApp()
  await launch(user, 'Alpha')
  const transcript = within(screen.getByRole('list', { name: '对话正文' }))
  const current = { conversationId: 1, entryId: 8, callId: 'same-call', name: 'read', path: 'left/same.txt' }
  const earlier = { ...current, entryId: 3, path: 'right/same.txt', status: 'done', isError: false }
  function update(status: string, isError?: boolean) {
    emitSnapshot(alpha, { working: status !== 'done', tools: [earlier, { ...current, status, isError }] })
  }
  const rowFor = (file: string) => transcript.getByText(file, { exact: true }).closest('li')!
  update('pending')
  expect(transcript.queryByText('left/same.txt')).not.toBeInTheDocument()
  await user.click(screen.getByRole('button', { name: '显示工具详情' }))
  const row = rowFor('left/same.txt')
  expect(within(row).getByText('pending', { exact: true })).toBeVisible()
  for (const status of ['running', 'sleeping', 'waiting']) {
    update(status)
    expect(rowFor('left/same.txt')).toBe(row)
    expect(within(row).getByText(status, { exact: true })).toBeVisible()
  }
  update('done', true)
  expect(within(row).getByText('done', { exact: true })).toBeVisible()
  expect(within(row).getByText('错误', { exact: true })).toBeVisible()
  expect(within(rowFor('right/same.txt')).queryByText('错误')).not.toBeInTheDocument()
  act(() => { agentSource(alpha).fail(); agentSource(alpha).open() })
  update('done', true)
  expect(transcript.getAllByRole('listitem')).toEqual([rowFor('right/same.txt'), row])
  await launch(user, 'Beta')
  await user.click(screen.getByRole('tab', { name: 'Alpha' }))
  expect(transcript.queryByText('left/same.txt')).not.toBeInTheDocument()
  await user.click(screen.getByRole('button', { name: '显示工具详情' }))
  expect(rowFor('left/same.txt')).toHaveTextContent('错误')
})

it('console:tools accepts registered names and renders only bounded detail after expansion', async () => {
  const user = openApp()
  await launch(user, 'Alpha')
  const transcript = within(screen.getByRole('list', { name: '对话正文' }))
  const tool = { conversationId: 1, entryId: 2, status: 'done' }
  const errorText = 'Search outcome uncertain. ' + 'e'.repeat(1974)
  const resultText = 'Receipt accepted. ' + 'r'.repeat(7982)
  emitSnapshot(alpha, { working: false, tools: [
    { ...tool, callId: 'delegation', name: 'chief_delegate', summary: 'Bot workflow · Map · 已接纳', isError: false,
      argumentsText: '{"botId":"workflow"}', resultText, resultTruncated: true },
    { ...tool, callId: 'search', name: 'custom_search', isError: true,
      argumentsText: '{"query":"owned"}', errorText, errorTruncated: true },
    { ...tool, callId: 'shell', name: 'bash', command: 'echo one\n  echo two' },
  ] })
  await user.click(screen.getByRole('button', { name: '显示工具详情' }))
  const [delegate, search, shell] = transcript.getAllByRole('listitem')
  expect(within(delegate).getByText('Bot workflow · Map · 已接纳')).toBeVisible()
  expect(delegate).not.toHaveTextContent('已完成')
  expect(within(search).getByText('custom_search')).toBeVisible()
  expect(within(search).getByText('错误')).toBeVisible()
  expect(shell.querySelector('code')?.textContent).toBe('echo one echo two')
  expect(within(shell).getByText('结果未确认')).toBeVisible()
  expect(within(search).getByText(/^Search outcome uncertain/)).not.toBeVisible()
  await user.click(delegate.querySelector('summary')!)
  await user.click(search.querySelector('summary')!)
  const result = within(delegate).getByRole('region', { name: '结果' })
  expect(result).toHaveTextContent('已截断')
  expect(result.querySelector('pre')?.textContent).toBe(resultText)
  const failure = within(search).getByRole('region', { name: '错误详情' })
  expect(failure).toHaveTextContent('已截断')
  expect(failure.querySelector('pre')?.textContent).toBe(errorText)
  expect(within(search).getByRole('region', { name: '参数' })).toHaveTextContent('{"query":"owned"}')
})

it('console:reconnect attaches an active run read-only and fills the SSE gap without stale tool state', async () => {
  // S1/P15: a fresh page gets an active run, not a launch receipt. Current
  // snapshots deliberately omit the older history and lag the tool commit.
  const old = { entryId: 1, role: 'user', text: 'Already stored before this page opened' }
  const gap = { entryId: 4, role: 'assistant', text: 'Committed while SSE was disconnected' }
  const latest = { entryId: 9, role: 'user', text: 'Newest live tail, after the gap' }
  const tool = { conversationId: 1, entryId: 3, callId: 'tool-3', name: 'read', path: 'owned.txt' }
  const writes: string[] = []
  let disconnectedHistory = false
  const user = openApp((url, init) => {
    if (init?.method === 'POST') writes.push(url)
    if (url === base && !init?.method) return Response.json({ agents: [alpha] })
    if (url === base + '/history/alpha') return Response.json({
      ...alpha, dockId: 'history-dock', messages: disconnectedHistory ? [old, gap] : [old],
      tools: [{ ...tool, status: disconnectedHistory ? 'done' : 'running', ...(disconnectedHistory ? { isError: true } : {}) }],
    })
  })
  const panel = within(await screen.findByRole('tabpanel', { name: 'Alpha' }))
  const source = agentSource(alpha)
  emitSnapshot(alpha, { working: true, messages: [], tools: [{ ...tool, status: 'running' }] })
  act(() => source.open())
  expect(await panel.findByText(old.text)).toBeVisible()
  expect(panel.queryByText(gap.text)).not.toBeInTheDocument()
  act(() => source.fail())
  emitSnapshot(alpha, { working: true, messages: [latest], tools: [{ ...tool, status: 'running' }] })
  disconnectedHistory = true
  act(() => source.open())
  expect(await panel.findByText(gap.text)).toBeVisible()
  emitSnapshot(alpha, { working: true, messages: [gap], tools: [{ ...tool, status: 'running' }] })
  expect(panel.getAllByText(gap.text)).toHaveLength(1)
  await user.click(panel.getByRole('button', { name: '显示工具详情' }))
  const row = within(panel.getByText('owned.txt').closest('li')!)
  expect(row.getByText('done')).toBeVisible()
  expect(row.getByText('错误')).toBeVisible()
  const transcript = within(panel.getByRole('list', { name: '对话正文' }))
  expect(transcript.getAllByRole('listitem').map(row => row.textContent)).toEqual([
    expect.stringContaining(old.text), expect.stringContaining('owned.txt'),
    expect.stringContaining(gap.text), expect.stringContaining(latest.text),
  ])
  expect(writes).toEqual([])
})

it('console:reconnect catches up after app switching and page cache restoration without replaying input', async () => {
  const visibility = vi.spyOn(document, 'visibilityState', 'get')
  const writes: string[] = []
  let reads = 0
  try {
    const user = openApp((url, init) => {
      if (init?.method === 'POST') writes.push(url)
      if (url === base) return Response.json({ agents: [alpha] })
      if (url === base + '/history/alpha') return Response.json({ ...alpha, dockId: 'dock',
        messages: [{ entryId: ++reads, role: 'assistant', text: `Missed reply ${reads}` }] })
    })
    const input = await screen.findByRole('textbox', { name: '消息' })
    await user.type(input, 'unsent draft')
    const first = agentSource(alpha)
    visibility.mockReturnValue('hidden')
    document.dispatchEvent(new Event('visibilitychange'))
    expect(first.closed).toBe(true)
    visibility.mockReturnValue('visible')
    document.dispatchEvent(new Event('visibilitychange'))
    window.dispatchEvent(new Event('pageshow'))
    const resumed = agentSource(alpha)
    act(() => {
      first.emit('snapshot', { ...alpha, status: 'released', working: false })
      resumed.open()
    })
    expect(await screen.findByText('Missed reply 1')).toBeVisible()
    window.dispatchEvent(new Event('pagehide'))
    window.dispatchEvent(new Event('pageshow'))
    act(() => agentSource(alpha).open())
    expect(await screen.findByText('Missed reply 2')).toBeVisible()
    expect(screen.getByRole('textbox', { name: '消息' })).toHaveValue('unsent draft')
    expect(writes).toEqual([])
    cleanup()
    window.dispatchEvent(new Event('pageshow'))
    expect(FakeSessionEventSource.instances.filter(item => !item.closed)).toHaveLength(0)
  } finally {
    visibility.mockRestore()
  }
})

it('console:reconnect retries an unknown submission only by explicit action and keeps independent inputs distinct', async () => {
  // S1/P42: simulate a server that processed the first POST but whose receipt
  // was lost. A second click must not send the original text under a new ID.
  const calls: { runId: string; requestId: string; text: string }[] = []
  const user = openApp((url, init) => {
    if (url !== base + '/alpha/input') return
    const input = JSON.parse(String(init?.body)) as typeof calls[number]
    calls.push(input)
    if (calls.length === 1) return Promise.reject(new TypeError('connection lost'))
    if (calls.length === 2) return Response.json({ code: 'console-input-unconfirmed', message: '未确认输入是否提交；不自动重发。' }, { status: 502 })
    return Response.json({ ...input, agentId: 'alpha', submissionId: calls.length === 3 ? 8 : 9 }, { status: 202 })
  })
  await launch(user, 'Alpha')
  const textbox = screen.getByRole('textbox', { name: '消息' })
  const send = screen.getByRole('button', { name: '发送' })
  await user.type(textbox, 'Same text, separate intentions')
  await user.click(send)
  expect(await screen.findByRole('alert')).toHaveTextContent('未确认输入是否提交')
  expect(calls).toHaveLength(1)
  expect(send).toBeDisabled()
  const retry = screen.getByRole('button', { name: '按同一请求重传' })
  await user.click(retry)
  expect(await screen.findByRole('alert')).toHaveTextContent('未确认输入是否提交')
  expect(calls[1]).toEqual(calls[0])
  await user.click(retry)
  expect(calls[2]).toEqual(calls[0])
  expect(textbox).toHaveValue('')
  await user.type(textbox, 'Same text, separate intentions')
  await user.click(send)
  expect(calls[3]).toMatchObject({ runId: alpha.runId, text: 'Same text, separate intentions' })
  expect(calls[3].requestId).not.toBe(calls[0].requestId)
})

it('console:viewport follows keyboard resize and pan, preserves zoom, and releases listeners outside the conversation', async () => {
  const viewport = Object.assign(new EventTarget(), { height: 844, offsetTop: 0, scale: 1 })
  vi.stubGlobal('visualViewport', viewport)
  const user = openApp()
  const shell = screen.getByRole('main').closest('.app-layout') as HTMLElement
  const height = () => shell.style.getPropertyValue('--conversation-height')
  expect(height()).toBe('844px')
  await launch(user, 'Alpha')
  const input = screen.getByRole('textbox', { name: '消息' })
  vi.useFakeTimers()
  act(() => {
    input.focus()
    viewport.height = 390
    viewport.dispatchEvent(new Event('resize'))
    viewport.offsetTop = 80
    viewport.dispatchEvent(new Event('scroll'))
    vi.advanceTimersToNextFrame()
  })
  expect(height()).toBe('390px')
  expect(shell.style.getPropertyValue('--conversation-top')).toBe('80px')
  // Safari can settle on a different size without a final resize notification.
  viewport.height = 360
  act(() => { vi.advanceTimersByTime(600) })
  expect(height()).toBe('360px')
  act(() => {
    viewport.scale = 2
    viewport.height = 195
    viewport.offsetTop = 120
    viewport.dispatchEvent(new Event('resize'))
    viewport.dispatchEvent(new Event('scroll'))
    vi.advanceTimersToNextFrame()
  })
  expect(height()).toBe('360px')
  expect(shell.style.getPropertyValue('--conversation-top')).toBe('80px')
  act(() => {
    viewport.scale = 1
    input.blur()
    vi.advanceTimersToNextFrame()
    viewport.height = 844
    viewport.offsetTop = 0
    vi.advanceTimersByTime(600)
  })
  vi.useRealTimers()
  expect(height()).toBe('844px')
  expect(shell.style.getPropertyValue('--conversation-top')).toBe('0px')
  await user.click(screen.getByRole('tab', { name: '历史' }))
  expect(height()).toBe('')
  act(() => viewport.dispatchEvent(new Event('resize')))
  expect(height()).toBe('')
  await user.click(screen.getByRole('tab', { name: '对话' }))
  expect(height()).toBe('844px')
  await user.click(screen.getByTestId('server-button'))
  expect(height()).toBe('')
})

it('console:viewport remains usable without the visual viewport API', async () => {
  vi.stubGlobal('visualViewport', undefined)
  const user = openApp()
  await launch(user, 'Alpha')
  await user.type(screen.getByRole('textbox', { name: '消息' }), 'Draft without viewport API')
  expect(screen.getByRole('textbox', { name: '消息' })).toHaveValue('Draft without viewport API')
  expect(screen.getByRole('button', { name: '发送' })).toBeEnabled()
})

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
  resetFakeEventSources()
  sessionStorage.clear()
  localStorage.clear()
})

it('console:interaction renders native user text and replaces the live partial with a single final answer', async () => {
  // S1/P14: a final-only UI or one appending snapshots would hide the literal
  // partial while generation is open or duplicate text at the final commit.
  const user = openApp()
  await launch(user, 'Alpha')
  const panel = within(screen.getByRole('tabpanel', { name: 'Alpha' }))
  const question = { entryId: 1, role: 'user', text: 'Fixed first question' }
  emitSnapshot(alpha, { working: true, messages: [question], streamingText: 'A partial' })
  expect(panel.getByText('Fixed first question')).toBeVisible()
  expect(panel.getByText('A partial')).toBeVisible()
  emitSnapshot(alpha, { working: false, messages: [question, { entryId: 2, role: 'assistant', text: 'A partial and the end.' }] })
  expect(panel.queryByText('A partial')).not.toBeInTheDocument()
  expect(panel.getAllByText('A partial and the end.')).toHaveLength(1)
})

it('displays local user and assistant times without inventing a time for older messages', async () => {
  const user = openApp()
  await launch(user, 'Alpha')
  vi.setSystemTime(new Date(2026, 11, 20, 15))
  emitSnapshot(alpha, { working: false, messages: [
    { entryId: 1, role: 'user', text: 'Previous year', timestamp: new Date(2025, 0, 3, 8, 4).getTime() },
    { entryId: 2, role: 'assistant', text: 'Previous day', timestamp: new Date(2026, 11, 19, 23, 59).getTime() },
    { entryId: 3, role: 'user', text: 'Today', timestamp: new Date(2026, 11, 20, 0, 1).getTime() },
    { entryId: 4, role: 'assistant', text: 'Legacy' },
  ] })
  const transcript = screen.getByRole('list', { name: '对话正文' })
  expect(Array.from(transcript.querySelectorAll('time'), time => time.textContent)).toEqual(['2025-01-03 08:04', '12-19 23:59', '00:01'])
  expect(screen.getByText('Legacy').closest('li')!.querySelector('time')).toBeNull()
})

it('console:interaction keeps draft and delayed send feedback on their original Agent', async () => {
  // S1/P12/P18: distinguish fixed drafts by text, Agent and run, then finish
  // Alpha's request after selecting Beta. A shared draft or selected-tab
  // callback would clear Beta's draft or show Alpha's rejection on Beta.
  let finishAlpha!: (response: Response) => void
  const pendingAlpha = new Promise<Response>(resolve => { finishAlpha = resolve })
  const calls: { url: string; runId: string; requestId: string; text: string }[] = []
  const user = openApp((url, init) => {
    if (!url.endsWith('/input')) return
    const input = JSON.parse(String(init?.body))
    calls.push({ url, ...input })
    if (url.includes('/alpha/')) return pendingAlpha
    return Response.json({ agentId: 'beta', runId: 'run-beta', requestId: input.requestId, submissionId: 42 }, { status: 202 })
  })
  const alphaTab = await launch(user, 'Alpha')
  const draft = () => screen.getByRole('textbox', { name: '消息' })
  await user.type(draft(), 'Alpha fixed draft')
  const betaTab = await launch(user, 'Beta')
  expect(draft()).toHaveValue('')
  await user.type(draft(), 'Beta fixed draft')
  await user.click(alphaTab)
  expect(draft()).toHaveValue('Alpha fixed draft')
  await user.click(screen.getByRole('button', { name: '发送' }))
  await user.click(betaTab)
  await act(() => finishAlpha(Response.json({ code: 'console-run-not-ready', message: 'Alpha rejected this send' }, { status: 409 })))
  expect(screen.getByText('Alpha rejected this send')).not.toBeVisible()
  expect(draft()).toHaveValue('Beta fixed draft')
  await user.click(screen.getByRole('button', { name: '发送' }))
  expect(draft()).toHaveValue('')
  await user.click(alphaTab)
  expect(screen.getByRole('alert')).toHaveTextContent('Alpha rejected this send')
  expect(draft()).toHaveValue('Alpha fixed draft')
  expect(calls.map(({ url, runId, text }) => [url, runId, text])).toEqual([
    ['/api/agents/console/alpha/input', 'run-alpha', 'Alpha fixed draft'],
    ['/api/agents/console/beta/input', 'run-beta', 'Beta fixed draft'],
  ])
})

it('console:interaction surfaces progress, background success and background failure on the receiving tab', async () => {
  // S1/P11/P13/P18: the selected Agent differs at both settlements; a
  // snapshot carrying the wrong run must not change the tab or its transcript.
  const user = openApp()
  const alphaTab = await launch(user, 'Alpha')
  const betaTab = await launch(user, 'Beta')
  emitSnapshot(alpha, { working: true, streamingText: 'Alpha background text' })
  expect(alphaTab).toHaveTextContent('处理中')
  expect(betaTab).not.toHaveTextContent('处理中')
  expect(screen.queryByText('Alpha background text')).not.toBeVisible()
  emitSnapshot(alpha, { working: false, inputCompleted: 'a-1', messages: [{ entryId: 4, role: 'assistant', text: 'Alpha finished' }] })
  expect(alphaTab).toHaveTextContent('已完成')
  expect(betaTab).not.toHaveTextContent('已完成')
  expect(betaTab).toHaveAttribute('aria-selected', 'true')
  await user.click(alphaTab)
  expect(screen.getByText('Alpha finished')).toBeVisible()
  emitSnapshot(beta, { working: false, inputFailure: { requestId: 'b-1', code: 'model-failed', message: 'Beta model declined' } })
  expect(betaTab).toHaveTextContent('失败')
  expect(alphaTab).toHaveTextContent('已完成')
  expect(alphaTab).toHaveAttribute('aria-selected', 'true')
  emitSnapshot(beta, { runId: 'different-run', working: false, messages: [{ entryId: 8, role: 'assistant', text: 'Wrong run text' }], inputCompleted: 'wrong' })
  expect(betaTab).toHaveTextContent('失败')
  await user.click(betaTab)
  expect(screen.getByRole('alert')).toHaveTextContent('Beta model declined')
  expect(screen.queryByText('Wrong run text')).not.toBeInTheDocument()
})

it('console:composer sends the selected conversation target while the root keeps its own input and body', async () => {
  // S1/P4/P21: the request carries the focused conversation; a send from the
  // root stays on the root, and child input never replaces the root body.
  const focusCalls: Record<string, unknown>[] = []
  const inputs: Record<string, unknown>[] = []
  const rootReply = 'Root body after child input'
  const user = openApp((url, init) => {
    if (url === base + '/alpha/focus') {
      const body = JSON.parse(String(init?.body)) as Record<string, unknown>
      focusCalls.push(body)
      return Response.json({ agentId: 'alpha', runId: body.runId, conversationId: body.conversationId })
    }
    if (url === base + '/alpha/input') {
      const body = JSON.parse(String(init?.body)) as Record<string, unknown>
      inputs.push(body)
      return Response.json({ ...body, agentId: 'alpha', submissionId: inputs.length }, { status: 202 })
    }
    if (url.startsWith(base + '/history/alpha')) {
      const child = new URL(url, 'http://owned').searchParams.get('conversationId') === '2'
      return Response.json({ ...alpha, dockId: 'history-dock', transcriptConversationId: child ? 2 : 1,
        messages: [{ entryId: child ? 21 : 11, role: 'assistant', text: child ? 'Child body' : rootReply }], working: false })
    }
  })
  await launch(user, 'Alpha')
  const rootCall = { callId: 'root-call', mapTitle: '根流程', conversationId: 1, status: 'active',
    nodes: [{ nodeId: 'child', status: 'launched', attemptId: 'child-call' }] }
  const childCall = { callId: 'child-call', parentCallId: 'root-call', mapTitle: '子流程', conversationId: 2, status: 'active', nodes: [] }
  emitSnapshot(alpha, { working: false, focusedConversationId: 1,
    messages: [{ entryId: 1, role: 'assistant', text: 'Root body' }], workflow: { calls: [rootCall, childCall] } })
  const tree = screen.getByRole('region', { name: '会话树' })
  await user.click(within(tree).getByRole('button', { name: 'Map manager 子流程' }))
  expect(await screen.findByText('Child body')).toBeVisible()
  await user.click(within(tree).getByRole('button', { name: '查看执行详情：conversation' }))
  expect(screen.getByRole('region', { name: '执行详情' })).toHaveAttribute('data-detached', 'true')
  expect(screen.getByLabelText('节点 child 已启动')).toBeVisible()
  expect(screen.getByText('Child body')).toBeVisible()
  await user.type(screen.getByRole('textbox', { name: '消息' }), 'Child manager instruction')
  await user.click(screen.getByRole('button', { name: '发送' }))
  await vi.waitFor(() => expect(inputs).toHaveLength(1))
  expect(inputs[0]).toMatchObject({ runId: alpha.runId, text: 'Child manager instruction', conversationId: 2 })
  await user.click(within(tree).getByRole('button', { name: 'conversation' }))
  expect(await screen.findByText(rootReply)).toBeVisible()
  expect(screen.queryByText('Child body')).not.toBeInTheDocument()
  await user.type(screen.getByRole('textbox', { name: '消息' }), 'Root instruction')
  await user.click(screen.getByRole('button', { name: '发送' }))
  await vi.waitFor(() => expect(inputs).toHaveLength(2))
  expect(inputs[1]).toMatchObject({ runId: alpha.runId, text: 'Root instruction', conversationId: 1 })
  expect(focusCalls.map(call => call.conversationId)).toEqual([2, 1])
})

it('console:composer keeps drafts, pending inputs and receipts on their own conversation', async () => {
  // S1/P21: a delayed child send settles after the user returns to the root;
  // its receipt, retry action and local key stay with the child, while the
  // root draft and body are untouched.
  const inputs: Record<string, unknown>[] = []
  const childResponse = Promise.withResolvers<Response>()
  const key = (conversationId: number) => `console:pending:alpha:run-alpha:${conversationId}`
  const user = openApp((url, init) => {
    if (url === base + '/alpha/focus') {
      const body = JSON.parse(String(init?.body)) as Record<string, unknown>
      return Response.json({ agentId: 'alpha', runId: body.runId, conversationId: body.conversationId })
    }
    if (url === base + '/alpha/input') {
      const body = JSON.parse(String(init?.body)) as Record<string, unknown>
      inputs.push(body)
      if (inputs.length === 1) return childResponse.promise
      if (inputs.length === 2) return Response.json({ code: 'console-input-unconfirmed', message: '未确认输入是否提交；不自动重发。' }, { status: 502 })
      return Response.json({ ...body, agentId: 'alpha', submissionId: 9 }, { status: 202 })
    }
    if (url.startsWith(base + '/history/alpha')) {
      const child = new URL(url, 'http://owned').searchParams.get('conversationId') === '2'
      return Response.json({ ...alpha, dockId: 'history-dock', transcriptConversationId: child ? 2 : 1,
        messages: [{ entryId: child ? 21 : 11, role: 'assistant', text: child ? 'Child body' : 'Root body' }], working: false })
    }
  })
  await launch(user, 'Alpha')
  const rootCall = { callId: 'root-call', mapTitle: '根流程', conversationId: 1, status: 'active',
    nodes: [{ nodeId: 'child', status: 'launched', attemptId: 'child-call' }] }
  const childCall = { callId: 'child-call', parentCallId: 'root-call', mapTitle: '子流程', conversationId: 2, status: 'active', nodes: [] }
  emitSnapshot(alpha, { working: false, focusedConversationId: 1,
    messages: [{ entryId: 1, role: 'assistant', text: 'Root body' }], workflow: { calls: [rootCall, childCall] } })
  const tree = screen.getByRole('region', { name: '会话树' })
  const rootEdge = within(tree).getByRole('button', { name: 'conversation' })
  const childEdge = within(tree).getByRole('button', { name: 'Map manager 子流程' })
  const composer = () => screen.getByRole('textbox', { name: '消息' })
  const receipt = '输入已接纳，回复以对话正文为准。'
  await user.type(composer(), 'Root draft')
  await user.click(childEdge)
  expect(await screen.findByText('Child body')).toBeVisible()
  expect(composer()).toHaveValue('')
  await user.type(composer(), 'Child queued input')
  await user.click(screen.getByRole('button', { name: '发送' }))
  await vi.waitFor(() => expect(inputs).toHaveLength(1))
  expect(inputs[0]).toMatchObject({ runId: alpha.runId, text: 'Child queued input', conversationId: 2 })
  await user.click(rootEdge)
  expect(await screen.findByText('Root body')).toBeVisible()
  expect(composer()).toHaveValue('Root draft')
  expect(composer()).toBeEnabled()
  expect(screen.queryByText(receipt)).not.toBeInTheDocument()
  await act(async () => { childResponse.resolve(Response.json({ ...inputs[0], agentId: 'alpha', submissionId: 5 }, { status: 202 })) })
  expect(composer()).toHaveValue('Root draft')
  expect(screen.queryByText(receipt)).not.toBeInTheDocument()
  await user.click(childEdge)
  expect(await screen.findByText('Child body')).toBeVisible()
  expect(composer()).toHaveValue('')
  expect(screen.getByText(receipt)).toBeVisible()
  expect(localStorage.getItem(key(2))).toBeNull()
  expect(localStorage.getItem(key(1))).toBeNull()
  await user.type(composer(), 'Child unknown input')
  await user.click(screen.getByRole('button', { name: '发送' }))
  expect(await screen.findByRole('alert')).toHaveTextContent('未确认输入是否提交')
  expect(screen.getByRole('button', { name: '按同一请求重传' })).toBeVisible()
  expect(JSON.parse(localStorage.getItem(key(2))!)).toMatchObject({ text: 'Child unknown input', requestId: inputs[1].requestId })
  expect(localStorage.getItem(key(1))).toBeNull()
  await user.click(rootEdge)
  expect(await screen.findByText('Root body')).toBeVisible()
  expect(composer()).toHaveValue('Root draft')
  expect(screen.queryByRole('button', { name: '按同一请求重传' })).not.toBeInTheDocument()
  expect(screen.queryByRole('alert')).not.toBeInTheDocument()
  await user.click(childEdge)
  expect(await screen.findByRole('button', { name: '按同一请求重传' })).toBeVisible()
  await user.click(screen.getByRole('button', { name: '按同一请求重传' }))
  await vi.waitFor(() => expect(inputs).toHaveLength(3))
  expect(inputs[2]).toEqual(inputs[1])
  expect(localStorage.getItem(key(2))).toBeNull()
  expect(await screen.findByText(receipt)).toBeVisible()
})

it('console:composer is disabled for a non-ready run and rejects an unknown conversation target', async () => {
  // S1/P16/P28: the existing unavailable hint governs the composer, and a
  // target outside the current run is reported on the conversation that sent it.
  const inputs: Record<string, unknown>[] = []
  const user = openApp((url, init) => {
    if (url === base + '/alpha/focus') {
      const body = JSON.parse(String(init?.body)) as Record<string, unknown>
      return Response.json({ agentId: 'alpha', runId: body.runId, conversationId: body.conversationId })
    }
    if (url === base + '/alpha/input') {
      const body = JSON.parse(String(init?.body)) as Record<string, unknown>
      inputs.push(body)
      if (inputs.length === 1) return Response.json({ code: 'console-input-unknown',
        message: '该 conversation 不属于当前 Agent 的运行。' }, { status: 400 })
      return Response.json({ code: 'console-run-not-ready', message: '该 Agent 运行实例不接受输入。' }, { status: 409 })
    }
    if (url.startsWith(base + '/history/alpha')) {
      const child = new URL(url, 'http://owned').searchParams.get('conversationId') === '2'
      return Response.json({ ...alpha, dockId: 'history-dock', transcriptConversationId: child ? 2 : 1,
        messages: [{ entryId: child ? 21 : 11, role: 'assistant', text: child ? 'Child body' : 'Root body' }], working: false })
    }
  })
  await launch(user, 'Alpha')
  const rootCall = { callId: 'root-call', mapTitle: '根流程', conversationId: 1, status: 'active',
    nodes: [{ nodeId: 'child', status: 'launched', attemptId: 'child-call' }] }
  const childCall = { callId: 'child-call', parentCallId: 'root-call', mapTitle: '子流程', conversationId: 2, status: 'active', nodes: [] }
  const calls = { calls: [rootCall, childCall] }
  emitSnapshot(alpha, { status: 'aborting', working: false, focusedConversationId: 1, workflow: calls })
  const composer = () => screen.getByRole('textbox', { name: '消息' })
  expect(composer()).toBeDisabled()
  expect(screen.getByRole('button', { name: '发送' })).toBeDisabled()
  expect(screen.getByText('当前运行不可输入；请查看会话状态。')).toBeVisible()
  emitSnapshot(alpha, { status: 'releasing', working: false, focusedConversationId: 1, workflow: calls })
  expect(composer()).toBeDisabled()
  emitSnapshot(alpha, { status: 'ready', working: false, focusedConversationId: 1,
    messages: [{ entryId: 1, role: 'assistant', text: 'Root body' }], workflow: calls })
  expect(composer()).toBeEnabled()
  expect(screen.queryByText('当前运行不可输入；请查看会话状态。')).not.toBeInTheDocument()
  const tree = screen.getByRole('region', { name: '会话树' })
  await user.click(within(tree).getByRole('button', { name: 'Map manager 子流程' }))
  expect(await screen.findByText('Child body')).toBeVisible()
  await user.type(composer(), 'Child rejected input')
  await user.click(screen.getByRole('button', { name: '发送' }))
  expect(await screen.findByRole('alert')).toHaveTextContent('该 conversation 不属于当前 Agent 的运行。')
  expect(screen.queryByText('输入已接纳，回复以对话正文为准。')).not.toBeInTheDocument()
  expect(inputs[0]).toMatchObject({ runId: alpha.runId, conversationId: 2, text: 'Child rejected input' })
  await user.clear(composer())
  await user.type(composer(), 'Child refused run')
  await user.click(screen.getByRole('button', { name: '发送' }))
  expect(await screen.findByRole('alert')).toHaveTextContent('该 Agent 运行实例不接受输入。')
  expect(inputs[1]).toMatchObject({ runId: alpha.runId, conversationId: 2, text: 'Child refused run' })
})

it('keeps Enter as a newline and sends the same draft with Ctrl or Meta Enter, but not during composition', async () => {
  const inputs: { text: string; requestId: string }[] = []
  const user = openApp((url, init) => {
    if (url !== base + '/alpha/input') return
    const input = JSON.parse(String(init?.body))
    inputs.push(input)
    return Response.json({ ...input, agentId: alpha.agentId, submissionId: inputs.length })
  })
  await launch(user, 'Alpha')
  const input = screen.getByRole('textbox', { name: '消息' })
  await user.type(input, 'First line{Enter}Second line')
  expect(input).toHaveValue('First line\nSecond line')
  expect(inputs).toEqual([])
  act(() => { input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', ctrlKey: true, isComposing: true, bubbles: true })) })
  expect(inputs).toEqual([])
  await user.keyboard('{Control>}{Enter}{/Control}')
  expect(inputs.map(item => item.text)).toEqual(['First line\nSecond line'])
  expect(await screen.findByRole('status')).toHaveTextContent('输入已接纳')
  await user.type(input, 'Next question')
  await user.keyboard('{Meta>}{Enter}{/Meta}')
  expect(inputs.map(item => item.text)).toEqual(['First line\nSecond line', 'Next question'])
  expect(inputs[0].requestId).not.toBe(inputs[1].requestId)
  await user.keyboard('{Control>}{Enter}{/Control}')
  expect(inputs).toHaveLength(2)
})

const nativeApproval = {
  confirmationId: 'native-delegate', title: '委派待审核', message: '将请求交给指定 Map', expiresAt: null, replaySafe: true,
}

it('preserves the edited Map draft when dismissed and only queries the recorded decision after a lost response', async () => {
  const decisions: { url: string; body: { confirmationId: string; approved: boolean } }[] = []
  const rules = { variables: [{ id: 'request' }], inputs: { request: { variable: 'request', mode: 'text', required: true } } }
  const map = { title: 'Review', description: '', nodes: {}, ...rules }
  let reviewing = false
  const user = openApp((url, init) => {
    if (reviewing && url === '/api/tasks') return Response.json({
      tasks: [{ id: 'manager', name: 'Reviewer', taskType: 'manager', harness: 'pi-durable', model: 'fixture/model', thinking: 'medium', skill: null, prompt: '' }],
      options: { harnesses: ['pi-durable'], models: ['fixture/model'], thinking: { 'pi-durable': { 'fixture/model': ['medium'] } }, skills: [], suites: [] },
    })
    if (url === '/api/scheduler/maps/check.json') return Response.json(map)
    if (url === '/api/scheduler/maps/check.json/inputs') return Response.json({ ...rules, revision: { file: 'check.json', original: JSON.stringify(map) } })
    if (!url.startsWith('/api/workflow/launches/')) return
    if (init?.method === 'POST') {
      decisions.push({ url, body: JSON.parse(String(init.body)) })
      return Promise.reject(new Error('Lost response'))
    }
    const { pathname, searchParams } = new URL(url, window.location.href)
    expect(pathname + '/commit').toBe(decisions[0].url)
    expect(searchParams.get('confirmationId')).toBe('native-delegate')
    return Response.json({ kind: 'delegation', requestId: pathname.split('/').at(-1), confirmationId: 'native-delegate', approved: true })
  })
  await launch(user, 'Alpha')
  reviewing = true
  emitSnapshot(alpha, { working: false, confirmations: [{ ...nativeApproval, delegation: {
    kind: 'map', botId: 'bot', botName: 'Review Bot', mapFile: 'check.json', mapName: 'Review',
    managerSource: 'chief', managerTaskId: 'manager', managerTaskName: 'Reviewer',
    dockId: 'dock', dockSource: 'chief', cwd: 'C:\owned', userInput: 'Inspect', outputRule: [], materials: [], files: [],
    inputs: [{ id: 'request', mode: 'text', required: true }], parameters: { request: 'old' },
  } }] })
  const request = await screen.findByRole('textbox', { name: /文本输入 request/ })
  expect(request).toHaveValue('old')
  await user.clear(request)
  await user.type(request, ' 新要求{Enter}第二行 ')
  await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: '关闭' }))
  expect(decisions).toHaveLength(0)
  await user.click(screen.getByRole('button', { name: '查看待审核操作：委派待审核' }))
  expect(await screen.findByRole('textbox', { name: /文本输入 request/ })).toHaveValue(' 新要求\n第二行 ')
  await user.click(screen.getByRole('button', { name: '确认发起' }))
  const query = await screen.findByRole('button', { name: '核实委派结果' })
  expect(decisions[0].body).toMatchObject({ runId: alpha.runId, confirmationId: 'native-delegate', approved: true,
    selection: { kind: 'map', mapFile: 'check.json', parameters: { request: ' 新要求\n第二行 ' } } })
  emitSnapshot(alpha, { working: false, confirmations: [] })
  await user.click(query)
  expect(await screen.findByText('批准已提交，不代表业务已完成。')).toBeVisible()
  expect(decisions).toHaveLength(1)
})

it('keeps native approval open-ended and lets Close and Escape dismiss it without refusing', async () => {
  const submissions: object[] = []
  const user = openApp((url, init) => {
    if (url !== base + '/alpha/confirm') return
    const body = JSON.parse(String(init?.body))
    submissions.push(body)
    return Response.json({ agentId: alpha.agentId, ...body })
  })
  await launch(user, 'Alpha')
  emitSnapshot(alpha, { working: false, confirmations: [nativeApproval] })
  const approval = () => screen.getByRole('dialog', { name: nativeApproval.title })
  const reopen = () => screen.getByRole('button', { name: '查看待审核操作：委派待审核' })
  expect(within(approval()).getByRole('button', { name: '批准本次操作' })).toBeEnabled()
  expect(within(approval()).queryByText('本次审核已过期。')).not.toBeInTheDocument()
  await user.click(within(approval()).getByRole('button', { name: '关闭' }))
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  expect(reopen()).toBeVisible()
  emitSnapshot(alpha, { working: false, confirmations: [nativeApproval] })
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  await user.click(reopen())
  act(() => approval().dispatchEvent(new Event('cancel', { cancelable: true })))
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  expect(submissions).toEqual([])
  await user.click(reopen())
  await user.click(within(approval()).getByRole('button', { name: '拒绝本次操作' }))
  expect(await screen.findByText('已拒绝本次操作。')).toBeVisible()
  expect(submissions).toEqual([{ runId: alpha.runId, confirmationId: 'native-delegate', approved: false }])
  expect(screen.queryByRole('button', { name: '查看待审核操作：委派待审核' })).not.toBeInTheDocument()
})

it.each([true, false])('retries only the original native decision %s after losing its response', async approved => {
  const submissions: object[] = []
  const first = Promise.withResolvers<Response>()
  const user = openApp((url, init) => {
    if (url !== base + '/alpha/confirm') return
    const body = JSON.parse(String(init?.body))
    submissions.push(body)
    return submissions.length === 1 ? first.promise : Response.json({ agentId: alpha.agentId, ...body })
  })
  await launch(user, 'Alpha')
  emitSnapshot(alpha, { working: false, confirmations: [nativeApproval] })
  await user.click(screen.getByRole('button', { name: approved ? '批准本次操作' : '拒绝本次操作' }))
  const retry = () => screen.getByRole('button', { name: approved ? '按原决定重试批准' : '按原决定重试拒绝' })
  expect(retry()).toBeDisabled()
  await act(() => first.reject(new Error('response lost')))
  expect(retry()).toBeEnabled()
  expect(screen.queryByRole('button', { name: approved ? '按原决定重试拒绝' : '按原决定重试批准' })).not.toBeInTheDocument()
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  emitSnapshot(alpha, { working: false, confirmations: [] })
  expect(screen.getByText('未确认审核结果；不自动重发。')).toBeVisible()
  const sent = { runId: alpha.runId, confirmationId: 'native-delegate', approved }
  expect(submissions).toEqual([sent])
  await user.click(retry())
  expect(await screen.findByText(approved ? '批准已提交，不代表业务已完成。' : '已拒绝本次操作。')).toBeVisible()
  expect(submissions).toEqual([sent, sent])
  expect(screen.queryByText('未确认审核结果；不自动重发。')).not.toBeInTheDocument()
})

it('retains a native decision across page reload and binds its retry to the current run of the same Agent', async () => {
  const reopened = { ...alpha, runId: 'run-alpha-resumed' }
  const submissions: { agentId: string; runId: string; confirmationId: string; approved: boolean }[] = []
  const confirm = (url: string, init?: RequestInit) => {
    if (url !== base + '/alpha/confirm' && url !== base + '/beta/confirm') return
    const body = { agentId: url.split('/').at(-2), ...JSON.parse(String(init?.body)) }
    submissions.push(body)
    if (submissions.length === 1) return Promise.reject(new Error('response lost'))
    if (submissions.length === 2) return Response.json({ code: 'console-run-mismatch', message: '运行实例已更换。' }, { status: 409 })
    return Response.json(body)
  }
  const user = openApp(confirm)
  await launch(user, 'Alpha')
  emitSnapshot(alpha, { working: false, confirmations: [nativeApproval] })
  await user.click(screen.getByRole('button', { name: '拒绝本次操作' }))
  const retry = () => screen.getByRole('button', { name: '按原决定重试拒绝' })
  await user.click(retry())
  expect(await screen.findByText('运行实例已更换。')).toBeVisible()
  expect(retry()).toBeEnabled()

  cleanup()
  sessionStorage.clear()
  const reloaded = openApp((url, init) => url === base && !init?.method
    ? Response.json({ agents: [beta, reopened] }) : confirm(url, init))
  const betaTab = await screen.findByRole('tab', { name: 'Beta' })
  await reloaded.click(betaTab)
  emitSnapshot(beta, { working: false, confirmations: [nativeApproval] })
  expect(screen.getByRole('button', { name: '批准本次操作' })).toBeEnabled()
  await reloaded.click(screen.getByRole('button', { name: '关闭' }))
  expect(screen.queryByRole('button', { name: '按原决定重试拒绝' })).not.toBeInTheDocument()
  await reloaded.click(screen.getByRole('tab', { name: 'Alpha' }))
  emitSnapshot(reopened, { working: false, confirmations: [] })
  expect(retry()).toBeEnabled()
  expect(submissions).toHaveLength(2)
  await reloaded.click(retry())
  expect(await screen.findByText('已拒绝本次操作。')).toBeVisible()
  const sent = { agentId: alpha.agentId, runId: alpha.runId, confirmationId: 'native-delegate', approved: false }
  expect(submissions).toEqual([sent, sent, { ...sent, runId: reopened.runId }])
})

it('does not send a native decision if the browser cannot save the retry intent', async () => {
  const submissions: object[] = []
  const user = openApp((url, init) => {
    if (url !== base + '/alpha/confirm') return
    const body = JSON.parse(String(init?.body))
    submissions.push(body)
    return Response.json({ agentId: alpha.agentId, ...body })
  })
  await launch(user, 'Alpha')
  emitSnapshot(alpha, { working: false, confirmations: [nativeApproval] })
  const storage = vi.spyOn(Storage.prototype, 'setItem').mockImplementationOnce(() => { throw new Error('storage full') })
  try {
    await user.click(screen.getByRole('button', { name: '批准本次操作' }))
    expect(await screen.findByText('无法保存本次审核决定；未提交审核。')).toBeVisible()
    expect(submissions).toEqual([])
  } finally {
    storage.mockRestore()
  }
  await user.click(screen.getByRole('button', { name: '批准本次操作' }))
  expect(await screen.findByText('批准已提交，不代表业务已完成。')).toBeVisible()
  expect(submissions).toEqual([{ runId: alpha.runId, confirmationId: 'native-delegate', approved: true }])
})

it('shows frozen titles, distinguishes sibling nodes with the same title and keeps their full IDs in details', async () => {
  const user = openApp()
  await launch(user, 'Alpha')
  const nodes = ['desktop', 'mobile'].map((nodeId, index) => ({ nodeId, title: '检查消息', status: 'waiting-child',
    attemptId: 'child-' + index, execution: { kind: 'native', conversationId: index + 2 } }))
  const children = nodes.map((node, index) => ({ callId: node.attemptId, mapTitle: '检查流程',
    conversationId: index + 2, status: 'active', nodes: [] }))
  const root = { callId: 'root', mapTitle: '发布', conversationId: 1, status: 'active',
    nodes: [...nodes, { nodeId: 'publish', title: '发布结果', status: 'pending' }] }
  emitSnapshot(alpha, { working: false, workflow: { calls: [root, ...children] } })
  const tree = within(screen.getByRole('region', { name: '会话树' }))
  const details = within(screen.getByRole('region', { name: '执行详情' }))
  for (const { nodeId } of nodes) {
    expect(tree.getByText(nodeId).closest('button')).toHaveTextContent('检查消息')
    expect(details.getByLabelText(`节点 检查消息 ${nodeId} 等待子流程`)).toHaveTextContent(nodeId)
  }
  const pending = details.getByLabelText('节点 发布结果 publish 待执行')
  expect(pending).toHaveTextContent('发布结果')
  expect(pending).not.toHaveTextContent('publish')
  await user.click(pending)
  expect(details.getByRole('group', { name: '节点 publish 的详情' })).toHaveTextContent('publish')
})

it('shows the root conversation, Map manager branches and nested Maps in dispatch order', async () => {
  const user = openApp()
  await launch(user, 'Alpha')
  const rootCall = { callId: 'call-root', mapTitle: '根流程', conversationId: 1, status: 'active', nodes: [
    { nodeId: 'later', status: 'launched', attemptId: 'dispatch:10', execution: { kind: 'native', conversationId: 4 } },
    { nodeId: 'undispatched', status: 'pending' },
    { nodeId: 'first', status: 'launched', attemptId: 'dispatch:2', execution: { kind: 'native', conversationId: 2 } },
  ] }
  const childCall = { callId: 'dispatch:2', parentCallId: 'call-root', mapTitle: '子流程', conversationId: 2, status: 'active', nodes: [
    { nodeId: 'worker', status: 'completed', attemptId: 'dispatch:3', execution: { kind: 'external', agentId: 'pi-worker' } },
    { nodeId: 'nested', status: 'waiting-child', attemptId: 'dispatch:4', execution: { kind: 'native', conversationId: 3 } },
  ] }
  const nested = { callId: 'dispatch:4', parentCallId: 'dispatch:2', mapTitle: '孙流程', conversationId: 3, status: 'active', nodes: [] }
  const sibling = { callId: 'dispatch:10', parentCallId: 'call-root', mapTitle: '并行流程', conversationId: 4, status: 'active', nodes: [] }
  emitSnapshot(alpha, { working: false, workflow: { calls: [sibling, nested, childCall, rootCall] } })
  const tree = screen.getByRole('region', { name: '会话树' })
  expect(within(tree).getByText('conversation')).toBeVisible()
  expect(tree).not.toHaveTextContent('根流程')
  const root = within(tree).getByRole('listitem', { name: 'conversation' })
  const branches = within(root).getByRole('list', { name: 'conversation 的分支' })
  expect([...branches.children].map(item => item.getAttribute('aria-label')))
    .toEqual(['Map manager 子流程', 'Map manager 并行流程'])
  const child = within(branches).getByRole('listitem', { name: 'Map manager 子流程' })
  expect(within(child).getByRole('button', { name: 'Map manager 子流程' })).toHaveTextContent('执行中')
  expect(within(child).getByRole('button', { name: 'Map manager 孙流程' })).toBeVisible()
  expect(within(tree).queryByText(/^(worker|undispatched)$/)).not.toBeInTheDocument()
  expect(within(child).getByRole('button', { name: 'Map manager 子流程' })).toHaveTextContent('子流程')
  const toggle = within(child).getByRole('button', { name: '子流程 的分支', expanded: true })
  await user.click(toggle)
  expect(within(tree).queryByRole('button', { name: 'Map manager 孙流程' })).not.toBeInTheDocument()
  expect(within(tree).getByRole('button', { name: 'Map manager 并行流程' })).toBeVisible()
  await user.click(toggle)
  expect(within(child).getByRole('button', { name: 'Map manager 孙流程' })).toBeVisible()
  const details = screen.getByRole('region', { name: '执行详情' })
  await user.click(within(details).getByLabelText('节点 first 已启动'))
  expect(within(details).getByRole('group', { name: '节点 first 的详情' })).toHaveTextContent('Map')
  expect(within(details).queryByText('worker')).not.toBeInTheDocument()
})

it('shows all nine node states in frozen Map order, including undispatched nodes and known execution kinds', async () => {
  const user = openApp()
  await launch(user, 'Alpha')
  const rootCall = { callId: 'call-root', mapTitle: '根流程', conversationId: 1, status: 'active', nodes: [
    { nodeId: 'review', status: 'failed', attemptId: 'dispatch:7', execution: { kind: 'external', agentId: 'pi-leaf' } },
    { nodeId: 'check', status: 'unknown', attemptId: 'dispatch:2', execution: { kind: 'script', pid: 4242 } },
    { nodeId: 'undispatched', status: 'pending' },
    { nodeId: 'finish', status: 'launched', attemptId: 'dispatch:3', execution: { kind: 'end' } },
    { nodeId: 'prepare', status: 'planning' },
    { nodeId: 'assigned', status: 'accepted' },
    { nodeId: 'nested', status: 'waiting-child' },
    { nodeId: 'written', status: 'succeeded' },
    { nodeId: 'done', status: 'completed' },
  ] }
  emitSnapshot(alpha, { working: false, workflow: { calls: [rootCall] } })
  const details = screen.getByRole('region', { name: '执行详情' })
  const rows = within(details).getAllByLabelText(/^节点 /, { selector: 'summary' })
  expect(rows.map(row => row.getAttribute('aria-label'))).toEqual([
    '节点 review 执行失败', '节点 check 状态未知', '节点 undispatched 待执行', '节点 finish 已启动', '节点 prepare 规划中',
    '节点 assigned 已接受', '节点 nested 等待子流程', '节点 written 待交接', '节点 done 已交接',
  ])
  expect(within(details).getByRole('group', { name: '节点 review 的详情' })).toHaveTextContent('Task')
  await user.click(rows[1])
  expect(within(details).getByRole('group', { name: '节点 check 的详情' })).toHaveTextContent('Script')
  await user.click(rows[3])
  expect(within(details).getByRole('group', { name: '节点 finish 的详情' })).toHaveTextContent('End')
  expect(details).toHaveTextContent(/已交接\s*1/)
  expect(details).toHaveTextContent(/执行中\s*4/)
  expect(details).toHaveTextContent(/失败\s*1/)
  const distribution = within(details).getByRole('group', { name: '节点状态分布' })
  expect(within(distribution).getByTitle('状态未知 · 1')).toBeVisible()
  expect(within(distribution).getByTitle('待执行 · 1')).toBeVisible()
  await user.click(rows[2])
  const pending = within(details).getByRole('group', { name: '节点 undispatched 的详情' })
  expect(pending).toBeVisible()
  expect(pending).not.toHaveTextContent(/技术详情|批准|收集|派发输入|候选成果|节点成果/)
})

it('operates conversation branches and focus by keyboard and exposes node facts in one disclosure', async () => {
  const focusCalls: Record<string, unknown>[] = []
  const user = openApp((url, init) => {
    if (url === base + '/alpha/focus') {
      const body = JSON.parse(String(init?.body)) as Record<string, unknown>
      focusCalls.push(body)
      return Response.json({ agentId: 'alpha', runId: alpha.runId, conversationId: body.conversationId })
    }
    if (url.startsWith(base + '/history/alpha')) {
      const requested = new URL(url, 'http://owned').searchParams.get('conversationId')
      return Response.json({ ...alpha, dockId: 'history-dock', transcriptConversationId: Number(requested ?? 1),
        messages: [{ entryId: Number(requested ?? 1), role: 'assistant', text: requested === '2' ? 'Child body' : 'Root body' }],
        working: false })
    }
  })
  await launch(user, 'Alpha')
  const rootCall = { callId: 'root-call', mapTitle: '根流程', conversationId: 1, status: 'active',
    nodes: [{ nodeId: 'child', status: 'launched', attemptId: 'child-call', execution: { kind: 'native', conversationId: 2 } }] }
  const childCall = { callId: 'child-call', parentCallId: 'root-call', mapTitle: '子流程', conversationId: 2, status: 'active',
    nodes: [{ nodeId: 'worker', status: 'completed', attemptId: 'worker-call', execution: { kind: 'external', agentId: 'pi-worker' } }] }
  emitSnapshot(alpha, { working: false, focusedConversationId: 1,
    messages: [{ entryId: 1, role: 'assistant', text: 'Root body' }], workflow: { calls: [rootCall, childCall] } })
  const tree = screen.getByRole('region', { name: '会话树' })
  const rootEdge = within(tree).getByRole('button', { name: 'conversation' })
  const branch = within(tree).getByRole('button', { name: 'conversation 的分支', expanded: true })
  branch.focus()
  await user.keyboard(' ')
  expect(branch).toHaveAttribute('aria-expanded', 'false')
  expect(within(tree).queryByRole('button', { name: 'Map manager 子流程' })).not.toBeInTheDocument()
  await user.keyboard('{Enter}')
  const childEdge = within(tree).getByRole('button', { name: 'Map manager 子流程' })
  childEdge.focus()
  await user.keyboard('{Enter}')
  await vi.waitFor(() => expect(focusCalls).toEqual([{ runId: alpha.runId, conversationId: 2 }]))
  await vi.waitFor(() => expect(childEdge).toHaveAttribute('aria-current', 'true'))
  expect(await screen.findByText('Child body')).toBeVisible()
  await vi.waitFor(() => expect(childEdge).toBeEnabled())
  const worker = screen.getByLabelText('节点 worker 已交接')
  await user.click(worker)
  const details = screen.getByRole('group', { name: '节点 worker 的详情' })
  expect(details).toBeVisible()
  expect(worker).toHaveFocus()
  await user.click(within(details).getByText('技术详情'))
  expect(within(details).getByText('pi-worker')).toBeVisible()
  await user.click(worker)
  expect(details).not.toBeVisible()
  rootEdge.focus()
  await user.keyboard(' ')
  await vi.waitFor(() => expect(focusCalls).toHaveLength(2))
  expect(focusCalls[1]).toEqual({ runId: alpha.runId, conversationId: 1 })
  expect(await screen.findByText('Root body')).toBeVisible()
})

it('resolves a filename-only Manager from the Map catalog without renaming the root conversation', async () => {
  const file = 'github-repository-exploration.json'
  const title = 'GitHub 仓库拉取与探索'
  const user = openApp(url => url === '/api/scheduler/maps' ? Response.json({ files: [file], titles: { [file]: title } }) : undefined)
  await launch(user, 'Alpha')
  const call = { callId: 'chief:1', mapTitle: file, conversationId: 2, status: 'active', nodes: [] }
  emitSnapshot(alpha, { working: false, workflow: { calls: [call] } })
  const tree = screen.getByRole('region', { name: '会话树' })
  expect(await within(tree).findByText(title)).toBeVisible()
  expect(within(tree).getByText('conversation')).toBeVisible()
  expect(tree).not.toHaveTextContent(/根|Alpha|github-repository-exploration/)
  await user.click(within(tree).getByRole('button', { name: '查看执行详情：' + title }))
  const details = within(screen.getByRole('region', { name: '执行详情' }))
  expect(details.getByRole('heading', { name: title + ' · 执行中' })).toBeVisible()
})

it('shows direct chief Tasks as read-only delegations and each delegated Map once', async () => {
  const user = openApp()
  await launch(user, 'Alpha')
  const mapCall = { callId: 'chief:1', mapTitle: 'internal.json', mapName: '委派流程', conversationId: 2, status: 'active', nodes: [] }
  emitSnapshot(alpha, { working: false, workflow: { calls: [mapCall] }, tools: [
    { conversationId: 1, entryId: 2, callId: 'task-delegate', name: 'chief_delegate', status: 'done', isError: false,
      target: { kind: 'task', botId: 'worker-bot', taskId: 'leaf', agentId: 'child-agent' },
      resultText: '{"id":"native-task-1","name":"Delegated original Task","taskId":"leaf","stage":"starting"}' },
    { conversationId: 1, entryId: 3, callId: 'map-delegate', name: 'chief_delegate', status: 'done', isError: false,
      target: { kind: 'map', callId: 'chief:1' }, resultText: '{"callId":"chief:1","conversationId":2}' },
  ] })
  const tree = screen.getByRole('region', { name: '会话树' })
  const root = within(tree).getByRole('listitem', { name: 'conversation' })
  const branches = within(root).getByRole('list', { name: 'conversation 的分支' })
  expect([...branches.children].map(item => item.getAttribute('aria-label')))
    .toEqual(['Map manager 委派流程', 'Task 委派 worker-bot'])
  expect(within(tree).getByRole('button', { name: 'Map manager 委派流程' })).toHaveTextContent('委派流程')
  expect(tree).not.toHaveTextContent('internal.json')
  const delegation = within(branches).getByRole('listitem', { name: 'Task 委派 worker-bot' })
  expect(delegation).toHaveTextContent('Task')
  expect(delegation).toHaveTextContent('worker-bot')
  expect(within(delegation).queryByRole('button')).not.toBeInTheDocument()
  expect(screen.queryByRole('region', { name: '执行详情' })).not.toBeInTheDocument()
  expect(within(tree).queryByText('Delegated original Task')).not.toBeInTheDocument()
  expect(within(tree).queryByText('child-agent')).not.toBeInTheDocument()
})

it('keeps a chief Task delegation non-selectable and its input on the root conversation', async () => {
  const requests: { url: string; body: string }[] = []
  const user = openApp((url, init) => {
    if (url !== base + '/alpha/input' || init?.method !== 'POST') return
    const body = String(init.body)
    requests.push({ url, body })
    return Response.json({ agentId: 'alpha', runId: 'run-alpha', requestId: JSON.parse(body).requestId, submissionId: 1 })
  })
  await launch(user, 'Alpha')
  emitSnapshot(alpha, { working: false, messages: [{ entryId: 1, role: 'assistant', text: '根正文' }],
    tools: [{ conversationId: 1, entryId: 2, callId: 'task-delegate', name: 'chief_delegate', status: 'done', isError: false,
      target: { kind: 'task', botId: 'worker-bot', taskId: 'leaf', agentId: 'child-agent' } }] })
  const tree = screen.getByRole('region', { name: '会话树' })
  const item = within(tree).getByRole('listitem', { name: 'Task 委派 worker-bot' })
  expect(within(item).queryByRole('button')).not.toBeInTheDocument()
  await user.click(item)
  expect(within(tree).getByRole('button', { name: 'conversation' })).toHaveAttribute('aria-current', 'true')
  expect(screen.queryByRole('region', { name: '执行详情' })).not.toBeInTheDocument()
  expect(within(screen.getByRole('region', { name: '对话阅读区' })).getByText('根正文')).toBeVisible()
  expect(screen.getByRole('tablist', { name: 'Console Agents' }).querySelectorAll('[role="tab"]')).toHaveLength(1)
  expect(screen.getByRole('textbox', { name: '消息' })).not.toBeDisabled()
  await user.type(screen.getByRole('textbox', { name: '消息' }), 'root input')
  await user.click(screen.getByRole('button', { name: '发送' }))
  await vi.waitFor(() => expect(requests).toHaveLength(1))
  expect(requests[0].url).toBe(base + '/alpha/input')
  expect(JSON.parse(requests[0].body)).toMatchObject({ runId: 'run-alpha', text: 'root input' })
})

it('expands long reports and technical facts in the selected Map without covering the transcript', async () => {
  const report = '审阅正文。'.repeat(100) + '报告结束。'
  const user = openApp()
  await launch(user, 'Alpha')
  const rootCall = { callId: 'call-root', mapTitle: '根流程', conversationId: 1, status: 'active', nodes: [
    { nodeId: 'nested', status: 'succeeded', attemptId: 'dispatch:0', execution: { kind: 'native', conversationId: 2 } },
    { nodeId: 'review', status: 'failed', attemptId: 'dispatch:1', execution: { kind: 'external', agentId: 'pi-leaf' },
      approved: 'manual', collected: false, latestReportBody: report },
    { nodeId: 'script', status: 'unknown', attemptId: 'dispatch:2', execution: { kind: 'script', pid: 4242 } },
    { nodeId: 'finish', status: 'launched', attemptId: 'dispatch:3', execution: { kind: 'end', agentId: 'pi-end' } },
  ] }
  const childCall = { callId: 'dispatch:0', parentCallId: 'call-root', mapTitle: '子流程', conversationId: 2, status: 'active', nodes: [] }
  emitSnapshot(alpha, { working: false, messages: [{ entryId: 1, role: 'assistant', text: '根正文' }],
    workflow: { calls: [rootCall, childCall] } })
  const tree = screen.getByRole('region', { name: '会话树' })
  expect(within(tree).getByRole('button', { name: 'Map manager 子流程' })).toBeVisible()
  expect(tree).not.toHaveTextContent(/review|script|finish|pi-leaf|pi-end/)
  expect(within(tree).queryByRole('group')).not.toBeInTheDocument()
  const details = within(screen.getByRole('region', { name: '执行详情' }))
  const row = details.getByLabelText('节点 review 执行失败')
  expect(row).toHaveTextContent('执行失败')
  const review = details.getByLabelText('节点 review 的详情')
  expect(review).toBeVisible()
  expect(review).toHaveTextContent('人工批准')
  expect(review).toHaveTextContent('未收集')
  expect(within(review).getByText(report)).toBeVisible()
  await user.click(within(review).getByText('技术详情'))
  expect(within(review).getByText('agentId')).toBeVisible()
  expect(within(review).getByText('pi-leaf')).toBeVisible()
  expect(within(review).getByText('attemptId')).toBeVisible()
  expect(within(review).getByText('dispatch:1')).toBeVisible()
  expect(screen.getByRole('region', { name: '对话阅读区' })).toHaveTextContent('根正文')
  await user.click(row)
  expect(review).not.toBeVisible()
  await user.click(details.getByLabelText('节点 finish 已启动'))
  const end = within(details.getByRole('group', { name: '节点 finish 的详情' }))
  await user.click(end.getByText('技术详情'))
  expect(end.getByText('pi-end')).toBeVisible()
  expect(screen.getByRole('region', { name: '对话阅读区' })).toHaveTextContent('根正文')
})

it('updates open node details across snapshots without inventing missing targets or approval facts', async () => {
  const user = openApp()
  await launch(user, 'Alpha')
  const rootCall = { callId: 'call-root', mapTitle: '根流程', conversationId: 1, status: 'active', nodes: [
    { nodeId: 'review', status: 'launched', attemptId: 'dispatch:1', execution: { kind: 'external' } },
    { nodeId: 'script', status: 'unknown', attemptId: 'dispatch:2', execution: { kind: 'script', pid: 4242 } },
    { nodeId: 'finish', status: 'launched', attemptId: 'dispatch:3', execution: { kind: 'end' } },
  ] }
  emitSnapshot(alpha, { working: false, messages: [{ entryId: 1, role: 'assistant', text: '根正文' }],
    workflow: { calls: [rootCall] } })
  const details = within(screen.getByRole('region', { name: '执行详情' }))
  await user.click(details.getByLabelText('节点 review 已启动'))
  const review = details.getByRole('group', { name: '节点 review 的详情' })
  await user.click(within(review).getByText('技术详情'))
  expect(within(review).getByText('dispatch:1')).toBeVisible()
  expect(review).not.toHaveTextContent(/agentId|批准|收集|pending/)
  await user.click(details.getByLabelText('节点 script 状态未知'))
  const script = within(details.getByRole('group', { name: '节点 script 的详情' }))
  await user.click(script.getByText('技术详情'))
  expect(script.getByText('pid')).toBeVisible()
  expect(script.getByText('4242')).toBeVisible()
  await user.click(details.getByLabelText('节点 finish 已启动'))
  expect(details.getByRole('group', { name: '节点 finish 的详情' })).not.toHaveTextContent(/agentId|pending/)
  // Snapshot updates refresh the open details and keep them expanded.
  emitSnapshot(alpha, { working: false, workflow: { calls: [{ ...rootCall, nodes: [
    { nodeId: 'review', status: 'completed', attemptId: 'dispatch:1', execution: { kind: 'external', agentId: 'pi-live' },
      approved: 'auto', collected: true },
    rootCall.nodes[1],
    rootCall.nodes[2],
  ] }] } })
  expect(details.getByLabelText('节点 review 已交接')).toBeVisible()
  expect(within(review).getByText('pi-live')).toBeVisible()
  expect(review).toHaveTextContent('自动批准')
  expect(review).toHaveTextContent('已收集')
  expect(screen.getByRole('region', { name: '对话阅读区' })).toHaveTextContent('根正文')
})

const scriptMap = { callId: 'root', mapTitle: '脚本流程', conversationId: 1, status: 'active' }
const build = { nodeId: 'build', status: 'launched', attemptId: 'dispatch:1', execution: { kind: 'script' } }
const lint = { nodeId: 'lint', status: 'launched', attemptId: 'dispatch:2', execution: { kind: 'script' } }

function savedOutput(lines: string[], lastOutputAt: number, state: 'tracking' | 'finished' = 'tracking'): ScriptOutputObservation {
  return { state, saveFailed: false, preview: { lines, lastOutputAt } }
}

async function openScriptMap(previews: Record<string, ScriptOutputObservation>) {
  const read = vi.fn((ids: string[]): Response | Promise<Response> => Response.json({
    previews: Object.fromEntries(ids.map(id => [id, previews[id]])),
  }))
  const user = openApp((url, init) => {
    if (url === base + '/alpha/script-output-previews') return read(JSON.parse(String(init?.body)).attemptIds)
  })
  await launch(user, 'Alpha')
  vi.useFakeTimers()
  return read
}

async function toggleScript(label: string) {
  const details = within(screen.getByRole('region', { name: '执行详情' }))
  const summary = details.getByLabelText(label, { selector: 'summary' })
  const toggled = Promise.withResolvers<Event>()
  summary.closest('details')!.addEventListener('toggle', toggled.resolve, { once: true })
  await act(async () => {
    summary.click()
    await vi.advanceTimersByTimeAsync(0)
    await toggled.promise
  })
}

function scriptDetails(nodeId: string) {
  const details = within(screen.getByRole('region', { name: '执行详情' }))
  return details.getByRole('group', { name: `节点 ${nodeId} 的详情` })
}

function scriptPreview(nodeId: string) {
  return within(scriptDetails(nodeId)).getByRole('region', { name: '脚本输出预览' })
}

async function advancePreviews(ms: number) {
  await act(async () => { await vi.advanceTimersByTimeAsync(ms) })
}

it('polls only expanded scripts without tool rows and keeps parallel five-line windows separate', async () => {
  const previews = {
    'dispatch:1': savedOutput(['build-1', 'build-2', 'build-3', 'build-4', 'build-5'], 1),
    'dispatch:2': savedOutput(['lint-stdout', 'lint-stderr'], 1),
  }
  const read = await openScriptMap(previews)
  emitSnapshot(alpha, { working: false, workflow: { calls: [{ ...scriptMap, nodes: [build, lint] }] } })
  await advancePreviews(1000)
  expect(read).not.toHaveBeenCalled()
  await toggleScript('节点 build 已启动')
  expect(read).toHaveBeenCalledTimes(1)
  expect(read).toHaveBeenCalledWith(['dispatch:1'])
  expect(scriptPreview('build').querySelector('pre')?.textContent).toBe('build-1\nbuild-2\nbuild-3\nbuild-4\nbuild-5')
  await toggleScript('节点 lint 已启动')
  expect(scriptPreview('lint')).toHaveTextContent('lint-stderr')

  previews['dispatch:1'] = savedOutput(['build-3', 'build-4', 'build-5', 'build-stderr', 'build-partial'], 2)
  previews['dispatch:2'] = savedOutput(['lint-stdout', 'lint-stderr', 'lint-partial'], 2)
  await advancePreviews(500)
  expect(scriptPreview('build').querySelector('pre')?.textContent).toBe('build-3\nbuild-4\nbuild-5\nbuild-stderr\nbuild-partial')
  expect(scriptPreview('lint').querySelector('pre')?.textContent).toBe('lint-stdout\nlint-stderr\nlint-partial')
  expect(screen.getByRole('region', { name: '对话阅读区' })).not.toHaveTextContent(/build-partial|lint-partial/)

  await toggleScript('节点 build 已启动')
  read.mockClear()
  await advancePreviews(500)
  expect(read).toHaveBeenCalledTimes(1)
  expect(read).toHaveBeenCalledWith(['dispatch:2'])
  await toggleScript('节点 lint 已启动')
  read.mockClear()
  await advancePreviews(1000)
  expect(read).not.toHaveBeenCalled()
})

it('shares the tool read with the expanded script and isolates a retry from a late original response and report', async () => {
  const previews = {
    'dispatch:1': savedOutput(['original-live'], 1),
    'dispatch:3': savedOutput(['retry-output'], 3),
  }
  const read = await openScriptMap(previews)
  const tools = [{ conversationId: 1, entryId: 1, callId: 'first-dispatch', name: 'dispatch', status: 'done',
    dispatchAttempt: { attemptId: 'dispatch:1', script: true } }]
  const toolPreview = () => within(screen.getByRole('region', { name: '对话阅读区' })).getByRole('region', { name: '脚本输出预览' })
  const original = { ...build, status: 'failed', latestReportBody: '原尝试报告' }
  emitSnapshot(alpha, { working: false, tools, workflow: { calls: [{ ...scriptMap, nodes: [original] }] } })
  act(() => screen.getByRole('button', { name: '显示工具详情' }).click())
  await advancePreviews(0)
  expect(toolPreview()).toHaveTextContent('original-live')
  expect(screen.getByLabelText('节点 build 执行失败')).toBeVisible()
  expect(scriptPreview('build')).toHaveTextContent('original-live')
  expect(scriptDetails('build')).toHaveTextContent('原尝试报告')
  expect(read).toHaveBeenCalledTimes(1)
  expect(read).toHaveBeenCalledWith(['dispatch:1'])

  const late = Promise.withResolvers<Response>()
  read.mockClear().mockReturnValueOnce(late.promise)
  await advancePreviews(500)
  expect(read).toHaveBeenCalledTimes(1)
  expect(read).toHaveBeenCalledWith(['dispatch:1'])
  previews['dispatch:1'] = savedOutput(['original-final'], 2, 'finished')
  const retry = { ...build, attemptId: 'dispatch:3' }
  emitSnapshot(alpha, { working: false, tools, workflow: { calls: [{ ...scriptMap, nodes: [retry] }] } })
  expect(scriptDetails('build')).not.toHaveTextContent(/原尝试报告|original-/)
  await advancePreviews(0)
  expect(scriptPreview('build')).toHaveTextContent('retry-output')
  expect(toolPreview()).toHaveTextContent('original-final')
  const reported = { ...retry, status: 'completed', latestReportBody: '重试报告' }
  emitSnapshot(alpha, { working: false, tools, workflow: { calls: [{ ...scriptMap, nodes: [reported] }] } })
  await act(async () => late.resolve(Response.json({ previews: { 'dispatch:1': savedOutput(['original-stale'], 1) } })))
  expect(scriptDetails('build')).toHaveTextContent('重试报告')
  expect(scriptDetails('build')).not.toHaveTextContent(/原尝试报告|original-/)
  expect(scriptPreview('build').querySelector('pre')?.textContent).toBe('retry-output')
  expect(toolPreview().querySelector('pre')?.textContent).toBe('original-final')
  expect(toolPreview()).toHaveTextContent('执行已结束')
})

it('distinguishes a script with no saved output from an unreadable preview without using reports as logs', async () => {
  await openScriptMap({
    'dispatch:1': { state: 'missing', saveFailed: false },
    'dispatch:2': { state: 'unavailable', saveFailed: false },
  })
  emitSnapshot(alpha, { working: false, workflow: { calls: [{ ...scriptMap, nodes: [
    { ...build, status: 'completed', latestReportBody: '构建成果', collected: true },
    { ...lint, status: 'completed', latestReportBody: '检查成果', collected: true },
  ] }] } })
  await toggleScript('节点 build 已交接')
  await toggleScript('节点 lint 已交接')
  expect(scriptDetails('build')).toHaveTextContent('构建成果')
  expect(scriptPreview('build')).toHaveTextContent('无已保存的输出预览')
  expect(scriptPreview('build')).not.toHaveTextContent(/无法读取|构建成果/)
  expect(scriptDetails('lint')).toHaveTextContent('检查成果')
  expect(scriptPreview('lint')).toHaveTextContent('无法读取脚本输出预览')
  expect(scriptPreview('lint')).not.toHaveTextContent(/无已保存|检查成果/)
})

it.each([['finished', '已结束'], ['cancelled', '已取消']])('retains saved output across a failed read and the final preview after the Map is %s', async (status, label) => {
  const previews = { 'dispatch:1': savedOutput(['saved-partial'], 1) }
  const read = await openScriptMap(previews)
  emitSnapshot(alpha, { working: false, workflow: { calls: [{ ...scriptMap, nodes: [build] }] } })
  await toggleScript('节点 build 已启动')
  expect(scriptPreview('build')).toHaveTextContent('正在跟踪')
  expect(scriptPreview('build')).toHaveTextContent('saved-partial')
  read.mockResolvedValueOnce(Response.json({}, { status: 502 }))
  await advancePreviews(500)
  expect(scriptPreview('build')).toHaveTextContent('无法读取脚本输出预览')
  expect(scriptPreview('build')).toHaveTextContent('saved-partial')

  previews['dispatch:1'] = savedOutput(['saved-partial-done'], 2, 'finished')
  const ended = { ...build, status: status === 'finished' ? 'completed' : 'unknown' }
  emitSnapshot(alpha, { working: false, workflow: { calls: [{ ...scriptMap, status, nodes: [ended] }] } })
  await advancePreviews(500)
  const details = within(screen.getByRole('region', { name: '执行详情' }))
  expect(details.getByRole('heading', { name: `脚本流程 · ${label}` })).toBeVisible()
  expect(scriptPreview('build')).toHaveTextContent('执行已结束')
  expect(scriptPreview('build')).not.toHaveTextContent(/正在跟踪|无法读取/)
  read.mockClear()
  await advancePreviews(1000)
  expect(read).not.toHaveBeenCalled()
  expect(scriptPreview('build').querySelector('pre')?.textContent).toBe('saved-partial-done')
})

it('locates the first failed Manager in tree order and counts only current failures across retries', async () => {
  const focusCalls: number[] = []
  const user = openApp((url, init) => {
    if (url === base + '/alpha/focus') {
      const { runId, conversationId } = JSON.parse(String(init?.body))
      focusCalls.push(conversationId)
      return Response.json({ agentId: alpha.agentId, runId, conversationId })
    }
    if (url.startsWith(base + '/history/alpha')) {
      const id = Number(new URL(url, 'http://owned').searchParams.get('conversationId'))
      return Response.json({ ...alpha, dockId: 'history-dock', transcriptConversationId: id, working: false,
        messages: [{ entryId: id, role: 'assistant', text: `正文 ${id}` }] })
    }
  })
  await launch(user, 'Alpha')
  const parent = { callId: 'chief:2', mapTitle: '父流程', conversationId: 2, status: 'active',
    nodes: [{ nodeId: 'nested', status: 'waiting-child', attemptId: 'dispatch:12' }] }
  const nested = { callId: 'dispatch:12', parentCallId: 'chief:2', mapTitle: '子流程', conversationId: 3, status: 'active' }
  const sibling = { callId: 'chief:10', mapTitle: '并行流程', conversationId: 4, status: 'active' }
  const review = { nodeId: 'review', attemptId: 'dispatch:13', status: 'launched' }
  const emitReviewStatus = (node: typeof review, siblingStatus: string) => emitSnapshot(alpha, { working: false, workflow: { calls: [
    { ...sibling, nodes: [{ nodeId: 'review', attemptId: 'dispatch:11', status: siblingStatus }] },
    { ...nested, nodes: [node] }, parent,
  ] } })
  const button = (name: string) => screen.getByRole('button', { name })
  const reviewDetails = () => screen.getByLabelText('节点 review 的详情')
  emitReviewStatus(review, 'launched')
  await user.click(button('父流程 的分支'))
  await user.click(button('conversation 的分支'))
  await user.click(button('会话树'))
  const composer = screen.getByRole('textbox', { name: '消息' })
  await user.type(composer, 'chief draft')
  const failed = { ...review, status: 'failed' }
  emitReviewStatus(failed, 'failed')
  expect(button('2 失败')).toBeVisible()
  expect(button('会话树')).toHaveAttribute('aria-expanded', 'false')
  expect(composer).toHaveFocus()
  expect(composer).toHaveValue('chief draft')
  expect(focusCalls).toEqual([])

  await user.click(button('2 失败'))
  expect(composer).toHaveValue('chief draft')
  expect(screen.getByRole('region', { name: '执行详情' })).toHaveAttribute('data-detached', 'true')
  expect(button('conversation')).toHaveTextContent('2 失败')
  expect(button('Map manager 父流程')).toHaveTextContent('1 失败')
  expect(button('Map manager 子流程')).toHaveTextContent('1 失败')
  expect(button('conversation')).toHaveAttribute('aria-current', 'true')
  expect(button('Map manager 并行流程')).toHaveTextContent('1 失败')
  expect(reviewDetails()).toBeVisible()
  await user.click(button('2 失败'))
  expect(focusCalls).toEqual([])
  await user.click(screen.getByLabelText('节点 review 执行失败'))
  emitReviewStatus(failed, 'failed')
  expect(button('2 失败')).toBeVisible()
  expect(reviewDetails()).not.toBeVisible()
  await user.click(button('Map manager 并行流程'))
  expect(await screen.findByText('正文 4')).toBeVisible()
  expect(reviewDetails()).toBeVisible()
  await user.click(button('Map manager 子流程'))
  expect(await screen.findByText('正文 3')).toBeVisible()
  expect(reviewDetails()).not.toBeVisible()

  const retry = { ...review, attemptId: 'dispatch:14' }
  emitReviewStatus(retry, 'failed')
  expect(button('1 失败')).toBeVisible()
  expect(button('Map manager 子流程')).not.toHaveTextContent('失败')
  expect(button('Map manager 父流程')).not.toHaveTextContent('失败')
  expect(button('Map manager 并行流程')).toHaveTextContent('1 失败')
  expect(screen.getByLabelText('节点 review 已启动')).toBeVisible()
  emitReviewStatus({ ...retry, status: 'succeeded' }, 'failed')
  expect(button('1 失败')).toBeVisible()
  expect(screen.getByLabelText('节点 review 待交接')).toBeVisible()
  expect(reviewDetails()).not.toBeVisible()
  emitReviewStatus({ ...failed, attemptId: 'dispatch:15' }, 'failed')
  expect(button('2 失败')).toBeVisible()
  expect(reviewDetails()).toBeVisible()
  expect(focusCalls).toEqual([4, 3])
})

it('highlights an unlinked first failure without switching to another failed Manager', async () => {
  const requests: string[] = []
  const user = openApp(url => { requests.push(url); return undefined })
  await launch(user, 'Alpha')
  const parent = { callId: 'chief:1', mapTitle: '父流程', conversationId: 2, status: 'active',
    nodes: [{ nodeId: 'nested', status: 'waiting-child', attemptId: 'dispatch:1' }] }
  const unavailable = { callId: 'dispatch:1', parentCallId: 'chief:1', mapTitle: '未关联', status: 'cancelled',
    nodes: [{ nodeId: 'review', attemptId: 'dispatch:2', status: 'failed' }] }
  const linked = { callId: 'chief:2', mapTitle: '并行流程', conversationId: 3, status: 'active',
    nodes: [{ nodeId: 'audit', attemptId: 'dispatch:3', status: 'failed' }] }
  emitSnapshot(alpha, { working: false, workflow: { calls: [linked, parent, unavailable] },
    messages: [{ entryId: 1, role: 'assistant', text: 'chief body' }] })
  const target = () => screen.getByRole('button', { name: 'Map manager 未关联' })
  expect(target()).not.toHaveAttribute('data-located', 'true')
  await user.click(screen.getByRole('button', { name: '父流程 的分支' }))
  await user.click(screen.getByRole('button', { name: '会话树' }))
  await user.type(screen.getByRole('textbox', { name: '消息' }), 'chief draft')
  await user.click(screen.getByRole('button', { name: '2 失败' }))
  expect(target()).toBeDisabled()
  expect(target()).toHaveTextContent('会话不可用')
  expect(target()).toHaveTextContent('1 失败')
  expect(target()).toHaveAttribute('data-located', 'true')
  expect(target()).not.toHaveAttribute('aria-current')
  expect(screen.getByRole('button', { name: 'conversation' })).toHaveAttribute('aria-current', 'true')
  expect(screen.getByRole('button', { name: 'Map manager 并行流程' })).toHaveTextContent('1 失败')
  expect(screen.getByLabelText('节点 review 的详情')).toBeVisible()
  expect(screen.getByText('chief body')).toBeVisible()
  expect(screen.getByRole('textbox', { name: '消息' })).toHaveValue('chief draft')
  expect(requests.filter(url => url.endsWith('/focus'))).toEqual([])
})

it('opens simultaneous failures once per run even when calls, nodes and attempt IDs match', async () => {
  const user = openApp()
  const alphaTab = await launch(user, 'Alpha')
  const review = { nodeId: 'review', status: 'failed', attemptId: 'dispatch:1' }
  const audit = { nodeId: 'audit', status: 'failed', attemptId: 'dispatch:2' }
  const root = { callId: 'root', mapTitle: '根流程', conversationId: 1, status: 'active' }
  const failures = { working: false, workflow: { calls: [{ ...root, nodes: [review, audit] }] } }
  emitSnapshot(alpha, failures)
  const details = () => within(screen.getByRole('region', { name: '执行详情' }))
  expect(details().getByLabelText('节点 review 的详情')).toBeVisible()
  expect(details().getByLabelText('节点 audit 的详情')).toBeVisible()
  await user.click(details().getByLabelText('节点 review 执行失败'))
  const betaTab = await launch(user, 'Beta')
  emitSnapshot(beta, { working: false, workflow: { calls: [{ ...root, nodes: [review] }] } })
  expect(screen.getByRole('button', { name: '1 失败' })).toBeVisible()
  expect(details().getByLabelText('节点 review 的详情')).toBeVisible()
  emitSnapshot(alpha, failures)
  await user.click(alphaTab)
  expect(screen.getByRole('button', { name: '2 失败' })).toBeVisible()
  expect(details().getByLabelText('节点 review 的详情')).not.toBeVisible()
  expect(details().getByLabelText('节点 audit 的详情')).toBeVisible()
  await user.click(betaTab)
  expect(details().getByLabelText('节点 review 的详情')).toBeVisible()
})

it('renders each loaded conversation phase only on conversation rows', async () => {
  const user = openApp()
  await launch(user, 'Alpha')
  const managed = [
    ['子流程 2', 2, 'tools'], ['子流程 3', 3, 'waiting'], ['子流程 4', 4, 'after-run'],
    ['子流程 5', 5, 'idle'], ['子流程 6', 6, 'failed'],
  ] as const
  const rootCall = { callId: 'root-call', mapTitle: '根流程', conversationId: 1, status: 'active', nodes: [
    ...managed.map(([, conversationId]) => ({ nodeId: `node-${conversationId}`, status: 'launched',
      attemptId: `map-${conversationId}`, execution: { kind: 'native', conversationId } })),
    { nodeId: 'virtual', status: 'launched', attemptId: 'dispatch-virtual', execution: { kind: 'external', agentId: 'pi-leaf' } },
  ] }
  const childCalls = managed.map(([mapTitle, conversationId]) => ({ callId: `map-${conversationId}`,
    parentCallId: 'root-call', mapTitle, conversationId, status: 'active', nodes: [] }))
  emitSnapshot(alpha, { working: false, focusedConversationId: 1,
    messages: [{ entryId: 1, role: 'assistant', text: '根正文' }],
    phases: [{ conversationId: 1, phase: 'generating' as const },
      ...managed.map(([, conversationId, phase]) => ({ conversationId, phase }))],
    workflow: { calls: [rootCall, ...childCalls] } })
  const tree = screen.getByRole('region', { name: '会话树' })
  const edge = (name: string) => within(tree).getByRole('button', { name })
  const rootEdge = edge('conversation')
  expect(rootEdge).toHaveAttribute('data-phase', 'generating')
  expect(rootEdge).toHaveTextContent('生成中')
  expect(rootEdge).not.toHaveTextContent('执行中')
  expect(rootEdge.querySelector('.console-tree-flow')).not.toBeNull()
  expect(screen.queryByRole('button', { name: /^\d+ 失败$/ })).not.toBeInTheDocument()
  const expected = [['子流程 2', 'tools', '工具中'], ['子流程 3', 'waiting', '等待中'],
    ['子流程 4', 'after-run', '运行后'], ['子流程 5', 'idle', '空闲'], ['子流程 6', 'failed', '失败']] as const
  for (const [name, phase, label] of expected) {
    const control = edge(`Map manager ${name}`)
    expect(control).toHaveAttribute('data-phase', phase)
    expect(control).toHaveTextContent(label)
    expect(control).not.toHaveTextContent('执行中')
    if (phase === 'tools') expect(control.querySelector('.console-tree-flow')).not.toBeNull()
  }
  expect(within(tree).queryByText('virtual')).not.toBeInTheDocument()
  const task = screen.getByLabelText('节点 virtual 已启动')
  expect(task).not.toHaveAttribute('data-phase')
  expect(task.querySelector('.console-tree-flow')).toBeNull()
  expect(task).not.toHaveTextContent(/生成中|工具中|等待中|运行后|空闲|失败/)

  emitSnapshot(alpha, { working: false, focusedConversationId: 1,
    phases: [{ conversationId: 1, phase: 'idle' }, { conversationId: 6, phase: 'failed' }],
    workflow: { calls: [rootCall, { ...childCalls[4], status: 'cancelled' }] } })
  expect(rootEdge).toHaveTextContent('空闲')
  expect(screen.getByRole('heading', { name: '根流程 · 执行中' })).toBeVisible()
  expect(edge('Map manager 子流程 6')).toHaveTextContent('失败')
  expect(screen.queryByRole('button', { name: /^\d+ 失败$/ })).not.toBeInTheDocument()
})

it('keeps node details free of Task metadata and never reads child Agent history', async () => {
  const requests: string[] = []
  const user = openApp(url => { requests.push(url); return undefined })
  await launch(user, 'Alpha')
  const rootCall = { callId: 'call-root', mapTitle: '根流程', conversationId: 1, status: 'active', nodes: [
    { nodeId: 'review', status: 'launched', attemptId: 'dispatch:1', execution: { kind: 'external', agentId: 'pi-leaf' },
      taskName: 'Secret Task', model: 'secret-model', thinking: 'high', dock: 'secret-dock' },
  ] }
  const historyReads = requests.filter(url => /\/history([/?]|$)/.test(url))
  emitSnapshot(alpha, { working: false, tools: [{ conversationId: 1, entryId: 2, callId: 'delegation',
    name: 'chief_delegate', summary: 'Bot workflow · Map · 已接纳', status: 'done' }], workflow: { calls: [rootCall] } })
  await user.click(screen.getByRole('button', { name: '显示工具详情' }))
  expect(screen.getByText('Bot workflow · Map · 已接纳')).toBeVisible()
  expect(historyReads).toEqual([])
  await user.click(screen.getByLabelText('节点 review 已启动'))
  const details = screen.getByRole('group', { name: '节点 review 的详情' })
  for (const text of ['Task 名称', 'Secret Task', 'secret-model', 'secret-dock', 'model', 'thinking', 'dock', 'high']) {
    expect(details).not.toHaveTextContent(text)
  }
  expect(details).toHaveTextContent('agentId')
  expect(details).toHaveTextContent('pi-leaf')
  expect(requests.filter(url => /\/history([/?]|$)/.test(url))).toEqual([])
})

it('omits the orchestration controls and empty tree for a plain Agent', async () => {
  const user = openApp()
  await launch(user, 'Alpha')
  const expectPlainAgent = () => {
    expect(screen.queryByRole('button', { name: /会话树|执行详情/ })).not.toBeInTheDocument()
    expect(screen.queryByRole('region', { name: /会话树|执行详情/ })).not.toBeInTheDocument()
    expect(screen.queryByText('尚无 Map 分支。')).not.toBeInTheDocument()
    expect(screen.getByRole('region', { name: '对话阅读区' })).toBeVisible()
  }
  expectPlainAgent()
  emitSnapshot(alpha, { working: false, workflow: { calls: [] } })
  expectPlainAgent()
})

async function openMobileAlpha(focusResponse?: Promise<Response>) {
  const media = Object.assign(new EventTarget(), { matches: true })
  vi.stubGlobal('matchMedia', () => media)
  const focusCalls: number[] = []
  const user = openApp((url, init) => {
    if (url === base + '/alpha/focus') {
      const { runId, conversationId } = JSON.parse(String(init?.body))
      focusCalls.push(conversationId)
      return focusResponse ?? Response.json({ agentId: alpha.agentId, runId, conversationId })
    }
    if (url.startsWith(base + '/history/alpha')) {
      const id = Number(new URL(url, 'http://owned').searchParams.get('conversationId') ?? alpha.conversationId)
      return Response.json({ ...alpha, dockId: 'history-dock', transcriptConversationId: id, working: false,
        messages: [{ entryId: id, role: 'assistant', text: `正文 ${id}` }] })
    }
  })
  await submitLaunch(user)
  await screen.findByRole('button', { name: '切换会话' })
  function setMobile(matches: boolean) {
    media.matches = matches
    act(() => { media.dispatchEvent(new Event('change')) })
  }
  return { user, focusCalls, setMobile }
}

function drawer() {
  return within(screen.getByRole('dialog', { name: '编排详情' }))
}

it('console:mobile keeps the chief selected and reports a rejected Manager switch inside the drawer', async () => {
  const focus = Promise.withResolvers<Response>()
  const { user, focusCalls } = await openMobileAlpha(focus.promise)
  const manager = { callId: 'chief:1', mapTitle: '委派流程', conversationId: 2, status: 'active', nodes: [] }
  emitSnapshot(alpha, { working: false, workflow: { calls: [manager] },
    messages: [{ entryId: 1, role: 'assistant', text: 'Chief reply' }] })
  await user.type(screen.getByRole('textbox', { name: '消息' }), 'chief draft')
  await user.click(screen.getByRole('button', { name: '会话树', expanded: false }))
  await user.click(drawer().getByRole('button', { name: 'Map manager 委派流程' }))
  expect(focusCalls).toEqual([2])
  expect(drawer().getByRole('button', { name: 'conversation', current: true })).toBeVisible()
  expect(drawer().queryByRole('region', { name: '执行详情' })).not.toBeInTheDocument()
  const message = '当前运行无法切换会话。'
  await act(() => focus.resolve(Response.json({ code: 'console-focus-unavailable', message }, { status: 409 })))
  expect(await drawer().findByRole('alert')).toHaveTextContent(message)
  expect(drawer().getByRole('button', { name: 'conversation', current: true })).toBeEnabled()
  expect(drawer().getByRole('button', { name: 'Map manager 委派流程' })).toBeEnabled()
  await user.click(drawer().getByRole('button', { name: '关闭' }))
  expect(screen.getByText('Chief reply')).toBeVisible()
  expect(screen.getByRole('textbox', { name: '消息' })).toHaveValue('chief draft')
})

it('console:mobile leaves a direct Task read-only without closing the tree or requesting focus', async () => {
  const { user, focusCalls } = await openMobileAlpha()
  emitSnapshot(alpha, { working: false, tools: [
    { conversationId: 1, entryId: 2, callId: 'task-delegate', name: 'chief_delegate', status: 'done', isError: false,
      target: { kind: 'task', botId: 'worker-bot', taskId: 'leaf', agentId: 'child-agent' } },
  ] })
  await user.click(screen.getByRole('button', { name: '会话树' }))
  const task = drawer().getByRole('listitem', { name: 'Task 委派 worker-bot' })
  expect(within(task).queryByRole('button')).not.toBeInTheDocument()
  await user.click(task)
  expect(drawer().getByRole('button', { name: 'conversation', current: true })).toBeVisible()
  expect(drawer().queryByRole('region', { name: '执行详情' })).not.toBeInTheDocument()
  expect(focusCalls).toEqual([])
})

it('console:mobile locates a failed Manager, revisits it without refocusing and closes on the ordinary root', async () => {
  const { user, focusCalls } = await openMobileAlpha()
  const manager = { callId: 'chief:1', mapTitle: '委派流程', conversationId: 2, status: 'active',
    nodes: [{ nodeId: 'review', attemptId: 'dispatch:1', status: 'failed' }] }
  emitSnapshot(alpha, { working: false, workflow: { calls: [manager] } })
  await user.click(screen.getByRole('button', { name: '1 失败' }))
  expect(await drawer().findByRole('heading', { name: '委派流程 · 执行中' })).toBeVisible()
  expect(drawer().getByLabelText('节点 review 的详情')).toBeVisible()
  expect(drawer().queryByRole('region', { name: '会话树' })).not.toBeInTheDocument()
  await user.click(drawer().getByRole('button', { name: '返回会话树' }))
  expect(drawer().queryByRole('region', { name: '执行详情' })).not.toBeInTheDocument()
  expect(focusCalls).toEqual([])
  await user.click(drawer().getByRole('button', { name: 'Map manager 委派流程' }))
  expect(screen.queryByRole('dialog', { name: '编排详情' })).not.toBeInTheDocument()
  await user.click(screen.getByRole('button', { name: '执行详情' }))
  expect(drawer().getByRole('region', { name: '执行详情' })).toBeVisible()
  expect(focusCalls).toEqual([2])
  await user.click(drawer().getByRole('button', { name: '返回会话树' }))
  await user.click(drawer().getByRole('button', { name: 'conversation' }))
  expect(await screen.findByText('正文 1')).toBeVisible()
  expect(screen.queryByRole('dialog', { name: '编排详情' })).not.toBeInTheDocument()
  expect(focusCalls).toEqual([2, 1])
})

it('console:mobile reveals an unavailable failure in a collapsed branch without leaving the selected Manager', async () => {
  const { user, focusCalls } = await openMobileAlpha()
  const root = { callId: 'root', mapTitle: '根流程', conversationId: 1, status: 'active',
    nodes: [{ nodeId: 'nested', status: 'waiting-child', attemptId: 'dispatch:1' }] }
  const child = { callId: 'dispatch:1', parentCallId: 'root', mapTitle: '未关联', status: 'cancelled',
    nodes: [{ nodeId: 'review', attemptId: 'dispatch:2', status: 'failed' }] }
  emitSnapshot(alpha, { working: false, workflow: { calls: [root, child] } })
  await user.click(screen.getByRole('button', { name: '会话树' }))
  await user.click(drawer().getByRole('button', { name: 'conversation 的分支' }))
  expect(drawer().queryByRole('button', { name: 'Map manager 未关联' })).not.toBeInTheDocument()
  await user.click(drawer().getByRole('button', { name: '关闭' }))
  await user.click(screen.getByRole('button', { name: '1 失败' }))
  expect(drawer().getByLabelText('节点 review 的详情')).toBeVisible()
  await user.click(drawer().getByRole('button', { name: '返回会话树' }))
  const target = drawer().getByRole('button', { name: 'Map manager 未关联' })
  expect(target).toBeDisabled()
  expect(target).toHaveTextContent('会话不可用')
  expect(target).toHaveTextContent('1 失败')
  expect(drawer().getByRole('button', { name: 'conversation', current: true })).toBeVisible()
  expect(drawer().queryByRole('region', { name: '执行详情' })).not.toBeInTheDocument()
  expect(focusCalls).toEqual([])
})

it('console:mobile opens a lone root Manager directly without offering a tree', async () => {
  const { user, focusCalls } = await openMobileAlpha()
  const root = { callId: 'root', mapTitle: '根流程', conversationId: 1, status: 'active', nodes: [] }
  emitSnapshot(alpha, { working: false, workflow: { calls: [root] } })
  expect(screen.queryByRole('dialog', { name: '编排详情' })).not.toBeInTheDocument()
  expect(screen.queryByRole('button', { name: '会话树' })).not.toBeInTheDocument()
  await user.click(screen.getByRole('button', { name: '执行详情', expanded: false }))
  expect(drawer().getByRole('heading', { name: '根流程 · 执行中' })).toBeVisible()
  expect(drawer().queryByRole('button', { name: '返回会话树' })).not.toBeInTheDocument()
  expect(drawer().queryByRole('region', { name: '会话树' })).not.toBeInTheDocument()
  expect(focusCalls).toEqual([])
})

it('console:mobile remembers only the drawer height independently of the desktop panel choice', async () => {
  const { user, focusCalls, setMobile } = await openMobileAlpha()
  const manager = { callId: 'chief:1', mapTitle: '委派流程', conversationId: 2, status: 'active', nodes: [] }
  emitSnapshot(alpha, { working: false, workflow: { calls: [manager] } })
  setMobile(false)
  await user.click(screen.getByRole('button', { name: '会话树', expanded: true }))
  setMobile(true)
  await user.click(screen.getByRole('button', { name: '会话树', expanded: false }))
  drawer().getByRole('button', { name: '切换至半屏' }).focus()
  await user.keyboard('{Enter}')
  expect(drawer().getByRole('button', { name: '展开至全屏' })).toBeVisible()
  setMobile(false)
  expect(screen.queryByRole('dialog', { name: '编排详情' })).not.toBeInTheDocument()
  await user.click(screen.getByRole('button', { name: '会话树', expanded: false }))
  expect(screen.getByRole('separator', { name: '调整会话列表宽度' })).toBeVisible()
  setMobile(true)
  expect(screen.queryByRole('dialog', { name: '编排详情' })).not.toBeInTheDocument()
  await user.click(screen.getByRole('button', { name: '会话树', expanded: false }))
  expect(drawer().getByRole('button', { name: '展开至全屏' })).toBeVisible()
  expect(focusCalls).toEqual([])
})

it.each(['available', 'disabled'])('shares the desktop panel choice across Agents and layout changes with storage %s', async storage => {
  if (storage === 'disabled') vi.stubGlobal('localStorage', undefined)
  const user = openApp()
  const alphaTab = await launch(user, 'Alpha')
  const alphaRoot = { callId: 'root-alpha', mapTitle: 'Alpha 流程', conversationId: 1, status: 'active', nodes: [] }
  emitSnapshot(alpha, { working: false, workflow: { calls: [alphaRoot] } })
  const separator = () => screen.queryByRole('separator', { name: '调整执行详情宽度' })
  expect(screen.getByRole('region', { name: '执行详情' })).toBeVisible()
  expect(separator()).toBeVisible()
  await user.click(screen.getByRole('button', { name: '执行详情', expanded: true }))
  expect(screen.queryByRole('region', { name: '执行详情' })).not.toBeInTheDocument()
  expect(separator()).not.toBeInTheDocument()

  const betaTab = await launch(user, 'Beta')
  expect(screen.queryByRole('button', { name: /会话树|执行详情/ })).not.toBeInTheDocument()
  expect(separator()).not.toBeInTheDocument()
  await user.click(alphaTab)
  expect(screen.getByRole('button', { name: '执行详情', expanded: false })).toBeVisible()
  await user.click(betaTab)
  const betaRoot = { callId: 'root-beta', mapTitle: 'Beta 流程', conversationId: 1, status: 'active',
    nodes: [{ nodeId: 'nested', status: 'pending' }] }
  emitSnapshot(beta, { working: false, workflow: { calls: [betaRoot] } })
  expect(screen.getByRole('button', { name: '执行详情', expanded: false })).toBeVisible()
  const parent = { ...betaRoot, nodes: [{ nodeId: 'nested', status: 'waiting-child', attemptId: 'dispatch:1' }] }
  const child = { callId: 'dispatch:1', parentCallId: 'root-beta', mapTitle: '子流程', conversationId: 2, status: 'active', nodes: [] }
  emitSnapshot(beta, { working: false, workflow: { calls: [parent, child] } })
  expect(screen.getByRole('region', { name: '会话树' })).toBeVisible()
  expect(separator()).not.toBeInTheDocument()
  await user.click(screen.getByRole('button', { name: '执行详情', expanded: false }))
  expect(screen.getByRole('button', { name: 'Map manager 子流程' })).toBeVisible()
  expect(screen.getByRole('heading', { name: 'Beta 流程 · 执行中' })).toBeVisible()
  expect(separator()).toBeVisible()
  await user.click(alphaTab)
  expect(screen.getByRole('heading', { name: 'Alpha 流程 · 执行中' })).toBeVisible()
  expect(screen.getByRole('button', { name: '执行详情', expanded: true })).toBeVisible()
})

it.each([true, false])('keeps the root Manager and draft when a child arrives with details expanded=%s', async expanded => {
  const requests: string[] = []
  const user = openApp(url => { requests.push(url); return undefined })
  await launch(user, 'Alpha')
  const rootCall = { callId: 'call-root', mapTitle: '根流程', conversationId: 1, status: 'active', nodes: [
    { nodeId: 'first', status: 'launched', attemptId: 'dispatch:2', execution: { kind: 'external', agentId: 'pi-first' } },
    { nodeId: 'nested', status: 'pending' },
    { nodeId: 'undispatched', status: 'pending' },
  ] }
  emitSnapshot(alpha, { working: false, workflow: { calls: [rootCall] }, messages: [{ entryId: 1, role: 'assistant', text: '根正文' }] })
  const toggle = screen.getByRole('button', { name: '执行详情', expanded: true })
  expect(screen.queryByRole('region', { name: '会话树' })).not.toBeInTheDocument()
  expect(screen.queryByRole('button', { name: '会话树' })).not.toBeInTheDocument()
  expect(screen.getByRole('heading', { name: '根流程 · 执行中' })).toBeVisible()
  expect(screen.getByLabelText('节点 nested 待执行')).toBeVisible()
  const composer = screen.getByRole('textbox', { name: '消息' })
  await user.type(composer, 'draft')
  if (!expanded) await user.click(toggle)
  const parent = { ...rootCall, nodes: [rootCall.nodes[0],
    { nodeId: 'nested', status: 'waiting-child', attemptId: 'dispatch:4', execution: { kind: 'native', conversationId: 2 } },
    rootCall.nodes[2]] }
  const childCall = { callId: 'dispatch:4', parentCallId: 'call-root', mapTitle: '子流程', conversationId: 2, status: 'active', nodes: [
    { nodeId: 'worker', status: 'completed', attemptId: 'dispatch:5', execution: { kind: 'external', agentId: 'pi-worker' } },
  ] }
  emitSnapshot(alpha, { working: false, workflow: { calls: [parent, childCall] } })
  const treeToggle = screen.getByRole('button', { name: '会话树', expanded: true })
  expect(screen.getByRole('button', { name: '执行详情', expanded })).toBeVisible()
  await user.click(treeToggle)
  expect(screen.queryByRole('region', { name: '会话树' })).not.toBeInTheDocument()
  expect(Boolean(screen.queryByRole('region', { name: '执行详情' }))).toBe(expanded)
  expect(screen.getByText('根正文')).toBeVisible()
  await user.type(composer, ' edited')
  if (!expanded) await user.click(toggle)
  await user.click(treeToggle)
  const tree = screen.getByRole('region', { name: '会话树' })
  const root = within(tree).getByRole('button', { name: 'conversation' })
  expect(root).toHaveAttribute('aria-current', 'true')
  expect(root).toHaveTextContent('执行中')
  expect(within(tree).getByRole('button', { name: 'Map manager 子流程' })).toHaveTextContent('执行中')
  const details = within(screen.getByRole('region', { name: '执行详情' }))
  expect(details.getByRole('heading', { name: '根流程 · 执行中' })).toBeVisible()
  expect(details.getByLabelText('节点 first 已启动')).toBeVisible()
  expect(details.getByLabelText('节点 nested 等待子流程')).toBeVisible()
  expect(details.getByLabelText('节点 undispatched 待执行')).toBeVisible()
  expect(details.queryByText('worker')).not.toBeInTheDocument()
  expect(composer).toHaveValue('draft edited')
  expect(requests.filter(url => url.endsWith('/focus'))).toEqual([])
})

it('distinguishes same-title Maps and allows a late Manager association without stealing focus', async () => {
  const focusCalls: number[] = []
  const user = openApp((url, init) => {
    if (url === base + '/alpha/focus') {
      const { runId, conversationId } = JSON.parse(String(init?.body))
      focusCalls.push(conversationId)
      return Response.json({ agentId: alpha.agentId, runId, conversationId })
    }
    if (url.startsWith(base + '/history/alpha')) {
      const id = Number(new URL(url, 'http://owned').searchParams.get('conversationId') ?? 1)
      return Response.json({ ...alpha, dockId: 'history-dock', transcriptConversationId: id, working: false,
        messages: [{ entryId: id, role: 'assistant', text: `正文 ${id}` }] })
    }
  })
  await launch(user, 'Alpha')
  const first = { callId: 'chief:1', mapTitle: '同名流程', status: 'active', nodes: [{ nodeId: 'first', status: 'pending' }] }
  const second = { callId: 'chief:2', mapTitle: '同名流程', status: 'active', conversationId: 2,
    nodes: [{ nodeId: 'second', status: 'launched' }] }
  const cancelled = { callId: 'chief:3', mapTitle: '已撤回流程', status: 'cancelled', nodes: [] }
  emitSnapshot(alpha, { working: false, focusedConversationId: 1, workflow: { calls: [second, first, cancelled] } })
  const tree = within(screen.getByRole('region', { name: '会话树' }))
  const managers = () => tree.getAllByRole('button', { name: 'Map manager 同名流程' })
  const [pending, ready] = managers()
  expect(pending).toBeDisabled()
  expect(pending).toHaveTextContent('正在建立会话')
  expect(pending).toHaveTextContent('执行中')
  const unavailable = tree.getByRole('button', { name: 'Map manager 已撤回流程' })
  expect(unavailable).toBeDisabled()
  expect(unavailable).toHaveTextContent('会话不可用')
  expect(unavailable).toHaveTextContent('已取消')
  await user.click(pending)
  await user.click(unavailable)
  expect(focusCalls).toEqual([])
  expect(screen.queryByRole('region', { name: '执行详情' })).not.toBeInTheDocument()
  await user.click(ready)
  expect(await screen.findByText('正文 2')).toBeVisible()
  expect(screen.getByLabelText('节点 second 已启动')).toBeVisible()
  expect(screen.queryByText('first')).not.toBeInTheDocument()
  emitSnapshot(alpha, { working: false, focusedConversationId: 2,
    workflow: { calls: [{ ...first, conversationId: 3 }, second, cancelled] } })
  const [linked, selected] = managers()
  expect(linked).toBeEnabled()
  expect(linked).not.toHaveTextContent('正在建立会话')
  expect(selected).toHaveAttribute('aria-current', 'true')
  expect(screen.getByLabelText('节点 second 已启动')).toBeVisible()
  expect(screen.getByText('正文 2')).toBeVisible()
  expect(focusCalls).toEqual([2])
  await user.click(linked)
  expect(await screen.findByText('正文 3')).toBeVisible()
  expect(screen.getByLabelText('节点 first 待执行')).toBeVisible()
  expect(screen.queryByText('second')).not.toBeInTheDocument()
  await user.click(tree.getByRole('button', { name: 'conversation' }))
  expect(await screen.findByText('正文 1')).toBeVisible()
  expect(screen.queryByRole('region', { name: '执行详情' })).not.toBeInTheDocument()
  expect(focusCalls).toEqual([2, 3, 1])
})

it('follows the current attempt through same-title Maps and restores each Manager after a late transcript', async () => {
  const focusCalls: number[] = []
  const lateHistory = Promise.withResolvers<Response>()
  const historyReads: number[] = []
  const user = openApp((url, init) => {
    if (url === base + '/alpha/focus') {
      const { runId, conversationId } = JSON.parse(String(init?.body))
      focusCalls.push(conversationId)
      return Response.json({ agentId: alpha.agentId, runId, conversationId })
    }
    if (url.startsWith(base + '/history/alpha')) {
      const id = Number(new URL(url, 'http://owned').searchParams.get('conversationId') ?? 1)
      historyReads.push(id)
      if (id === 3) return lateHistory.promise
      return Response.json({ ...alpha, dockId: 'history-dock', transcriptConversationId: id, working: false,
        messages: [{ entryId: id, role: 'assistant', text: `正文 ${id}` }] })
    }
  })
  await launch(user, 'Alpha')
  const report = '审阅正文。'.repeat(100) + '报告结束。'
  const root = { callId: 'root', mapTitle: '同名流程', conversationId: 1, status: 'active', nodes: [
    { nodeId: 'review', status: 'completed', attemptId: 'root-review', latestReportBody: report },
    { nodeId: 'route', status: 'waiting-child', attemptId: 'dispatch:2' },
  ] }
  const previous = { callId: 'dispatch:1', parentCallId: 'root', mapTitle: '同名流程', conversationId: 4, status: 'finished', nodes: [] }
  const child = { callId: 'dispatch:2', parentCallId: 'root', mapTitle: '同名流程', conversationId: 2, status: 'active', nodes: [
    { nodeId: 'review', status: 'completed', attemptId: 'child-review', latestReportBody: report },
    { nodeId: 'nested', status: 'waiting-child', attemptId: 'dispatch:3' },
  ] }
  const nested = { callId: 'dispatch:3', parentCallId: 'dispatch:2', mapTitle: '同名流程', conversationId: 3, status: 'active',
    nodes: [{ nodeId: 'leaf', status: 'pending' }] }
  emitSnapshot(alpha, { working: false, focusedConversationId: 1, workflow: { calls: [previous, nested, child, root] },
    messages: [{ entryId: 1, role: 'assistant', text: '正文 1' }] })
  const tree = within(screen.getByRole('region', { name: '会话树' }))
  const [oldEdge, childEdge, nestedEdge] = tree.getAllByRole('button', { name: 'Map manager 同名流程' })
  const details = () => within(screen.getByRole('region', { name: '执行详情' }))
  const enter = () => details().getByRole('button', { name: '进入子 Map 同名流程' })
  const back = () => details().getByRole('button', { name: '返回父 Manager' })
  const composer = () => screen.getByRole('textbox', { name: '消息' })
  expect(details().queryByRole('button', { name: '返回父 Manager' })).not.toBeInTheDocument()
  await user.type(composer(), 'Root draft')
  await user.click(details().getByText('调用信息'))
  await user.click(details().getByLabelText('节点 review 已交接'))
  await user.click(within(details().getByLabelText('节点 review 的详情')).getByText('技术详情'))
  expect(details().getByText(report)).toBeVisible()
  expect(details().getByLabelText('节点 route 的详情')).not.toBeVisible()
  expect(enter()).toBeVisible()
  await user.click(enter())
  expect(await screen.findByText('正文 2')).toBeVisible()
  expect(childEdge).toHaveAttribute('aria-current', 'true')
  expect(oldEdge).not.toHaveAttribute('aria-current')
  expect(composer()).toHaveValue('')
  expect(details().getByText('callId')).not.toBeVisible()
  expect(details().getByLabelText('节点 review 的详情')).not.toBeVisible()
  await user.click(details().getByLabelText('节点 review 已交接'))
  await user.click(within(details().getByLabelText('节点 review 的详情')).getByText('技术详情'))
  expect(details().getByText('child-review')).toBeVisible()
  expect(details().getByText(report)).toBeVisible()
  await user.type(composer(), 'Child draft')
  await user.click(enter())
  expect(await screen.findByLabelText('节点 leaf 待执行')).toBeVisible()
  expect(nestedEdge).toHaveAttribute('aria-current', 'true')
  expect(historyReads).toContain(3)
  expect(screen.queryByText('正文 2')).not.toBeInTheDocument()
  expect(composer()).toHaveValue('')
  await user.click(back())
  expect(await screen.findByText('正文 2')).toBeVisible()
  await act(async () => lateHistory.resolve(Response.json({ ...alpha, dockId: 'history-dock', transcriptConversationId: 3,
    working: false, messages: [{ entryId: 31, role: 'assistant', text: '迟到的孙流程正文' }] })))
  expect(screen.queryByText('迟到的孙流程正文')).not.toBeInTheDocument()
  expect(screen.getByText('正文 2')).toBeVisible()
  expect(childEdge).toHaveAttribute('aria-current', 'true')
  expect(details().getByLabelText('节点 review 的详情')).toBeVisible()
  expect(details().getByText('child-review')).toBeVisible()
  expect(composer()).toHaveValue('Child draft')
  const childBranch = tree.getByRole('button', { name: '同名流程 的分支' })
  await user.click(childBranch)
  await user.click(back())
  expect(await screen.findByText('正文 1')).toBeVisible()
  expect(tree.getByRole('button', { name: 'conversation' })).toHaveAttribute('aria-current', 'true')
  expect(tree.getByRole('button', { name: '同名流程 的分支', expanded: false })).toBeVisible()
  expect(details().getByText('root')).toBeVisible()
  expect(details().getByText('root-review')).toBeVisible()
  expect(details().getByText(report)).toBeVisible()
  expect(details().getByLabelText('节点 route 的详情')).not.toBeVisible()
  expect(composer()).toHaveValue('Root draft')
  expect(focusCalls).toEqual([2, 3, 2, 1])
})

it('keeps input on the child when a nested Manager is unavailable and returning to its parent fails', async () => {
  const focus = Promise.withResolvers<Response>()
  const focusCalls: Record<string, unknown>[] = []
  const inputs: Record<string, unknown>[] = []
  const user = openApp((url, init) => {
    if (url === base + '/alpha/focus') {
      focusCalls.push(JSON.parse(String(init?.body)))
      return focus.promise
    }
    if (url === base + '/alpha/input') {
      const body = JSON.parse(String(init?.body))
      inputs.push(body)
      return Response.json({ ...body, agentId: alpha.agentId, submissionId: 1 }, { status: 202 })
    }
  })
  await launch(user, 'Alpha')
  const root = { callId: 'root', mapTitle: '根流程', conversationId: 1, status: 'active',
    nodes: [{ nodeId: 'child', status: 'waiting-child', attemptId: 'child-call' }] }
  const child = { callId: 'child-call', parentCallId: 'root', mapTitle: '子流程', conversationId: 2, status: 'active',
    nodes: [{ nodeId: 'nested', status: 'waiting-child', attemptId: 'nested-call' }] }
  const nested = { callId: 'nested-call', parentCallId: 'child-call', mapTitle: '孙流程', status: 'active', nodes: [] }
  const snapshot = { working: false, focusedConversationId: 2, messages: [{ entryId: 21, role: 'assistant', text: '子流程正文' }] }
  emitSnapshot(alpha, { ...snapshot, workflow: { calls: [root, child, nested] } })
  const enter = () => screen.getByRole('button', { name: '进入子 Map 孙流程' })
  const back = screen.getByRole('button', { name: '返回父 Manager' })
  const composer = screen.getByRole('textbox', { name: '消息' })
  await user.type(composer, 'Child draft')
  expect(enter()).toBeDisabled()
  await user.click(enter())
  expect(focusCalls).toEqual([])
  emitSnapshot(alpha, { ...snapshot, workflow: { calls: [root, child, { ...nested, conversationId: 3 }] } })
  expect(enter()).toBeEnabled()
  await user.click(back)
  expect(back).toBeDisabled()
  expect(enter()).toBeDisabled()
  expect(composer).toBeDisabled()
  expect(composer).toHaveValue('Child draft')
  expect(screen.getByText('子流程正文')).toBeVisible()
  expect(screen.getByRole('heading', { name: '子流程 · 执行中' })).toBeVisible()
  await user.click(enter())
  expect(focusCalls).toEqual([{ runId: alpha.runId, conversationId: 1 }])
  const message = '该 Agent 运行实例当前不可切换 conversation。'
  await act(async () => focus.resolve(Response.json({ code: 'console-focus-unavailable', message }, { status: 409 })))
  expect(await screen.findByRole('alert')).toHaveTextContent(message)
  expect(screen.getByRole('button', { name: 'Map manager 子流程' })).toHaveAttribute('aria-current', 'true')
  expect(screen.getByRole('heading', { name: '子流程 · 执行中' })).toBeVisible()
  expect(screen.getByText('子流程正文')).toBeVisible()
  expect(composer).toHaveValue('Child draft')
  expect(back).toBeEnabled()
  await user.click(screen.getByRole('button', { name: '发送' }))
  expect(inputs).toMatchObject([{ runId: alpha.runId, conversationId: 2, text: 'Child draft' }])
})

it('console:focus switches a Map conversation edge, keeps the root path and reads only the selected body', async () => {
  // S1/P3/P5: only the clicked conversation is read; the previous body is
  // replaced rather than appended, and the full root path remains visible.
  const focusCalls: { url: string; body: Record<string, unknown> }[] = []
  const historyCalls: string[] = []
  const childReply = 'Child conversation reply'
  const rootReply = 'Root conversation latest reply'
  const user = openApp((url, init) => {
    if (url === base + '/alpha/focus') {
      const body = JSON.parse(String(init?.body)) as Record<string, unknown>
      focusCalls.push({ url, body })
      return Response.json({ agentId: 'alpha', runId: body.runId, conversationId: body.conversationId })
    }
    if (url.startsWith(base + '/history/alpha')) {
      historyCalls.push(url)
      const conversationId = new URL(url, 'http://owned').searchParams.get('conversationId')
      if (conversationId === '2') return Response.json({ ...alpha, dockId: 'history-dock', transcriptConversationId: 2,
        messages: [{ entryId: 21, role: 'assistant', text: childReply }], working: false })
      return Response.json({ ...alpha, dockId: 'history-dock', transcriptConversationId: 1,
        messages: [{ entryId: 11, role: 'assistant', text: rootReply }], working: false })
    }
  })
  await launch(user, 'Alpha')
  const rootCall = { callId: 'root-call', mapTitle: '根流程', conversationId: 1, status: 'active',
    nodes: [{ nodeId: 'child', status: 'launched', attemptId: 'child-call' }] }
  const childCall = { callId: 'child-call', parentCallId: 'root-call', mapTitle: '子流程', conversationId: 2, status: 'active', nodes: [] }
  emitSnapshot(alpha, { working: false, focusedConversationId: 1,
    messages: [{ entryId: 1, role: 'assistant', text: 'Root cached before focus' }],
    workflow: { calls: [rootCall, childCall] } })
  const tree = screen.getByRole('region', { name: '会话树' })
  const rootEdge = within(tree).getByRole('button', { name: 'conversation' })
  const childEdge = within(tree).getByRole('button', { name: 'Map manager 子流程' })
  expect(rootEdge).toHaveAttribute('aria-current', 'true')
  expect(childEdge).not.toHaveAttribute('aria-current')
  expect(historyCalls.filter(url => url.includes('conversationId=2'))).toEqual([])
  await user.click(childEdge)
  await vi.waitFor(() => expect(focusCalls).toHaveLength(1))
  expect(focusCalls[0].body).toEqual({ runId: alpha.runId, conversationId: 2 })
  expect(await screen.findByText(childReply)).toBeVisible()
  expect(screen.queryByText('Root cached before focus')).not.toBeInTheDocument()
  expect(childEdge).toHaveAttribute('aria-current', 'true')
  expect(rootEdge).not.toHaveAttribute('aria-current')
  expect(rootEdge).toHaveTextContent('conversation')
  expect(rootEdge).not.toHaveTextContent('根流程')
  expect(within(tree).queryByRole('listitem', { name: '节点 child' })).not.toBeInTheDocument()
  expect(screen.getByRole('heading', { name: '子流程 · 执行中' })).toBeVisible()
  expect(screen.queryByRole('heading', { name: '根流程 · 执行中' })).not.toBeInTheDocument()
  expect(within(tree).getByRole('listitem', { name: 'Map manager 子流程' })).toBeVisible()
  emitSnapshot(alpha, { focusedConversationId: 2, working: false, messages: [
    { entryId: 22, role: 'assistant', text: 'Child tail reply' },
  ], workflow: { calls: [rootCall, childCall] } })
  expect(await screen.findByText('Child tail reply')).toBeVisible()
  expect(screen.getByText(childReply)).toBeVisible()
  expect(historyCalls.filter(url => url.includes('conversationId=2'))).toHaveLength(1)
  const rootReads = historyCalls.filter(url => !url.includes('conversationId=')).length
  await user.click(rootEdge)
  await vi.waitFor(() => expect(focusCalls).toHaveLength(2))
  expect(focusCalls[1].body).toEqual({ runId: alpha.runId, conversationId: 1 })
  expect(await screen.findByText(rootReply)).toBeVisible()
  expect(screen.queryByText('Child tail reply')).not.toBeInTheDocument()
  expect(rootEdge).toHaveAttribute('aria-current', 'true')
  expect(historyCalls.filter(url => !url.includes('conversationId=')).length).toBeGreaterThan(rootReads)
})

it('console:focus keeps unfocused conversation phases updating without aborting the run', async () => {
  // P24: switching the focused watch changes only the body; the previous
  // conversation keeps running and keeps publishing its phase.
  const calls: { url: string; body: Record<string, unknown> }[] = []
  const user = openApp((url, init) => {
    if (url === base + '/alpha/focus') {
      const body = JSON.parse(String(init?.body)) as Record<string, unknown>
      calls.push({ url, body })
      return Response.json({ agentId: 'alpha', runId: body.runId, conversationId: body.conversationId })
    }
    if (url.startsWith(base + '/history/alpha')) return Response.json({ ...alpha, dockId: 'history-dock',
      transcriptConversationId: 2, messages: [{ entryId: 21, role: 'assistant', text: 'child body' }], working: false })
  })
  await launch(user, 'Alpha')
  const rootCall = { callId: 'root-call', mapTitle: '根流程', conversationId: 1, status: 'active',
    nodes: [{ nodeId: 'child', status: 'launched', attemptId: 'child-call', execution: { kind: 'native', conversationId: 2 } }] }
  const childCall = { callId: 'child-call', parentCallId: 'root-call', mapTitle: '子流程', conversationId: 2, status: 'active', nodes: [] }
  emitSnapshot(alpha, { working: false, focusedConversationId: 1, messages: [{ entryId: 1, role: 'assistant', text: 'root body' }],
    phases: [{ conversationId: 1, phase: 'generating' as const }, { conversationId: 2, phase: 'waiting' as const }],
    workflow: { calls: [rootCall, childCall] } })
  const tree = screen.getByRole('region', { name: '会话树' })
  const rootEdge = within(tree).getByRole('button', { name: 'conversation' })
  const childEdge = within(tree).getByRole('button', { name: 'Map manager 子流程' })
  expect(rootEdge).toHaveAttribute('data-phase', 'generating')
  expect(childEdge).toHaveAttribute('data-phase', 'waiting')
  await user.click(childEdge)
  await vi.waitFor(() => expect(calls.filter(call => call.url.endsWith('/focus'))).toHaveLength(1))
  expect(calls).toEqual([{ url: base + '/alpha/focus', body: { runId: alpha.runId, conversationId: 2 } }])
  expect(await screen.findByText('child body')).toBeVisible()
  // The unfocused root keeps running; its phase update arrives with the child's.
  emitSnapshot(alpha, { working: false, focusedConversationId: 2,
    messages: [{ entryId: 21, role: 'assistant', text: 'child body' }],
    phases: [{ conversationId: 1, phase: 'tools' as const }, { conversationId: 2, phase: 'waiting' as const }],
    workflow: { calls: [rootCall, childCall] } })
  expect(rootEdge).toHaveAttribute('data-phase', 'tools')
  expect(rootEdge).toHaveTextContent('工具中')
  expect(childEdge).toHaveAttribute('data-phase', 'waiting')
  emitSnapshot(alpha, { working: false, focusedConversationId: 2,
    messages: [{ entryId: 21, role: 'assistant', text: 'child body' }],
    phases: [{ conversationId: 1, phase: 'idle' as const }, { conversationId: 2, phase: 'generating' as const }],
    workflow: { calls: [rootCall, childCall] } })
  expect(rootEdge).toHaveAttribute('data-phase', 'idle')
  expect(childEdge).toHaveAttribute('data-phase', 'generating')
  expect(childEdge).toHaveTextContent('生成中')
  expect(calls.filter(call => call.url.endsWith('/abort') || call.url.endsWith('/release'))).toEqual([])
})

it('console:focus is disabled while the Agent is unavailable and abort and release still target the run', async () => {
  // S1/P16/P20: focus requires a ready run, and selecting a child does not
  // redirect Agent-level abort or release away from the run instance.
  const calls: { url: string; body: Record<string, unknown> }[] = []
  let focused = 1
  const user = openApp((url, init) => {
    if (url === base + '/alpha/focus') {
      const body = JSON.parse(String(init?.body)) as Record<string, unknown>
      calls.push({ url, body })
      focused = body.conversationId as number
      return Response.json({ agentId: 'alpha', runId: body.runId, conversationId: body.conversationId })
    }
    if (url === base + '/alpha/abort' || url === base + '/alpha/release') {
      const body = JSON.parse(String(init?.body)) as Record<string, unknown>
      calls.push({ url, body })
      return Response.json({ agentId: 'alpha', runId: body.runId,
        outcome: url.endsWith('/abort') ? 'aborted' : 'released' })
    }
    if (url.startsWith(base + '/history/alpha')) return Response.json({ ...alpha, dockId: 'history-dock',
      transcriptConversationId: focused, messages: [], working: false })
  })
  await launch(user, 'Alpha')
  const rootCall = { callId: 'root-call', mapTitle: '根流程', conversationId: 1, status: 'active',
    nodes: [{ nodeId: 'child', status: 'launched', attemptId: 'child-call' }] }
  const childCall = { callId: 'child-call', parentCallId: 'root-call', mapTitle: '子流程', conversationId: 2, status: 'active', nodes: [] }
  emitSnapshot(alpha, { working: false, focusedConversationId: 1, workflow: { calls: [rootCall, childCall] } })
  const tree = screen.getByRole('region', { name: '会话树' })
  const rootEdge = within(tree).getByRole('button', { name: 'conversation' })
  const childEdge = within(tree).getByRole('button', { name: 'Map manager 子流程' })
  emitSnapshot(alpha, { status: 'aborting', working: false, workflow: { calls: [rootCall, childCall] } })
  expect(rootEdge).toBeDisabled()
  expect(childEdge).toBeDisabled()
  emitSnapshot(alpha, { status: 'ready', working: false, workflow: { calls: [rootCall, childCall] } })
  expect(childEdge).toBeEnabled()
  await user.click(childEdge)
  await vi.waitFor(() => expect(calls.filter(call => call.url.endsWith('/focus'))).toHaveLength(1))
  await user.click(screen.getByRole('button', { name: '中止' }))
  await user.click(screen.getByRole('button', { name: '释放会话' }))
  await vi.waitFor(() => expect(screen.getByText('尚无打开的 Console Agent。')).toBeVisible())
  expect(calls.map(call => [call.url, call.body])).toEqual([
    [base + '/alpha/focus', { runId: alpha.runId, conversationId: 2 }],
    [base + '/alpha/abort', { runId: alpha.runId }],
    [base + '/alpha/release', { runId: alpha.runId }],
  ])
})

it('console:focus pending disables the composer and repeated focus stays idempotent', async () => {
  // S1/P22/P23: an unconfirmed switch keeps the old body and selection, blocks
  // input, and cannot be dispatched twice; only the receipt enables input.
  const focusResponse = Promise.withResolvers<Response>()
  const focusCalls: Record<string, unknown>[] = []
  const user = openApp((url, init) => {
    if (url === base + '/alpha/focus') {
      const body = JSON.parse(String(init?.body)) as Record<string, unknown>
      focusCalls.push(body)
      return focusResponse.promise
    }
    if (url.startsWith(base + '/history/alpha')) return Response.json({ ...alpha, dockId: 'history-dock',
      transcriptConversationId: 2, messages: [{ entryId: 21, role: 'assistant', text: 'Child body' }], working: false })
  })
  await launch(user, 'Alpha')
  const rootCall = { callId: 'root-call', mapTitle: '根流程', conversationId: 1, status: 'active',
    nodes: [{ nodeId: 'child', status: 'launched', attemptId: 'child-call' }] }
  const childCall = { callId: 'child-call', parentCallId: 'root-call', mapTitle: '子流程', conversationId: 2, status: 'active', nodes: [] }
  emitSnapshot(alpha, { working: false, focusedConversationId: 1,
    messages: [{ entryId: 1, role: 'assistant', text: 'Root body while focus is pending' }],
    workflow: { calls: [rootCall, childCall] } })
  const tree = screen.getByRole('region', { name: '会话树' })
  const rootEdge = within(tree).getByRole('button', { name: 'conversation' })
  const childEdge = within(tree).getByRole('button', { name: 'Map manager 子流程' })
  const composer = screen.getByRole('textbox', { name: '消息' })
  await user.type(composer, 'Root draft while switching')
  await user.click(childEdge)
  await vi.waitFor(() => expect(focusCalls).toHaveLength(1))
  expect(composer).toBeDisabled()
  expect(screen.getByRole('button', { name: '发送' })).toBeDisabled()
  expect(screen.getByText('正在切换 conversation；确认后才能输入。')).toBeVisible()
  expect(screen.getByText('Root body while focus is pending')).toBeVisible()
  expect(rootEdge).toHaveAttribute('aria-current', 'true')
  await user.click(childEdge)
  expect(focusCalls).toHaveLength(1)
  await act(async () => focusResponse.resolve(Response.json({ agentId: 'alpha', runId: alpha.runId, conversationId: 2 })))
  expect(await screen.findByText('Child body')).toBeVisible()
  expect(childEdge).toHaveAttribute('aria-current', 'true')
  expect(rootEdge).not.toHaveAttribute('aria-current')
  expect(composer).toBeEnabled()
  expect(composer).toHaveValue('')
  expect(screen.queryByText('正在切换 conversation；确认后才能输入。')).not.toBeInTheDocument()
  await user.click(childEdge)
  expect(focusCalls).toHaveLength(1)
  expect(screen.getByText('Child body')).toBeVisible()
})

it('console:failed focus keeps the previous conversation body and selection and shows the error', async () => {
  // S1/P23: a rejected switch is not optimistic. The old transcript, edge
  // selection and draft stay in place, the error is visible, and input resumes.
  const failure = '该 Agent 运行实例当前不可切换 conversation。'
  const user = openApp(url => {
    if (url === base + '/alpha/focus') return Response.json({ code: 'console-focus-unavailable', message: failure }, { status: 409 })
  })
  await launch(user, 'Alpha')
  const rootCall = { callId: 'root-call', mapTitle: '根流程', conversationId: 1, status: 'active',
    nodes: [{ nodeId: 'child', status: 'launched', attemptId: 'child-call' }] }
  const childCall = { callId: 'child-call', parentCallId: 'root-call', mapTitle: '子流程', conversationId: 2, status: 'active', nodes: [] }
  emitSnapshot(alpha, { working: false, focusedConversationId: 1,
    messages: [{ entryId: 1, role: 'assistant', text: 'Root body before the failed switch' }],
    workflow: { calls: [rootCall, childCall] } })
  const tree = screen.getByRole('region', { name: '会话树' })
  const rootEdge = within(tree).getByRole('button', { name: 'conversation' })
  const childEdge = within(tree).getByRole('button', { name: 'Map manager 子流程' })
  const composer = screen.getByRole('textbox', { name: '消息' })
  await user.type(composer, 'Root draft kept after failure')
  await user.click(childEdge)
  expect(await screen.findByText(failure)).toBeVisible()
  expect(screen.getByText('Root body before the failed switch')).toBeVisible()
  expect(screen.queryByText('Child body')).not.toBeInTheDocument()
  expect(rootEdge).toHaveAttribute('aria-current', 'true')
  expect(childEdge).not.toHaveAttribute('aria-current')
  expect(composer).toBeEnabled()
  expect(composer).toHaveValue('Root draft kept after failure')
})

it('console:tree updates keep the selected edge and late frames from the old focus stay out of the body', async () => {
  // S1/P22: live tree updates and a delayed snapshot of the previously focused
  // conversation neither reset the selection nor replace the new body.
  const focusCalls: Record<string, unknown>[] = []
  const historyCalls: string[] = []
  const user = openApp((url, init) => {
    if (url === base + '/alpha/focus') {
      const body = JSON.parse(String(init?.body)) as Record<string, unknown>
      focusCalls.push(body)
      return Response.json({ agentId: 'alpha', runId: body.runId, conversationId: body.conversationId })
    }
    if (url.startsWith(base + '/history/alpha')) {
      historyCalls.push(url)
      const conversationId = new URL(url, 'http://owned').searchParams.get('conversationId')
      if (conversationId === '2') return Response.json({ ...alpha, dockId: 'history-dock', transcriptConversationId: 2,
        messages: [{ entryId: 21, role: 'assistant', text: 'Child body' }], working: false })
      return Response.json({ ...alpha, dockId: 'history-dock', transcriptConversationId: 1,
        messages: [{ entryId: 11, role: 'assistant', text: 'Root body' }], working: false })
    }
  })
  await launch(user, 'Alpha')
  const rootCall = { callId: 'root-call', mapTitle: '根流程', conversationId: 1, status: 'active',
    nodes: [{ nodeId: 'child', status: 'launched', attemptId: 'child-call' }] }
  const childCall = { callId: 'child-call', parentCallId: 'root-call', mapTitle: '子流程', conversationId: 2, status: 'active', nodes: [] }
  emitSnapshot(alpha, { working: false, focusedConversationId: 1,
    messages: [{ entryId: 1, role: 'assistant', text: 'Root body' }], workflow: { calls: [rootCall, childCall] } })
  const tree = screen.getByRole('region', { name: '会话树' })
  const rootEdge = within(tree).getByRole('button', { name: 'conversation' })
  const childEdge = within(tree).getByRole('button', { name: 'Map manager 子流程' })
  await user.click(childEdge)
  expect(await screen.findByText('Child body')).toBeVisible()
  expect(focusCalls).toHaveLength(1)
  const childHistoryReads = historyCalls.filter(url => url.includes('conversationId=2')).length

  await user.click(childEdge)
  expect(focusCalls).toHaveLength(1)
  expect(screen.getByText('Child body')).toBeVisible()

  const updatedCalls = { calls: [{ ...rootCall, nodes: [...rootCall.nodes, { nodeId: 'later', status: 'launched' }] }, childCall] }
  emitSnapshot(alpha, { working: false, messages: [{ entryId: 22, role: 'assistant', text: 'Child live tail' }],
    workflow: updatedCalls })
  expect(childEdge).toHaveAttribute('aria-current', 'true')
  expect(rootEdge).not.toHaveAttribute('aria-current')
  expect(screen.getByText('Child body')).toBeVisible()
  expect(screen.getByText('Child live tail')).toBeVisible()

  emitSnapshot(alpha, { working: false, focusedConversationId: 1,
    messages: [{ entryId: 99, role: 'assistant', text: 'Late root frame' }], workflow: updatedCalls })
  expect(childEdge).toHaveAttribute('aria-current', 'true')
  expect(rootEdge).not.toHaveAttribute('aria-current')
  expect(screen.getByText('Child body')).toBeVisible()
  expect(screen.getByText('Child live tail')).toBeVisible()
  expect(screen.queryByText('Late root frame')).not.toBeInTheDocument()
  expect(historyCalls.filter(url => url.includes('conversationId=2'))).toHaveLength(childHistoryReads)
})

it('console:page refresh and SSE reconnect restore the focused conversation of a live run', async () => {
  // S1/P6: the runtime keeps focus. A new page restores it from the snapshot
  // instead of the root, and a reconnect reads the focused conversation again.
  const focusCalls: Record<string, unknown>[] = []
  let active = false
  let reconnected = false
  const historyCalls: string[] = []
  function handler(url: string, init?: RequestInit) {
    if (url === base && !init?.method) return Response.json({ agents: active ? [alpha] : [] })
    if (url === base + '/alpha/focus') {
      const body = JSON.parse(String(init?.body)) as Record<string, unknown>
      focusCalls.push(body)
      return Response.json({ agentId: 'alpha', runId: body.runId, conversationId: body.conversationId })
    }
    if (url.startsWith(base + '/history/alpha')) {
      historyCalls.push(url)
      const conversationId = new URL(url, 'http://owned').searchParams.get('conversationId')
      if (conversationId === '2') return Response.json({ ...alpha, dockId: 'history-dock', transcriptConversationId: 2,
        messages: [{ entryId: reconnected ? 31 : 21, role: 'assistant', text: reconnected ? 'Child reconnect tail' : 'Child body' }],
        working: false })
      return Response.json({ ...alpha, dockId: 'history-dock', transcriptConversationId: 1,
        messages: [{ entryId: 11, role: 'assistant', text: 'Root body only' }], working: false })
    }
  }
  const user = openApp(handler)
  await launch(user, 'Alpha')
  const rootCall = { callId: 'root-call', mapTitle: '根流程', conversationId: 1, status: 'active',
    nodes: [{ nodeId: 'child', status: 'launched', attemptId: 'child-call' }] }
  const childCall = { callId: 'child-call', parentCallId: 'root-call', mapTitle: '子流程', conversationId: 2, status: 'active', nodes: [] }
  const calls = { calls: [rootCall, childCall] }
  emitSnapshot(alpha, { working: false, focusedConversationId: 1,
    messages: [{ entryId: 1, role: 'assistant', text: 'Root body' }], workflow: calls })
  await user.click(within(screen.getByRole('region', { name: '会话树' })).getByRole('button', { name: 'Map manager 子流程' }))
  expect(await screen.findByText('Child body')).toBeVisible()
  expect(focusCalls).toHaveLength(1)

  // A new page has no local focus state; the live run's snapshot restores it.
  cleanup()
  resetFakeEventSources()
  active = true
  openApp(handler)
  expect(screen.getByRole('tab', { name: 'console', selected: true })).toBeVisible()
  await screen.findByRole('tabpanel', { name: 'Alpha' })
  const source = agentSource(alpha)
  act(() => source.open())
  emitSnapshot(alpha, { working: false, focusedConversationId: 2,
    messages: [{ entryId: 21, role: 'assistant', text: 'Child body' }], workflow: calls })
  expect(await screen.findByText('Child body')).toBeVisible()
  const tree = screen.getByRole('region', { name: '会话树' })
  const rootEdge = within(tree).getByRole('button', { name: 'conversation' })
  const childEdge = within(tree).getByRole('button', { name: 'Map manager 子流程' })
  expect(childEdge).toHaveAttribute('aria-current', 'true')
  expect(rootEdge).not.toHaveAttribute('aria-current')
  expect(screen.queryByText('Root body only')).not.toBeInTheDocument()
  expect(focusCalls).toHaveLength(1)

  // A reconnect keeps the focused conversation and reads its latest body.
  act(() => source.fail())
  reconnected = true
  act(() => source.open())
  expect(await screen.findByText('Child reconnect tail')).toBeVisible()
  expect(historyCalls.filter(url => url.includes('conversationId=2'))).toHaveLength(2)
  expect(childEdge).toHaveAttribute('aria-current', 'true')
  expect(focusCalls).toHaveLength(1)
})

it.each([['finished', '已结束'], ['cancelled', '已取消']])('keeps the selected nested Map open through out-of-order completion and %s', async (status, label) => {
  const user = openApp()
  const tab = await launch(user, 'Alpha')
  const parent = { callId: 'map1', mapTitle: '父流程', conversationId: 2, status: 'active',
    nodes: [{ nodeId: 'child', status: 'waiting-child', attemptId: 'map2', execution: { kind: 'native', conversationId: 3 } }] }
  const slow = { nodeId: 'worker', status: 'launched', attemptId: 'dispatch:2' }
  const fast = { nodeId: 'audit', status: 'launched', attemptId: 'dispatch:1' }
  const child = { callId: 'map2', parentCallId: 'map1', mapTitle: '子流程', conversationId: 3, status: 'active', nodes: [slow, fast] }
  emitSnapshot(alpha, { working: false, focusedConversationId: 3, inputCompleted: 'manager-round', workflow: { calls: [parent, child] } })
  expect(tab).toHaveTextContent('流程未结束')
  const details = screen.getByRole('region', { name: '执行详情' })
  const childCall = within(details)
  expect(childCall.getByRole('heading', { name: '子流程 · 执行中' })).toBeVisible()
  expect(details).toHaveTextContent('会话空闲不表示流程结束')
  expect(details).toHaveTextContent('外部节点不会随内部取消自动停止')
  await user.click(childCall.getByText('调用信息'))
  expect(childCall.getByText('callId')).toBeVisible()
  expect(childCall.getByText('map2')).toBeVisible()
  expect(childCall.getByText('parentCallId')).toBeVisible()
  expect(childCall.getByText('map1')).toBeVisible()
  await user.click(childCall.getByLabelText('节点 worker 已启动'))
  const worker = within(childCall.getByRole('group', { name: '节点 worker 的详情' }))
  expect(worker.queryByText('人工批准')).not.toBeInTheDocument()
  expect(worker.queryByText('已收集')).not.toBeInTheDocument()
  const rows = () => childCall.getAllByLabelText(/^节点 /, { selector: 'summary' }).map(row => row.getAttribute('aria-label'))
  expect(rows()).toEqual(['节点 worker 已启动', '节点 audit 已启动'])
  const audited = { ...fast, status: 'completed' }
  emitSnapshot(alpha, { working: false, workflow: { calls: [parent, { ...child, nodes: [slow, audited] }] } })
  expect(rows()).toEqual(['节点 worker 已启动', '节点 audit 已交接'])
  emitSnapshot(alpha, { working: false, phases: [{ conversationId: 3, phase: 'tools' }],
    workflow: { calls: [parent, { ...child, status,
    bindings: [{ id: 'document', path: 'C:\\owned\\result.txt', dockId: 'materials' }],
    outputs: [{ id: 'result', path: 'C:\\owned\\result.txt' }],
    nodes: [{ ...slow, status: 'completed', approved: 'manual', collected: true,
      files: [{ id: 'source', path: 'C:\\owned\\result.txt' }],
      latestReportBody: '已写入交付文件。', outputs: [{ id: 'draft', path: 'C:\\owned\\draft.txt' }] }, audited] }] } })
  expect(rows()).toEqual(['节点 worker 已交接', '节点 audit 已交接'])
  expect(childCall.getByRole('heading', { name: `子流程 · ${label}` })).toBeVisible()
  expect(worker.getByText('人工批准', { exact: false })).toBeVisible()
  expect(worker.getByText('已收集', { exact: false })).toBeVisible()
  expect(worker.getByText('已写入交付文件。')).toBeVisible()
  expect(childCall.getByRole('list', { name: '变量绑定' })).toHaveTextContent('document：C:\\owned\\result.txt · Dock：materials')
  expect(worker.getByRole('list', { name: '派发输入' })).toHaveTextContent('source：C:\\owned\\result.txt')
  expect(worker.getByText('draft：C:\\owned\\draft.txt')).toBeVisible()
  expect(worker.queryByText('result：C:\\owned\\result.txt')).not.toBeInTheDocument()
  expect(childCall.getByText('result：C:\\owned\\result.txt')).toBeVisible()
  const childEdge = screen.getByRole('button', { name: 'Map manager 子流程' })
  expect(childEdge).toHaveAttribute('aria-current', 'true')
  expect(childEdge).toHaveTextContent(label)
  expect(childEdge).not.toHaveTextContent(/工具中|执行中/)
  expect(screen.getByRole('button', { name: 'Map manager 父流程' })).toHaveTextContent('执行中')
  expect(tab).toHaveTextContent('流程未结束')
})

it('launches the selected pi-durable chief Task from the shared chief entry', async () => {
  let submitted: Record<string, unknown> | undefined
  const user = openApp((url, init) => {
    if (url === '/api/chief') return Response.json({ current: null })
    if (url === '/api/tasks') return Response.json({
      tasks: [{ id: 'durable-chief-bot', name: 'Durable chief', harness: 'pi-durable', taskType: 'chief', defaultDock: 'dock',
        model: 'fixture/model', thinking: 'medium', skill: null, prompt: '' }],
      options: { harnesses: ['pi-durable'], models: ['fixture/model'], thinking: { 'pi-durable': { 'fixture/model': ['medium'] } }, skills: [], suites: [] },
    })
    if (url === '/api/agents/preview') return Response.json({ agentNo: 'a7f3c2', name: 'Chief · a7f3c2', dock: 'C:\\owned',
      taskId: 'durable-chief-bot', harness: 'pi-durable', taskName: 'Durable chief', dockName: 'dock' })
    if (url === base && init?.method === 'POST') {
      submitted = JSON.parse(String(init.body))
      return Response.json({ ...alpha, name: 'Chief · Review' }, { status: 201 })
    }
  })
  await user.click(screen.getByRole('button', { name: 'chief bot' }))
  await pickLaunchOption(user, await screen.findByTestId('task'), 'durable-chief-bot')
  await pickLaunchOption(user, screen.getByTestId('agent-dock'), 'dock')
  await vi.waitFor(() => expect(screen.getByTestId('agent-name-preview')).toHaveTextContent('Chief · a7f3c2'))
  await user.type(screen.getByRole('textbox', { name: '快捷标题' }), '  Review  ')
  expect(screen.getByTestId('agent-name-preview')).toHaveTextContent('Chief · Review')
  await user.click(screen.getByTestId('agent-launch-submit'))
  expect(await screen.findByRole('tab', { name: 'Chief · Review', selected: true })).toBeVisible()
  expect(submitted).toMatchObject({ taskId: 'durable-chief-bot', purpose: 'chief', dockId: 'dock',
    agentNo: 'a7f3c2', quickTitle: 'Review', expectedName: 'Chief · Review' })
})

it('selects only the pi-durable chief in the shared chief dialog', async () => {
  const user = openApp((url) => {
    if (url === '/api/chief') return Response.json({ current: null })
    if (url === '/api/scheduler/bots') return Response.json({ bots: [
      { id: 'omp-chief', name: 'OMP chief', task_id: 'chief-bot', visible: false, when: '', description: '', input_rule: '', output_rule: '' },
      { id: 'durable-chief', name: 'Durable chief', task_id: 'durable-chief-bot', visible: false, when: '', description: '', input_rule: '', output_rule: '' },
    ] })
    if (url === '/api/tasks') return Response.json({
      tasks: [
        { id: 'chief-bot', name: 'OMP chief', harness: 'omp', taskType: 'chief', model: 'fixture/model', thinking: 'medium', skill: null, prompt: '' },
        { id: 'durable-chief-bot', name: 'Durable chief', harness: 'pi-durable', taskType: 'chief', model: 'fixture/model', thinking: 'medium', skill: null, prompt: '' },
      ],
      options: { harnesses: ['omp', 'pi-durable'], models: ['fixture/model'],
        thinking: { omp: { 'fixture/model': ['medium'] }, 'pi-durable': { 'fixture/model': ['medium'] } }, skills: [], suites: [] },
    })
  })
  await user.click(screen.getByRole('button', { name: 'chief bot' }))
  const tasks = await screen.findByTestId('task')
  await vi.waitFor(() => expect(tasks).toBeEnabled())
  await user.click(tasks)
  const choices = within(screen.getByRole('listbox', { name: 'Task' })).getAllByRole('option')
  expect([...new Set(choices.map(option => option.dataset.value))]).toEqual(['durable-chief-bot', ''])
  await user.click(choices[0])
  expect(tasks).toHaveValue('durable-chief-bot')
  await showLaunchOptions(user)
  expect(screen.getByTestId('agent-harness')).toHaveValue('pi-durable')
  expect(within(screen.getByTestId('agent-harness')).getAllByRole('option').map(option => (option as HTMLOptionElement).value)).toEqual(['pi-durable'])
})

it('opens the current native chief from the shared button without creating another Agent', async () => {
  const calls: string[] = []
  const user = openApp((url) => {
    calls.push(url)
    if (url === '/api/chief') return Response.json({ current: { phase: 'registered', agentId: 'native-chief' } })
    if (url === '/api/chief/locate') return Response.json({ outcome: 'located', message: 'Opened native chief' })
  })
  await user.click(screen.getByRole('button', { name: 'chief bot' }))
  expect(await screen.findByText('Opened native chief')).toBeVisible()
  expect(calls.filter(url => url === '/api/chief/locate')).toHaveLength(1)
  expect(screen.queryByTestId('agent-launch-submit')).not.toBeInTheDocument()
  expect(screen.queryByRole('tab', { name: 'Alpha' })).not.toBeInTheDocument()
})

it('opens the current chief in console instead of locating or creating an external harness', async () => {
  const calls: string[] = []
  const user = openApp((url) => {
    calls.push(url)
    if (url === '/api/chief') return Response.json({ current: { phase: 'registered', agentId: alpha.agentId,
      target: { kind: 'pi-durable', agentId: alpha.agentId } } })
    if (url === base) return Response.json({ agents: [beta, alpha] })
  })
  expect(await screen.findByRole('tab', { name: 'Beta', selected: true })).toBeVisible()
  await user.click(screen.getByRole('tab', { name: 'agent' }))
  await user.click(screen.getByRole('button', { name: 'chief bot' }))
  expect(await screen.findByRole('tab', { name: 'Alpha', selected: true })).toBeVisible()
  expect(screen.getByRole('tab', { name: 'console' })).toHaveAttribute('aria-selected', 'true')
  expect(calls).not.toContain('/api/chief/locate')
  expect(screen.queryByTestId('agent-launch-submit')).not.toBeInTheDocument()
})

it('shows literal Markdown until completion and copies only the outer blocks from the original reply', async () => {
  const user = openApp()
  await launch(user, 'Alpha')
  const table = '| 名称 | 得分 |\n| :--- | ---: |\n| **甲** | 42 |'
  const tasks = '- [x] 已完成\n- [ ] 继续\n  - 子项\n\n  ```js\n  let n = 2\n  ```'
  const quote = '> 说明\n>\n> 1. 第一项\n> 2. 第二项'
  const list = '3. 有序\n4. 列表'
  const code = '  const x = `a`\n\n  return x  '
  const text = ['~~已删除~~ https://example.org `行内`', table, tasks, quote, list, `~~~typescript\n${code}\n~~~`, '结尾'].join('\n\n')
  emitSnapshot(alpha, { working: true, streamingText: text })
  const body = screen.getByRole('list', { name: '对话正文' })
  expect(body.textContent).toBe(text)
  expect(within(body).queryByRole('table')).toBeNull()
  expect(within(body).queryByRole('button')).toBeNull()

  emitSnapshot(alpha, { working: false, messages: [{ entryId: 1, role: 'assistant', text }] })
  const reply = within(body)
  expect(reply.getByRole('columnheader', { name: '得分' })).toHaveStyle({ textAlign: 'right' })
  expect(reply.getByRole('cell', { name: '甲' })).toBeVisible()
  expect(reply.getByText('已删除').tagName).toBe('DEL')
  expect(reply.getByRole('checkbox', { checked: true })).toBeDisabled()
  const link = reply.getByRole('link', { name: 'https://example.org' })
  expect(link).toHaveAttribute('target', '_blank')
  expect(link).toHaveAttribute('rel', 'noopener noreferrer')
  const buttons = reply.getAllByRole('button', { name: '复制 Markdown' })
  expect(buttons).toHaveLength(4)
  for (const [i, source] of [table, tasks, quote, list].entries()) {
    await user.click(buttons[i])
    expect(await navigator.clipboard.readText()).toBe(source)
    expect(buttons[i]).toHaveTextContent('已复制')
  }
  expect(reply.getByText('typescript')).toBeVisible()
  await user.click(reply.getByRole('button', { name: '复制代码' }))
  expect(await navigator.clipboard.readText()).toBe(code)
})

it('keeps footnotes within each reply and shows a failed clipboard write without changing the code', async () => {
  const user = openApp()
  await launch(user, 'Alpha')
  emitSnapshot(alpha, { working: false, messages: [
    { entryId: 1, role: 'assistant', text: '说明[^1]\n\n[^1]: 第一条' },
    { entryId: 2, role: 'assistant', text: '解释[^1]\n\n[^1]: 第二条\n\n```unknown\n<tag>\n```' },
  ] })
  const body = screen.getByRole('list', { name: '对话正文' })
  for (const [i, note] of ['第一条', '第二条'].entries()) {
    const ref = within(body).getAllByRole('link', { name: '1' })[i]
    expect(ref).not.toHaveAttribute('target')
    expect(document.getElementById(ref.getAttribute('href')!.slice(1))).toHaveTextContent(note)
  }
  const write = vi.spyOn(navigator.clipboard, 'writeText').mockRejectedValueOnce(new Error('denied'))
  try {
    await user.click(within(body).getByRole('button', { name: '复制代码' }))
    expect(within(body).getByText('复制失败')).toBeVisible()
    expect(body.querySelector('pre')).toHaveTextContent('<tag>')
  } finally {
    write.mockRestore()
  }
})

it('renders assistant Markdown safely while preserving literal user text and visible collapsed tool errors', async () => {
  const user = openApp()
  await launch(user, 'Alpha')
  emitSnapshot(alpha, { working: false, messages: [
    { entryId: 1, role: 'user', text: '**Keep these markers**' },
    { entryId: 3, role: 'assistant', text: '# Findings\n\n**Read carefully**\n\n```ts\nconst answer = 42\n```\n\n<script>window.bad = true</script>\n\n[unsafe](javascript:alert(1))' },
  ], tools: [{ conversationId: 1, entryId: 2, callId: 'failed-read', name: 'read', path: 'missing.txt', offset: 4, status: 'done', isError: true }] })
  expect(screen.getByText('**Keep these markers**')).toBeVisible()
  expect(screen.getByRole('heading', { name: 'Findings', level: 3 })).toBeVisible()
  expect(screen.getByText('Read carefully').tagName).toBe('STRONG')
  const body = screen.getByRole('list', { name: '对话正文' })
  expect(body.querySelector('pre')).toHaveTextContent('const answer = 42')
  expect(body.querySelector('script')).toBeNull()
  expect(body.querySelector('a')?.getAttribute('href')).not.toContain('javascript:')
  expect(screen.queryByText('missing.txt')).not.toBeInTheDocument()
  await user.click(screen.getByRole('button', { name: '显示工具详情' }))
  const tool = screen.getByText('missing.txt').closest('li')!
  expect(within(tool).getByText('错误')).toBeVisible()
  expect(within(tool).getByText('offset=4')).not.toBeVisible()
  await user.click(tool.querySelector('summary')!)
  expect(within(tool).getByText('offset=4')).toBeVisible()
  await user.click(screen.getByRole('button', { name: '隐藏工具详情' }))
  expect(screen.queryByText('missing.txt')).not.toBeInTheDocument()
  expect(screen.getByText('Read carefully')).toBeVisible()
})
