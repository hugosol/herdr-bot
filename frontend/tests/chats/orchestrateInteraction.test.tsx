import { act, cleanup, render, screen, within } from '@testing-library/react'
import userEvent, { type UserEvent } from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import App from '../../src/app/App'
import { FakeSessionEventSource, resetFakeEventSources } from '../support/fakeSessionEventSource'

const base = '/api/chats/orchestrate'
const alpha = { chatId: 'alpha', runId: 'run-alpha', conversationId: 1, name: 'Alpha', model: 'fixture/alpha-model', thinking: 'high', status: 'ready', messages: [] }
const beta = { chatId: 'beta', runId: 'run-beta', conversationId: 1, name: 'Beta', model: 'fixture/beta-model', thinking: 'off', status: 'ready', messages: [] }
const launches = [alpha, beta]

function openApp(onFetch?: (url: string, init?: RequestInit) => Response | Promise<Response> | undefined) {
  window.history.replaceState(null, '', '/')
  vi.stubGlobal('EventSource', FakeSessionEventSource)
  let launch = 0
  vi.stubGlobal('fetch', vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input)
    const custom = onFetch?.(url, init)
    if (custom) return custom
    if (url === '/api/tasks') return Response.json({
      tasks: [{ id: 'preset', name: 'Preset', agent: 'pi-durable', taskType: 'normal', defaultZone: 'zone',
        chatName: '{task.name}', model: 'fixture/model', thinking: 'medium', skill: null, prompt: '' }],
      options: { agents: ['pi-durable'], models: ['fixture/model'], thinking: { 'pi-durable': { 'fixture/model': ['medium'] } }, skills: [] },
    })
    if (url === '/api/scheduler/bots') return Response.json({ bots: [] })
    if (url === '/api/zones') return Response.json({ zones: [{ id: 'zone', path: 'C:\\owned' }] })
    if (url === '/api/chats/preview') return Response.json({ chatNo: 'a7f3c2', name: 'Preset', zone: 'C:\\owned',
      taskId: 'preset', agent: 'pi-durable', chatNameRule: '{task.name}', taskName: 'Preset', zoneName: 'zone' })
    if (url === base && !init?.method) return Response.json({ chats: [] })
    if (url === base && init?.method === 'POST' && launch < launches.length) return Response.json(launches[launch++], { status: 201 })
    if (url.startsWith('/api/chats/history')) return Response.json({ chats: [], hasMore: false })
    return Response.json({}, { status: 404 })
  }))
  render(<App />)
  return userEvent.setup()
}

async function launch(user: UserEvent, name: string) {
  await user.click(screen.getByRole('button', { name: '发起 Chat' }))
  expect(await screen.findByText('Preset', { selector: 'output' })).toBeVisible()
  await user.click(screen.getByTestId('chat-create-submit'))
  return screen.findByRole('tab', { name })
}

function chatSource(chat: typeof alpha) {
  const source = FakeSessionEventSource.instances.find(item => {
    const url = new URL(item.url, window.location.href)
    return !item.closed && url.pathname === base + '/events' && url.searchParams.get('ids')?.split(',').includes(chat.chatId)
  })
  expect(source, `missing SSE for ${chat.chatId}`).toBeDefined()
  return source!
}

it('orchestrate:abort_release keeps pending and failed operations on their run, then selects an adjacent tab after confirmed exit', async () => {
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
      return Response.json({ chatId: 'alpha', runId: 'run-alpha', outcome: 'released' })
    }
    return Response.json({ chatId: 'beta', runId: 'run-beta', outcome: 'released' })
  })
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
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
  await act(() => finishRelease(Response.json({ code: 'orchestrate-release-unconfirmed', message: '未确认 Alpha 进程树退出' }, { status: 502 })))
  expect(betaTab).toHaveAttribute('aria-selected', 'true')
  expect(betaTab).not.toHaveTextContent('失败')
  await user.click(alphaTab)
  expect(screen.getByText('未确认 Alpha 进程树退出')).toBeVisible()
  await user.click(button('释放会话'))
  expect(screen.queryByRole('tab', { name: 'Alpha' })).not.toBeInTheDocument()
  expect(betaTab).toHaveAttribute('aria-selected', 'true')
  await act(() => finishAbort(Response.json({ chatId: 'alpha', runId: 'run-alpha', outcome: 'aborted' })))
  expect(betaTab).not.toHaveTextContent('已中止')
  await user.click(button('释放会话'))
  expect(screen.getByText('尚无打开的 orchestrate Chat。')).toBeVisible()
  await user.click(screen.getByRole('tab', { name: '历史' }))
  expect(screen.getByRole('tab', { name: 'orchestrate' })).toHaveAttribute('aria-selected', 'true')
  expect(calls).toEqual([
    [base + '/alpha/abort', 'run-alpha'], [base + '/alpha/release', 'run-alpha'],
    [base + '/alpha/release', 'run-alpha'], [base + '/beta/release', 'run-beta'],
  ])
})

function emitSnapshot(chat: typeof alpha, update: object) {
  act(() => chatSource(chat).emit('snapshot', { ...chat, ...update }))
}

it('orchestrate:history_resume reads released history and focuses the right run without accepting old events or receipts', async () => {
  // S1/P18/P22/P25: history must be reachable after release, never
  // show persisted native tool status as active, or reopen a departed run.
  const released = { chatId: 'alpha', zoneId: 'history-zone', conversationId: 1, name: 'Alpha', status: 'released' }
  const reopened = { ...alpha, runId: 'run-alpha-reopened' }
  const history = { ...released, working: false, messages: [{ entryId: 5, role: 'assistant', text: 'Committed Alpha reply' }],
    tools: [{ conversationId: 1, entryId: 4, callId: 'archived-tool', name: 'read', path: 'owned.txt', status: 'running' }] }
  const release = Promise.withResolvers<Response>()
  let resumes = 0
  const user = openApp((url) => {
    if (url === base + '/history') return Response.json({ chats: [released] })
    if (url === base + '/history/alpha') return Response.json(history)
    if (url === base + '/alpha/release') return release.promise
    if (url === base + '/alpha/resume') {
      if (++resumes === 1) return Response.json({ code: 'orchestrate-chat-occupied', message: '原存储仍被占用' }, { status: 409 })
      return Response.json(reopened, { status: resumes === 2 ? 201 : 200 })
    }
  })
  const tab = (name: string) => screen.getByRole('tab', { name })
  await user.click(tab('orchestrate'))
  const alphaTab = await launch(user, 'Alpha')
  await launch(user, 'Beta')
  await user.click(alphaTab)
  await user.click(screen.getByRole('button', { name: '释放会话' }))
  emitSnapshot(alpha, { status: 'released', working: false })
  expect(tab('Beta')).toHaveAttribute('aria-selected', 'true')
  await user.click(screen.getByRole('tab', { name: '历史' }))
  const section = within(await screen.findByRole('region', { name: 'orchestrate 历史' }))
  expect(await section.findByRole('cell', { name: /history-zone/ })).toBeVisible()
  expect(section.getByRole('button', { name: 'Resume Alpha' })).toBeVisible()
  await user.click(await section.findByRole('button', { name: 'Alpha' }))
  const committed = await section.findByText('Committed Alpha reply')
  expect(committed).toBeVisible()
  expect(section.getByText('已释放 · 只读历史')).toBeVisible()
  expect(section.getByText('历史状态：running')).toBeVisible()
  expect(screen.queryByRole('textbox', { name: '消息' })).not.toBeInTheDocument()
  const resume = () => section.getByRole('button', { name: 'Resume Alpha' })
  await user.click(resume())
  expect(await section.findByRole('alert')).toHaveTextContent('原存储仍被占用')
  await user.click(resume())
  expect(await screen.findByRole('tab', { name: 'Alpha', selected: true })).toBeVisible()
  await act(() => release.resolve(Response.json({ chatId: 'alpha', runId: alpha.runId, outcome: 'released' })))
  act(() => chatSource(reopened).emit('snapshot', { ...alpha, working: true,
    messages: [{ entryId: 6, role: 'assistant', text: 'Late old reply' }] }))
  expect(screen.queryByText('Late old reply')).not.toBeInTheDocument()
  emitSnapshot(reopened, { working: false, messages: history.messages })
  expect(screen.getByText('Committed Alpha reply')).toBeVisible()
  await user.click(screen.getByRole('textbox', { name: '消息' }))
  await user.paste('Retain this draft')
  await user.click(tab('Beta'))
  await user.click(screen.getByRole('tab', { name: '历史' }))
  await user.click(await section.findByRole('button', { name: 'Resume Alpha' }))
  expect(await screen.findByRole('tab', { name: 'Alpha', selected: true })).toBeVisible()
  expect(screen.getAllByRole('tab', { name: 'Alpha' })).toHaveLength(1)
  expect(screen.getByRole('textbox', { name: '消息' })).toHaveValue('Retain this draft')
})

it('orchestrate history searches names, zones and IDs without resuming, and keeps only the selected transcript open', async () => {
  const records = [
    { ...alpha, chatId: 'chat-alpha-123', zoneId: 'Project-One', status: 'released' },
    { ...beta, chatId: 'chat-beta-456', zoneId: 'Project-Two', status: 'released' },
  ]
  const calls: string[] = []
  const user = openApp((url) => {
    calls.push(url)
    if (url === base + '/history') return Response.json({ chats: records })
    const item = records.find(record => url === base + '/history/' + record.chatId)
    if (item) return Response.json({ ...item, messages: [{ entryId: 1, role: 'assistant', text: `${item.name} saved reply` }] })
  })
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
  await user.click(screen.getByRole('tab', { name: '历史' }))
  const search = await screen.findByRole('searchbox', { name: '查找历史' })
  for (const query of [' ALPHA ', 'project-one', 'alpha-123']) {
    await user.clear(search)
    await user.type(search, query)
    expect(screen.getByRole('button', { name: 'Alpha' })).toBeVisible()
    expect(screen.queryByRole('button', { name: 'Beta' })).not.toBeInTheDocument()
    expect(screen.getByText('1 / 2 条 Chat')).toBeVisible()
  }
  await user.clear(search)
  await user.type(search, 'not-present')
  expect(screen.getByText('没有匹配的历史。试试其他名称、zone 或 Chat ID。')).toBeVisible()
  await user.click(screen.getByRole('button', { name: '清空搜索' }))
  const alphaButton = screen.getByRole('button', { name: 'Alpha' })
  await user.click(alphaButton)
  expect(await screen.findByText('Alpha saved reply')).toBeVisible()
  await user.click(screen.getByRole('button', { name: 'Beta' }))
  expect(await screen.findByText('Beta saved reply')).toBeVisible()
  expect(screen.queryByText('Alpha saved reply')).not.toBeInTheDocument()
  await user.click(screen.getByRole('button', { name: '收起正文' }))
  expect(screen.queryByText('Beta saved reply')).not.toBeInTheDocument()
  expect(screen.getByRole('button', { name: 'Beta' })).toHaveFocus()
  expect(calls.some(url => url.endsWith('/resume'))).toBe(false)
})

it('orchestrate:tools updates the original row through all native states and restores history without duplicates', async () => {
  // S1 view fixture only (P28/P30), not evidence of tool execution. A view
  // appending snapshots, keying by state/callId alone, or translating native
  // statuses cannot preserve the original row through progress and replay.
  const user = openApp()
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
  await launch(user, 'Alpha')
  const transcript = within(screen.getByRole('list', { name: '对话正文' }))
  const current = { conversationId: 1, entryId: 8, callId: 'same-call', name: 'read', path: 'left/same.txt' }
  const earlier = { ...current, entryId: 3, path: 'right/same.txt', status: 'done', isError: false }
  function update(status: string, isError?: boolean) {
    emitSnapshot(alpha, { working: status !== 'done', tools: [earlier, { ...current, status, isError }] })
  }
  const rowFor = (file: string) => transcript.getByText(file, { exact: true }).closest('li')!
  update('pending')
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
  act(() => { chatSource(alpha).fail(); chatSource(alpha).open() })
  update('done', true)
  expect(transcript.getAllByRole('listitem')).toEqual([rowFor('right/same.txt'), row])
})

it('orchestrate:tools accepts registered names and renders only bounded detail after expansion', async () => {
  const user = openApp()
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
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

it('orchestrate:reconnect attaches an active run read-only and fills the SSE gap without stale tool state', async () => {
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
    if (url === base && !init?.method) return Response.json({ chats: [alpha] })
    if (url === base + '/history/alpha') return Response.json({
      ...alpha, zoneId: 'history-zone', messages: disconnectedHistory ? [old, gap] : [old],
      tools: [{ ...tool, status: disconnectedHistory ? 'done' : 'running', ...(disconnectedHistory ? { isError: true } : {}) }],
    })
  })
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
  const panel = within(await screen.findByRole('tabpanel', { name: 'Alpha' }))
  const source = chatSource(alpha)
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

it('orchestrate:reconnect retries an unknown submission only by explicit action and keeps independent inputs distinct', async () => {
  // S1/P42: simulate a server that processed the first POST but whose receipt
  // was lost. A second click must not send the original text under a new ID.
  const calls: { runId: string; requestId: string; text: string }[] = []
  const user = openApp((url, init) => {
    if (url !== base + '/alpha/input') return
    const input = JSON.parse(String(init?.body)) as typeof calls[number]
    calls.push(input)
    if (calls.length === 1) return Promise.reject(new TypeError('connection lost'))
    if (calls.length === 2) return Response.json({ code: 'orchestrate-input-unconfirmed', message: '未确认输入是否提交；不自动重发。' }, { status: 502 })
    return Response.json({ ...input, chatId: 'alpha', submissionId: calls.length === 3 ? 8 : 9 }, { status: 202 })
  })
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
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

it('orchestrate:viewport follows keyboard resize and pan, preserves zoom, and releases listeners outside the conversation', async () => {
  const viewport = Object.assign(new EventTarget(), { height: 844, offsetTop: 0, scale: 1 })
  vi.stubGlobal('visualViewport', viewport)
  const user = openApp()
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
  const shell = screen.getByRole('main').closest('.app-layout') as HTMLElement
  const height = () => shell.style.getPropertyValue('--conversation-height')
  expect(height()).toBe('844px')
  act(() => {
    viewport.height = 390
    viewport.dispatchEvent(new Event('resize'))
    viewport.offsetTop = 80
    viewport.dispatchEvent(new Event('scroll'))
  })
  expect(height()).toBe('390px')
  expect(shell.style.getPropertyValue('--conversation-top')).toBe('80px')
  act(() => {
    viewport.scale = 2
    viewport.height = 195
    viewport.offsetTop = 120
    viewport.dispatchEvent(new Event('resize'))
    viewport.dispatchEvent(new Event('scroll'))
  })
  expect(height()).toBe('390px')
  expect(shell.style.getPropertyValue('--conversation-top')).toBe('80px')
  act(() => {
    viewport.scale = 1
    viewport.height = 844
    viewport.offsetTop = 0
    viewport.dispatchEvent(new Event('resize'))
  })
  expect(height()).toBe('844px')
  await user.click(screen.getByRole('tab', { name: '历史' }))
  expect(height()).toBe('')
  act(() => viewport.dispatchEvent(new Event('resize')))
  expect(height()).toBe('')
  await user.click(screen.getByRole('tab', { name: '对话' }))
  expect(height()).toBe('844px')
  await user.click(screen.getByTestId('server-button'))
  expect(height()).toBe('')
})

it('orchestrate:viewport remains usable without the visual viewport API', async () => {
  vi.stubGlobal('visualViewport', undefined)
  const user = openApp()
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
  await launch(user, 'Alpha')
  await user.type(screen.getByRole('textbox', { name: '消息' }), 'Draft without viewport API')
  expect(screen.getByRole('textbox', { name: '消息' })).toHaveValue('Draft without viewport API')
  expect(screen.getByRole('button', { name: '发送' })).toBeEnabled()
})

afterEach(() => {
  vi.unstubAllGlobals()
  resetFakeEventSources()
  sessionStorage.clear()
  localStorage.clear()
})

it('orchestrate:interaction renders native user text and replaces the live partial with a single final answer', async () => {
  // S1/P14: a final-only UI or one appending snapshots would hide the literal
  // partial while generation is open or duplicate text at the final commit.
  const user = openApp()
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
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

it('orchestrate:interaction keeps draft and delayed send feedback on their original Chat', async () => {
  // S1/P12/P18: distinguish fixed drafts by text, Chat and run, then finish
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
    return Response.json({ chatId: 'beta', runId: 'run-beta', requestId: input.requestId, submissionId: 42 }, { status: 202 })
  })
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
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
  await act(() => finishAlpha(Response.json({ code: 'orchestrate-run-not-ready', message: 'Alpha rejected this send' }, { status: 409 })))
  expect(screen.getByText('Alpha rejected this send')).not.toBeVisible()
  expect(draft()).toHaveValue('Beta fixed draft')
  await user.click(screen.getByRole('button', { name: '发送' }))
  expect(draft()).toHaveValue('')
  await user.click(alphaTab)
  expect(screen.getByRole('alert')).toHaveTextContent('Alpha rejected this send')
  expect(draft()).toHaveValue('Alpha fixed draft')
  expect(calls.map(({ url, runId, text }) => [url, runId, text])).toEqual([
    ['/api/chats/orchestrate/alpha/input', 'run-alpha', 'Alpha fixed draft'],
    ['/api/chats/orchestrate/beta/input', 'run-beta', 'Beta fixed draft'],
  ])
})

it('orchestrate:interaction surfaces progress, background success and background failure on the receiving tab', async () => {
  // S1/P11/P13/P18: the selected Chat differs at both settlements; a
  // snapshot carrying the wrong run must not change the tab or its transcript.
  const user = openApp()
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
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

it('orchestrate:composer sends the selected conversation target while the root keeps its own input and body', async () => {
  // S1/P4/P21: the request carries the focused conversation; a send from the
  // root stays on the root, and child input never replaces the root body.
  const focusCalls: Record<string, unknown>[] = []
  const inputs: Record<string, unknown>[] = []
  const rootReply = 'Root body after child input'
  const user = openApp((url, init) => {
    if (url === base + '/alpha/focus') {
      const body = JSON.parse(String(init?.body)) as Record<string, unknown>
      focusCalls.push(body)
      return Response.json({ chatId: 'alpha', runId: body.runId, conversationId: body.conversationId })
    }
    if (url === base + '/alpha/input') {
      const body = JSON.parse(String(init?.body)) as Record<string, unknown>
      inputs.push(body)
      return Response.json({ ...body, chatId: 'alpha', submissionId: inputs.length }, { status: 202 })
    }
    if (url.startsWith(base + '/history/alpha')) {
      const child = new URL(url, 'http://owned').searchParams.get('conversationId') === '2'
      return Response.json({ ...alpha, zoneId: 'history-zone', transcriptConversationId: child ? 2 : 1,
        messages: [{ entryId: child ? 21 : 11, role: 'assistant', text: child ? 'Child body' : rootReply }], working: false })
    }
  })
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
  await launch(user, 'Alpha')
  const rootCall = { callId: 'root-call', mapTitle: '根流程', conversationId: 1, status: 'active',
    nodes: [{ nodeId: 'child', status: 'launched', attemptId: 'child-call' }] }
  const childCall = { callId: 'child-call', parentCallId: 'root-call', mapTitle: '子流程', conversationId: 2, status: 'active', nodes: [] }
  emitSnapshot(alpha, { working: false, focusedConversationId: 1,
    messages: [{ entryId: 1, role: 'assistant', text: 'Root body' }], workflow: { calls: [rootCall, childCall] } })
  const tree = screen.getByRole('region', { name: '会话树' })
  await user.click(within(tree).getByRole('button', { name: 'Map manager 子流程' }))
  expect(await screen.findByText('Child body')).toBeVisible()
  await user.type(screen.getByRole('textbox', { name: '消息' }), 'Child manager instruction')
  await user.click(screen.getByRole('button', { name: '发送' }))
  await vi.waitFor(() => expect(inputs).toHaveLength(1))
  expect(inputs[0]).toMatchObject({ runId: alpha.runId, text: 'Child manager instruction', conversationId: 2 })
  await user.click(within(tree).getByRole('button', { name: '根 conversation' }))
  expect(await screen.findByText(rootReply)).toBeVisible()
  expect(screen.queryByText('Child body')).not.toBeInTheDocument()
  await user.type(screen.getByRole('textbox', { name: '消息' }), 'Root instruction')
  await user.click(screen.getByRole('button', { name: '发送' }))
  await vi.waitFor(() => expect(inputs).toHaveLength(2))
  expect(inputs[1]).toMatchObject({ runId: alpha.runId, text: 'Root instruction', conversationId: 1 })
  expect(focusCalls.map(call => call.conversationId)).toEqual([2, 1])
})

it('orchestrate:composer keeps drafts, pending inputs and receipts on their own conversation', async () => {
  // S1/P21: a delayed child send settles after the user returns to the root;
  // its receipt, retry action and local key stay with the child, while the
  // root draft and body are untouched.
  const inputs: Record<string, unknown>[] = []
  const childResponse = Promise.withResolvers<Response>()
  const key = (conversationId: number) => `orchestrate:pending:alpha:run-alpha:${conversationId}`
  const user = openApp((url, init) => {
    if (url === base + '/alpha/focus') {
      const body = JSON.parse(String(init?.body)) as Record<string, unknown>
      return Response.json({ chatId: 'alpha', runId: body.runId, conversationId: body.conversationId })
    }
    if (url === base + '/alpha/input') {
      const body = JSON.parse(String(init?.body)) as Record<string, unknown>
      inputs.push(body)
      if (inputs.length === 1) return childResponse.promise
      if (inputs.length === 2) return Response.json({ code: 'orchestrate-input-unconfirmed', message: '未确认输入是否提交；不自动重发。' }, { status: 502 })
      return Response.json({ ...body, chatId: 'alpha', submissionId: 9 }, { status: 202 })
    }
    if (url.startsWith(base + '/history/alpha')) {
      const child = new URL(url, 'http://owned').searchParams.get('conversationId') === '2'
      return Response.json({ ...alpha, zoneId: 'history-zone', transcriptConversationId: child ? 2 : 1,
        messages: [{ entryId: child ? 21 : 11, role: 'assistant', text: child ? 'Child body' : 'Root body' }], working: false })
    }
  })
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
  await launch(user, 'Alpha')
  const rootCall = { callId: 'root-call', mapTitle: '根流程', conversationId: 1, status: 'active',
    nodes: [{ nodeId: 'child', status: 'launched', attemptId: 'child-call' }] }
  const childCall = { callId: 'child-call', parentCallId: 'root-call', mapTitle: '子流程', conversationId: 2, status: 'active', nodes: [] }
  emitSnapshot(alpha, { working: false, focusedConversationId: 1,
    messages: [{ entryId: 1, role: 'assistant', text: 'Root body' }], workflow: { calls: [rootCall, childCall] } })
  const tree = screen.getByRole('region', { name: '会话树' })
  const rootEdge = within(tree).getByRole('button', { name: '根 conversation' })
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
  await act(async () => { childResponse.resolve(Response.json({ ...inputs[0], chatId: 'alpha', submissionId: 5 }, { status: 202 })) })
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

it('orchestrate:composer is disabled for a non-ready run and rejects an unknown conversation target', async () => {
  // S1/P16/P28: the existing unavailable hint governs the composer, and a
  // target outside the current run is reported on the conversation that sent it.
  const inputs: Record<string, unknown>[] = []
  const user = openApp((url, init) => {
    if (url === base + '/alpha/focus') {
      const body = JSON.parse(String(init?.body)) as Record<string, unknown>
      return Response.json({ chatId: 'alpha', runId: body.runId, conversationId: body.conversationId })
    }
    if (url === base + '/alpha/input') {
      const body = JSON.parse(String(init?.body)) as Record<string, unknown>
      inputs.push(body)
      if (inputs.length === 1) return Response.json({ code: 'orchestrate-input-unknown',
        message: '该 conversation 不属于当前 Chat 的运行。' }, { status: 400 })
      return Response.json({ code: 'orchestrate-run-not-ready', message: '该 Chat 运行实例不接受输入。' }, { status: 409 })
    }
    if (url.startsWith(base + '/history/alpha')) {
      const child = new URL(url, 'http://owned').searchParams.get('conversationId') === '2'
      return Response.json({ ...alpha, zoneId: 'history-zone', transcriptConversationId: child ? 2 : 1,
        messages: [{ entryId: child ? 21 : 11, role: 'assistant', text: child ? 'Child body' : 'Root body' }], working: false })
    }
  })
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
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
  expect(await screen.findByRole('alert')).toHaveTextContent('该 conversation 不属于当前 Chat 的运行。')
  expect(screen.queryByText('输入已接纳，回复以对话正文为准。')).not.toBeInTheDocument()
  expect(inputs[0]).toMatchObject({ runId: alpha.runId, conversationId: 2, text: 'Child rejected input' })
  await user.clear(composer())
  await user.type(composer(), 'Child refused run')
  await user.click(screen.getByRole('button', { name: '发送' }))
  expect(await screen.findByRole('alert')).toHaveTextContent('该 Chat 运行实例不接受输入。')
  expect(inputs[1]).toMatchObject({ runId: alpha.runId, conversationId: 2, text: 'Child refused run' })
})

it('keeps Enter as a newline and sends the same draft with Ctrl or Meta Enter, but not during composition', async () => {
  const inputs: { text: string; requestId: string }[] = []
  const user = openApp((url, init) => {
    if (url !== base + '/alpha/input') return
    const input = JSON.parse(String(init?.body))
    inputs.push(input)
    return Response.json({ ...input, chatId: alpha.chatId, submissionId: inputs.length })
  })
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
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

it('keeps native approval open-ended and lets Close and Escape dismiss it without refusing', async () => {
  const submissions: object[] = []
  const user = openApp((url, init) => {
    if (url !== base + '/alpha/confirm') return
    const body = JSON.parse(String(init?.body))
    submissions.push(body)
    return Response.json({ chatId: alpha.chatId, ...body })
  })
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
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
    return submissions.length === 1 ? first.promise : Response.json({ chatId: alpha.chatId, ...body })
  })
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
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

it('retains a native decision across page reload and binds its retry to the current run of the same Chat', async () => {
  const reopened = { ...alpha, runId: 'run-alpha-resumed' }
  const submissions: { chatId: string; runId: string; confirmationId: string; approved: boolean }[] = []
  const confirm = (url: string, init?: RequestInit) => {
    if (url !== base + '/alpha/confirm' && url !== base + '/beta/confirm') return
    const body = { chatId: url.split('/').at(-2), ...JSON.parse(String(init?.body)) }
    submissions.push(body)
    if (submissions.length === 1) return Promise.reject(new Error('response lost'))
    if (submissions.length === 2) return Response.json({ code: 'orchestrate-run-mismatch', message: '运行实例已更换。' }, { status: 409 })
    return Response.json(body)
  }
  const user = openApp(confirm)
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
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
    ? Response.json({ chats: [beta, reopened] }) : confirm(url, init))
  await reloaded.click(screen.getByRole('tab', { name: 'orchestrate' }))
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
  const sent = { chatId: alpha.chatId, runId: alpha.runId, confirmationId: 'native-delegate', approved: false }
  expect(submissions).toEqual([sent, sent, { ...sent, runId: reopened.runId }])
})

it('does not send a native decision if the browser cannot save the retry intent', async () => {
  const submissions: object[] = []
  const user = openApp((url, init) => {
    if (url !== base + '/alpha/confirm') return
    const body = JSON.parse(String(init?.body))
    submissions.push(body)
    return Response.json({ chatId: alpha.chatId, ...body })
  })
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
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

it('shows the root conversation, Map manager branches and nested Maps in dispatch order', async () => {
  const user = openApp()
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
  await launch(user, 'Alpha')
  const rootCall = { callId: 'call-root', mapTitle: '根流程', conversationId: 1, status: 'active', nodes: [
    { nodeId: 'later', status: 'launched', attemptId: 'dispatch:10', execution: { kind: 'external', chatId: 'pi-later' } },
    { nodeId: 'undispatched', status: 'pending' },
    { nodeId: 'first', status: 'launched', attemptId: 'dispatch:2', execution: { kind: 'native', conversationId: 2 } },
  ] }
  const childCall = { callId: 'dispatch:2', parentCallId: 'call-root', mapTitle: '子流程', conversationId: 2, status: 'active', nodes: [
    { nodeId: 'worker', status: 'completed', attemptId: 'dispatch:3', execution: { kind: 'external', chatId: 'pi-worker' } },
  ] }
  emitSnapshot(alpha, { working: false, workflow: { calls: [childCall, rootCall] } })
  const tree = screen.getByRole('region', { name: '会话树' })
  expect(within(tree).getByText('根 conversation')).toBeVisible()
  expect(within(tree).getByText('根流程')).toBeVisible()
  const root = within(tree).getByRole('listitem', { name: '根 conversation' })
  const branches = within(root).getByRole('list', { name: '根流程 的分支' })
  expect([...branches.children].map(item => item.getAttribute('aria-label')))
    .toEqual(['Map manager 子流程', '节点 later'])
  // A native execution is the child Map's conversation edge, not a node endpoint.
  const child = within(branches).getByRole('listitem', { name: 'Map manager 子流程' })
  expect(within(child).getByText('子流程', { exact: true }).parentElement).toHaveTextContent('执行中')
  expect(within(child).queryByRole('button', { name: /^节点 first/ })).not.toBeInTheDocument()
  expect(within(child).queryByText('详情')).not.toBeInTheDocument()
  expect(within(child).getByRole('button', { name: '节点 worker completed' })).toBeVisible()
  expect(within(child).getByText('worker')).toBeVisible()
  expect(within(child).getByText('completed')).toBeVisible()
  expect(within(tree).queryByText('undispatched')).not.toBeInTheDocument()
})

it('renders external, script and end node executions as virtual edges ending in focusable node endpoints', async () => {
  const user = openApp()
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
  await launch(user, 'Alpha')
  const rootCall = { callId: 'call-root', mapTitle: '根流程', conversationId: 1, status: 'active', nodes: [
    { nodeId: 'review', status: 'failed', attemptId: 'dispatch:1', execution: { kind: 'external', chatId: 'pi-leaf' } },
    { nodeId: 'script', status: 'unknown', attemptId: 'dispatch:2', execution: { kind: 'script', pid: 4242 } },
    { nodeId: 'finish', status: 'launched', attemptId: 'dispatch:3', execution: { kind: 'end' } },
    { nodeId: 'pending', status: 'launched', attemptId: 'dispatch:4', execution: { kind: 'external' } },
    { nodeId: 'undispatched', status: 'pending' },
  ] }
  emitSnapshot(alpha, { working: false, messages: [{ entryId: 1, role: 'assistant', text: '根正文' }],
    workflow: { calls: [rootCall] } })
  const tree = screen.getByRole('region', { name: '会话树' })
  const branches = within(within(tree).getByRole('listitem', { name: '根 conversation' }))
    .getByRole('list', { name: '根流程 的分支' })
  expect([...branches.children].map(item => item.getAttribute('aria-label')))
    .toEqual(['节点 review', '节点 script', '节点 finish', '节点 pending'])
  const item = (nodeId: string) => within(branches).getByRole('listitem', { name: `节点 ${nodeId}` })
  const endpoint = (nodeId: string, status: string) => {
    const control = within(item(nodeId)).getByRole('button', { name: `节点 ${nodeId} ${status}` })
    expect(within(item(nodeId)).getAllByRole('button')).toEqual([control])
    return control
  }
  const review = endpoint('review', 'failed')
  expect(review).toHaveTextContent('failed')
  const script = endpoint('script', 'unknown')
  expect(script).toHaveTextContent('unknown')
  const finish = endpoint('finish', 'launched')
  endpoint('pending', 'launched')
  // An end node shares the endpoint language of the other node executions.
  expect(finish).toHaveTextContent('节点')
  expect(finish).not.toHaveTextContent('end')
  expect(within(branches).queryByText('undispatched')).not.toBeInTheDocument()
  const transcript = within(screen.getByRole('region', { name: '对话阅读区' }))
  expect(transcript.getByText('根正文')).toBeVisible()
  await user.click(review)
  await user.click(item('review'))
  expect(transcript.getByText('根正文')).toBeVisible()
  script.focus()
  expect(script).toHaveFocus()
  await user.keyboard('{Enter}')
  expect(transcript.getByText('根正文')).toBeVisible()
  await user.tab()
  expect(item('script')).not.toContainElement(document.activeElement as HTMLElement)
  await user.click(screen.getByText('运行概要 · 1'))
  expect(screen.getByText(/undispatched · pending/)).toBeVisible()
})

it('operates conversation edges and node endpoints from the keyboard', async () => {
  const focusCalls: Record<string, unknown>[] = []
  const user = openApp((url, init) => {
    if (url === base + '/alpha/focus') {
      const body = JSON.parse(String(init?.body)) as Record<string, unknown>
      focusCalls.push(body)
      return Response.json({ chatId: 'alpha', runId: alpha.runId, conversationId: body.conversationId })
    }
    if (url.startsWith(base + '/history/alpha')) {
      const requested = new URL(url, 'http://owned').searchParams.get('conversationId')
      return Response.json({ ...alpha, zoneId: 'history-zone', transcriptConversationId: Number(requested ?? 1),
        messages: [{ entryId: Number(requested ?? 1), role: 'assistant', text: requested === '2' ? 'Child body' : 'Root body' }],
        working: false })
    }
  })
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
  await launch(user, 'Alpha')
  const rootCall = { callId: 'root-call', mapTitle: '根流程', conversationId: 1, status: 'active',
    nodes: [{ nodeId: 'child', status: 'launched', attemptId: 'child-call', execution: { kind: 'native', conversationId: 2 } }] }
  const childCall = { callId: 'child-call', parentCallId: 'root-call', mapTitle: '子流程', conversationId: 2, status: 'active',
    nodes: [{ nodeId: 'worker', status: 'completed', attemptId: 'worker-call', execution: { kind: 'external', chatId: 'pi-worker' } }] }
  emitSnapshot(alpha, { working: false, focusedConversationId: 1,
    messages: [{ entryId: 1, role: 'assistant', text: 'Root body' }], workflow: { calls: [rootCall, childCall] } })
  const tree = screen.getByRole('region', { name: '会话树' })
  const rootEdge = within(tree).getByRole('button', { name: '根 conversation' })
  const childEdge = within(tree).getByRole('button', { name: 'Map manager 子流程' })
  const childItem = within(tree).getByRole('listitem', { name: 'Map manager 子流程' })
  const workerEndpoint = within(childItem).getByRole('button', { name: '节点 worker completed' })
  rootEdge.focus()
  await user.tab()
  expect(childEdge).toHaveFocus()
  await user.keyboard('{Enter}')
  await vi.waitFor(() => expect(focusCalls).toEqual([{ runId: alpha.runId, conversationId: 2 }]))
  await vi.waitFor(() => expect(childEdge).toHaveAttribute('aria-current', 'true'))
  expect(await screen.findByText('Child body')).toBeVisible()
  await vi.waitFor(() => expect(childEdge).toBeEnabled())
  childEdge.focus()
  await user.tab()
  expect(workerEndpoint).toHaveFocus()
  await user.keyboard(' ')
  const details = within(childItem).getByRole('group', { name: '节点 worker 的详情' })
  expect(details).toBeVisible()
  expect(details).toHaveTextContent('pi-worker')
  await user.keyboard(' ')
  expect(within(childItem).queryByRole('group', { name: '节点 worker 的详情' })).not.toBeInTheDocument()
  childEdge.focus()
  await user.tab({ shift: true })
  expect(rootEdge).toHaveFocus()
  await user.keyboard(' ')
  await vi.waitFor(() => expect(focusCalls).toHaveLength(2))
  expect(focusCalls[1]).toEqual({ runId: alpha.runId, conversationId: 1 })
  expect(await screen.findByText('Root body')).toBeVisible()
})

it('renders chief Task delegations as virtual task edges and leaves Map delegations to the workflow', async () => {
  const user = openApp()
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
  await launch(user, 'Alpha')
  const mapCall = { callId: 'chief:1', mapTitle: '委派流程', conversationId: 2, status: 'active', nodes: [] }
  emitSnapshot(alpha, { working: false, workflow: { calls: [mapCall] }, tools: [
    { conversationId: 1, entryId: 2, callId: 'task-delegate', name: 'chief_delegate', status: 'done', isError: false,
      target: { kind: 'task', botId: 'worker-bot', taskId: 'leaf', chatId: 'child-chat' },
      resultText: '{"id":"native-task-1","name":"Delegated original Task","taskId":"leaf","stage":"starting"}' },
    { conversationId: 1, entryId: 3, callId: 'map-delegate', name: 'chief_delegate', status: 'done', isError: false,
      target: { kind: 'map', callId: 'chief:1' }, resultText: '{"callId":"chief:1","conversationId":2}' },
  ] })
  const tree = screen.getByRole('region', { name: '会话树' })
  const root = within(tree).getByRole('listitem', { name: '根 conversation' })
  const branches = within(root).getByRole('list', { name: 'Alpha 的分支' })
  expect([...branches.children].map(item => item.getAttribute('aria-label')))
    .toEqual(['Map manager 委派流程', 'Task 委派 worker-bot'])
  expect(within(tree).getAllByRole('listitem', { name: 'Map manager 委派流程' })).toHaveLength(1)
  const delegation = within(branches).getByRole('listitem', { name: 'Task 委派 worker-bot' })
  const endpoint = within(delegation).getByRole('button', { name: 'Task 委派 worker-bot' })
  expect(endpoint).toHaveTextContent('Task')
  expect(endpoint).toHaveTextContent('worker-bot')
  expect(within(tree).queryByText('Delegated original Task')).not.toBeInTheDocument()
  expect(within(tree).queryByText('child-chat')).not.toBeInTheDocument()
})

it('keeps a chief Task delegation non-selectable and its input on the root conversation', async () => {
  const requests: { url: string; body: string }[] = []
  const user = openApp((url, init) => {
    if (url !== base + '/alpha/input' || init?.method !== 'POST') return
    const body = String(init.body)
    requests.push({ url, body })
    return Response.json({ chatId: 'alpha', runId: 'run-alpha', requestId: JSON.parse(body).requestId, submissionId: 1 })
  })
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
  await launch(user, 'Alpha')
  emitSnapshot(alpha, { working: false, messages: [{ entryId: 1, role: 'assistant', text: '根正文' }],
    tools: [{ conversationId: 1, entryId: 2, callId: 'task-delegate', name: 'chief_delegate', status: 'done', isError: false,
      target: { kind: 'task', botId: 'worker-bot', taskId: 'leaf', chatId: 'child-chat' } }] })
  const tree = screen.getByRole('region', { name: '会话树' })
  const item = within(tree).getByRole('listitem', { name: 'Task 委派 worker-bot' })
  await user.click(within(item).getByRole('button', { name: 'Task 委派 worker-bot' }))
  await user.click(item)
  expect(within(screen.getByRole('region', { name: '对话阅读区' })).getByText('根正文')).toBeVisible()
  expect(screen.getByRole('tablist', { name: 'orchestrate Chats' }).querySelectorAll('[role="tab"]')).toHaveLength(1)
  expect(screen.getByRole('textbox', { name: '消息' })).not.toBeDisabled()
  await user.type(screen.getByRole('textbox', { name: '消息' }), 'root input')
  await user.click(screen.getByRole('button', { name: '发送' }))
  await vi.waitFor(() => expect(requests).toHaveLength(1))
  expect(requests[0].url).toBe(base + '/alpha/input')
  expect(JSON.parse(requests[0].body)).toMatchObject({ runId: 'run-alpha', text: 'root input' })
})

it('expands inline node endpoint details with execution facts without covering the transcript', async () => {
  const user = openApp()
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
  await launch(user, 'Alpha')
  const rootCall = { callId: 'call-root', mapTitle: '根流程', conversationId: 1, status: 'active', nodes: [
    { nodeId: 'nested', status: 'succeeded', attemptId: 'dispatch:0', execution: { kind: 'native', conversationId: 2 } },
    { nodeId: 'review', status: 'failed', attemptId: 'dispatch:1', execution: { kind: 'external', chatId: 'pi-leaf' },
      approved: 'manual', collected: false },
    { nodeId: 'script', status: 'unknown', attemptId: 'dispatch:2', execution: { kind: 'script', pid: 4242 } },
    { nodeId: 'finish', status: 'launched', attemptId: 'dispatch:3', execution: { kind: 'end', chatId: 'pi-end' } },
  ] }
  const childCall = { callId: 'dispatch:0', parentCallId: 'call-root', mapTitle: '子流程', conversationId: 2, status: 'active', nodes: [] }
  emitSnapshot(alpha, { working: false, messages: [{ entryId: 1, role: 'assistant', text: '根正文' }],
    workflow: { calls: [rootCall, childCall] } })
  const tree = screen.getByRole('region', { name: '会话树' })
  const branches = within(within(tree).getByRole('listitem', { name: '根 conversation' }))
    .getByRole('list', { name: '根流程 的分支' })
  const item = (nodeId: string) => within(branches).getByRole('listitem', { name: `节点 ${nodeId}` })
  const details = (nodeId: string) => within(item(nodeId)).queryByRole('group', { name: `节点 ${nodeId} 的详情` })
  expect(details('review')).not.toBeInTheDocument()
  await user.click(within(item('review')).getByRole('button', { name: '节点 review failed' }))
  const review = details('review')!
  expect(review).toBeVisible()
  expect(review).toHaveTextContent('chatId')
  expect(review).toHaveTextContent('pi-leaf')
  expect(review).toHaveTextContent('kind')
  expect(review).toHaveTextContent('task')
  expect(review).toHaveTextContent('status')
  expect(review).toHaveTextContent('failed')
  expect(review).toHaveTextContent('approved')
  expect(review).toHaveTextContent('manual')
  expect(review).toHaveTextContent('collected')
  expect(review).toHaveTextContent('false')
  // Detail is inline under its endpoint; the transcript stays visible.
  expect(item('review')).toContainElement(review)
  expect(screen.getByRole('region', { name: '对话阅读区' })).toHaveTextContent('根正文')
  // Map conversation edges are focus controls and carry no endpoint details.
  const map = within(branches).getByRole('listitem', { name: 'Map manager 子流程' })
  expect(within(map).getAllByRole('button')).toHaveLength(1)
  expect(within(map).queryByRole('group')).not.toBeInTheDocument()
  expect(within(map).queryByText('chatId')).not.toBeInTheDocument()
  // A second click collapses the inline details.
  await user.click(within(item('review')).getByRole('button', { name: '节点 review failed' }))
  expect(details('review')).not.toBeInTheDocument()
  expect(screen.getByRole('region', { name: '对话阅读区' })).toHaveTextContent('根正文')
})

it('keeps expanded endpoint details live across snapshots while pending targets stay non-error', async () => {
  const user = openApp()
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
  await launch(user, 'Alpha')
  const rootCall = { callId: 'call-root', mapTitle: '根流程', conversationId: 1, status: 'active', nodes: [
    { nodeId: 'review', status: 'launched', attemptId: 'dispatch:1', execution: { kind: 'external' } },
    { nodeId: 'script', status: 'unknown', attemptId: 'dispatch:2', execution: { kind: 'script', pid: 4242 } },
    { nodeId: 'finish', status: 'launched', attemptId: 'dispatch:3', execution: { kind: 'end' } },
  ] }
  emitSnapshot(alpha, { working: false, messages: [{ entryId: 1, role: 'assistant', text: '根正文' }],
    workflow: { calls: [rootCall] } })
  const tree = screen.getByRole('region', { name: '会话树' })
  const branches = within(within(tree).getByRole('listitem', { name: '根 conversation' }))
    .getByRole('list', { name: '根流程 的分支' })
  const item = (nodeId: string) => within(branches).getByRole('listitem', { name: `节点 ${nodeId}` })
  const details = (nodeId: string) => within(item(nodeId)).queryByRole('group', { name: `节点 ${nodeId} 的详情` })
  await user.click(within(item('review')).getByRole('button', { name: '节点 review launched' }))
  const pending = details('review')!
  expect(pending).toHaveTextContent('chatId')
  expect(pending).toHaveTextContent('pending')
  expect(pending).toHaveTextContent('kind')
  expect(pending).toHaveTextContent('task')
  // Missing approved and collected values omit their rows instead of rendering empty fields.
  expect(within(pending).queryByText('approved')).not.toBeInTheDocument()
  expect(within(pending).queryByText('collected')).not.toBeInTheDocument()
  expect(pending.querySelectorAll('dd')).toHaveLength(3)
  // script uses pid and script kind; end keeps its kind in the details.
  await user.click(within(item('script')).getByRole('button', { name: '节点 script unknown' }))
  expect(details('script')).toHaveTextContent('pid')
  expect(details('script')).toHaveTextContent('4242')
  expect(details('script')).toHaveTextContent('script')
  expect(details('script')).toHaveTextContent('unknown')
  await user.click(within(item('finish')).getByRole('button', { name: '节点 finish launched' }))
  expect(details('finish')).toHaveTextContent('end')
  expect(details('finish')).toHaveTextContent('pending')
  // Snapshot updates refresh the open details and keep them expanded.
  emitSnapshot(alpha, { working: false, workflow: { calls: [{ ...rootCall, nodes: [
    { nodeId: 'review', status: 'completed', attemptId: 'dispatch:1', execution: { kind: 'external', chatId: 'pi-live' },
      approved: 'auto', collected: true },
    rootCall.nodes[1],
    rootCall.nodes[2],
  ] }] } })
  const live = details('review')!
  expect(live).toBeVisible()
  expect(live).toHaveTextContent('pi-live')
  expect(live).not.toHaveTextContent('pending')
  expect(live).toHaveTextContent('completed')
  expect(live).toHaveTextContent('approved')
  expect(live).toHaveTextContent('auto')
  expect(live).toHaveTextContent('collected')
  expect(live).toHaveTextContent('true')
  expect(within(item('review')).getByRole('button', { name: '节点 review completed' })).toHaveAttribute('aria-expanded', 'true')
  expect(screen.getByRole('region', { name: '对话阅读区' })).toHaveTextContent('根正文')
})

it('renders each loaded conversation phase and never animates virtual edges', async () => {
  const user = openApp()
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
  await launch(user, 'Alpha')
  const managed = [
    ['子流程 2', 2, 'tools'], ['子流程 3', 3, 'waiting'], ['子流程 4', 4, 'after-run'],
    ['子流程 5', 5, 'idle'], ['子流程 6', 6, 'failed'],
  ] as const
  const rootCall = { callId: 'root-call', mapTitle: '根流程', conversationId: 1, status: 'active', nodes: [
    ...managed.map(([, conversationId]) => ({ nodeId: `node-${conversationId}`, status: 'launched',
      attemptId: `map-${conversationId}`, execution: { kind: 'native', conversationId } })),
    { nodeId: 'virtual', status: 'launched', attemptId: 'dispatch-virtual', execution: { kind: 'external', chatId: 'pi-leaf' } },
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
  const rootEdge = edge('根 conversation')
  expect(rootEdge).toHaveAttribute('data-phase', 'generating')
  expect(rootEdge).toHaveTextContent('生成中')
  expect(rootEdge.querySelector('.orchestrate-tree-flow')).not.toBeNull()
  const expected = [['子流程 2', 'tools', '工具中'], ['子流程 3', 'waiting', '等待中'],
    ['子流程 4', 'after-run', '运行后'], ['子流程 5', 'idle', '空闲'], ['子流程 6', 'failed', '失败']] as const
  for (const [name, phase, label] of expected) {
    const control = edge(`Map manager ${name}`)
    expect(control).toHaveAttribute('data-phase', phase)
    expect(control).toHaveTextContent(label)
    expect(control.querySelector('.orchestrate-tree-flow')).not.toBeNull()
  }
  // A virtual edge carries no conversation phase even when its node has a live status.
  const virtual = within(tree).getByRole('listitem', { name: '节点 virtual' })
  expect(virtual.querySelector('.orchestrate-tree-flow')).toBeNull()
  expect(virtual.querySelector('.orchestrate-tree-phase')).toBeNull()
  expect(within(virtual).queryByText(/生成中|工具中|等待中|运行后|空闲|失败/)).not.toBeInTheDocument()
})

it('keeps endpoint details free of Task metadata and never reads child Chat history', async () => {
  const requests: string[] = []
  const user = openApp(url => { requests.push(url); return undefined })
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
  await launch(user, 'Alpha')
  const rootCall = { callId: 'call-root', mapTitle: '根流程', conversationId: 1, status: 'active', nodes: [
    { nodeId: 'review', status: 'launched', attemptId: 'dispatch:1', execution: { kind: 'external', chatId: 'pi-leaf' },
      taskName: 'Secret Task', model: 'secret-model', thinking: 'high', zone: 'secret-zone' },
  ] }
  const historyReads = requests.filter(url => /\/history(\/|$)/.test(url))
  emitSnapshot(alpha, { working: false, tools: [{ conversationId: 1, entryId: 2, callId: 'delegation',
    name: 'chief_delegate', summary: 'Bot workflow · Map · 已接纳', status: 'done' }], workflow: { calls: [rootCall] } })
  expect(screen.getByText('Bot workflow · Map · 已接纳')).toBeVisible()
  expect(historyReads).toEqual([])
  const tree = screen.getByRole('region', { name: '会话树' })
  const branches = within(within(tree).getByRole('listitem', { name: '根 conversation' }))
    .getByRole('list', { name: '根流程 的分支' })
  const item = within(branches).getByRole('listitem', { name: '节点 review' })
  await user.click(within(item).getByRole('button', { name: '节点 review launched' }))
  const details = within(item).getByRole('group', { name: '节点 review 的详情' })
  for (const text of ['Task 名称', 'Secret Task', 'secret-model', 'secret-zone', 'model', 'thinking', 'zone', 'high']) {
    expect(details).not.toHaveTextContent(text)
  }
  expect(details).toHaveTextContent('chatId')
  expect(details).toHaveTextContent('pi-leaf')
  expect(requests.filter(url => /\/history(\/|$)/.test(url))).toEqual([])
})

it('shows the root conversation and an empty session tree for a Chat without Map calls', async () => {
  const user = openApp()
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
  await launch(user, 'Alpha')
  const tree = screen.getByRole('region', { name: '会话树' })
  expect(within(tree).getByText('根 conversation')).toBeVisible()
  expect(within(tree).getByText('Alpha')).toBeVisible()
  expect(within(tree).getByText('尚无 Map 分支。')).toBeVisible()
  emitSnapshot(alpha, { working: false, workflow: { calls: [] } })
  expect(within(tree).getByText('尚无 Map 分支。')).toBeVisible()
  expect(screen.getByRole('region', { name: '对话阅读区' })).toBeVisible()
})

it('keeps the run summary collapsed under the tree with undispatched nodes and statuses matching the tree', async () => {
  const user = openApp()
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
  await launch(user, 'Alpha')
  const rootCall = { callId: 'call-root', mapTitle: '根流程', conversationId: 1, status: 'active', nodes: [
    { nodeId: 'first', status: 'launched', attemptId: 'dispatch:2', execution: { kind: 'external', chatId: 'pi-first' } },
    { nodeId: 'nested', status: 'completed', attemptId: 'dispatch:4', execution: { kind: 'native', conversationId: 2 } },
    { nodeId: 'undispatched', status: 'pending' },
  ] }
  const childCall = { callId: 'dispatch:4', parentCallId: 'call-root', mapTitle: '子流程', conversationId: 2, status: 'active', nodes: [
    { nodeId: 'worker', status: 'completed', attemptId: 'dispatch:3', execution: { kind: 'external', chatId: 'pi-worker' } },
  ] }
  emitSnapshot(alpha, { working: false, workflow: { calls: [rootCall, childCall] } })
  const tree = screen.getByRole('region', { name: '会话树' })
  const rootRow = within(tree).getByText('根 conversation').parentElement!
  expect(rootRow).toHaveTextContent('执行中')
  expect(within(tree).getByText('first', { exact: true }).parentElement).toHaveTextContent('launched')
  expect(within(tree).getByText('子流程', { exact: true }).parentElement).toHaveTextContent('执行中')
  const summary = screen.getByText('运行概要 · 2')
  const details = summary.closest('details')
  expect(details).not.toBeNull()
  expect(details).not.toHaveAttribute('open')
  expect(within(tree).queryByText('undispatched')).not.toBeInTheDocument()
  await user.click(summary)
  expect(details).toHaveAttribute('open')
  expect(screen.getByText(/undispatched · pending/)).toBeVisible()
  const runSummary = within(details!)
  expect(runSummary.getByRole('heading', { name: '根流程 · 执行中' })).toBeVisible()
  expect(runSummary.getByText(/first · launched/)).toBeVisible()
  expect(runSummary.getByText(/nested · completed/)).toBeVisible()
  expect(details!.compareDocumentPosition(tree) & Node.DOCUMENT_POSITION_PRECEDING).toBeTruthy()
})

it('orchestrate:focus switches a Map conversation edge, keeps the root path and reads only the selected body', async () => {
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
      return Response.json({ chatId: 'alpha', runId: body.runId, conversationId: body.conversationId })
    }
    if (url.startsWith(base + '/history/alpha')) {
      historyCalls.push(url)
      const conversationId = new URL(url, 'http://owned').searchParams.get('conversationId')
      if (conversationId === '2') return Response.json({ ...alpha, zoneId: 'history-zone', transcriptConversationId: 2,
        messages: [{ entryId: 21, role: 'assistant', text: childReply }], working: false })
      return Response.json({ ...alpha, zoneId: 'history-zone', transcriptConversationId: 1,
        messages: [{ entryId: 11, role: 'assistant', text: rootReply }], working: false })
    }
  })
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
  await launch(user, 'Alpha')
  const rootCall = { callId: 'root-call', mapTitle: '根流程', conversationId: 1, status: 'active',
    nodes: [{ nodeId: 'child', status: 'launched', attemptId: 'child-call' }] }
  const childCall = { callId: 'child-call', parentCallId: 'root-call', mapTitle: '子流程', conversationId: 2, status: 'active', nodes: [] }
  emitSnapshot(alpha, { working: false, focusedConversationId: 1,
    messages: [{ entryId: 1, role: 'assistant', text: 'Root cached before focus' }],
    workflow: { calls: [rootCall, childCall] } })
  const tree = screen.getByRole('region', { name: '会话树' })
  const rootEdge = within(tree).getByRole('button', { name: '根 conversation' })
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
  expect(within(tree).getByText('根 conversation', { exact: true })).toBeVisible()
  expect(within(tree).getByText('根流程', { exact: true })).toBeVisible()
  expect(within(tree).getByRole('listitem', { name: '节点 child' })).toBeVisible()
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

it('orchestrate:focus keeps unfocused conversation phases updating without aborting the run', async () => {
  // P24: switching the focused watch changes only the body; the previous
  // conversation keeps running and keeps publishing its phase.
  const calls: { url: string; body: Record<string, unknown> }[] = []
  const user = openApp((url, init) => {
    if (url === base + '/alpha/focus') {
      const body = JSON.parse(String(init?.body)) as Record<string, unknown>
      calls.push({ url, body })
      return Response.json({ chatId: 'alpha', runId: body.runId, conversationId: body.conversationId })
    }
    if (url.startsWith(base + '/history/alpha')) return Response.json({ ...alpha, zoneId: 'history-zone',
      transcriptConversationId: 2, messages: [{ entryId: 21, role: 'assistant', text: 'child body' }], working: false })
  })
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
  await launch(user, 'Alpha')
  const rootCall = { callId: 'root-call', mapTitle: '根流程', conversationId: 1, status: 'active',
    nodes: [{ nodeId: 'child', status: 'launched', attemptId: 'child-call', execution: { kind: 'native', conversationId: 2 } }] }
  const childCall = { callId: 'child-call', parentCallId: 'root-call', mapTitle: '子流程', conversationId: 2, status: 'active', nodes: [] }
  emitSnapshot(alpha, { working: false, focusedConversationId: 1, messages: [{ entryId: 1, role: 'assistant', text: 'root body' }],
    phases: [{ conversationId: 1, phase: 'generating' as const }, { conversationId: 2, phase: 'waiting' as const }],
    workflow: { calls: [rootCall, childCall] } })
  const tree = screen.getByRole('region', { name: '会话树' })
  const rootEdge = within(tree).getByRole('button', { name: '根 conversation' })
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

it('orchestrate:focus is disabled while the Chat is unavailable and abort and release still target the run', async () => {
  // S1/P16/P20: focus requires a ready run, and selecting a child does not
  // redirect Chat-level abort or release away from the run instance.
  const calls: { url: string; body: Record<string, unknown> }[] = []
  let focused = 1
  const user = openApp((url, init) => {
    if (url === base + '/alpha/focus') {
      const body = JSON.parse(String(init?.body)) as Record<string, unknown>
      calls.push({ url, body })
      focused = body.conversationId as number
      return Response.json({ chatId: 'alpha', runId: body.runId, conversationId: body.conversationId })
    }
    if (url === base + '/alpha/abort' || url === base + '/alpha/release') {
      const body = JSON.parse(String(init?.body)) as Record<string, unknown>
      calls.push({ url, body })
      return Response.json({ chatId: 'alpha', runId: body.runId,
        outcome: url.endsWith('/abort') ? 'aborted' : 'released' })
    }
    if (url.startsWith(base + '/history/alpha')) return Response.json({ ...alpha, zoneId: 'history-zone',
      transcriptConversationId: focused, messages: [], working: false })
  })
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
  await launch(user, 'Alpha')
  const rootCall = { callId: 'root-call', mapTitle: '根流程', conversationId: 1, status: 'active',
    nodes: [{ nodeId: 'child', status: 'launched', attemptId: 'child-call' }] }
  const childCall = { callId: 'child-call', parentCallId: 'root-call', mapTitle: '子流程', conversationId: 2, status: 'active', nodes: [] }
  emitSnapshot(alpha, { working: false, focusedConversationId: 1, workflow: { calls: [rootCall, childCall] } })
  const tree = screen.getByRole('region', { name: '会话树' })
  const rootEdge = within(tree).getByRole('button', { name: '根 conversation' })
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
  await vi.waitFor(() => expect(screen.getByText('尚无打开的 orchestrate Chat。')).toBeVisible())
  expect(calls.map(call => [call.url, call.body])).toEqual([
    [base + '/alpha/focus', { runId: alpha.runId, conversationId: 2 }],
    [base + '/alpha/abort', { runId: alpha.runId }],
    [base + '/alpha/release', { runId: alpha.runId }],
  ])
})

it('orchestrate:focus pending disables the composer and repeated focus stays idempotent', async () => {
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
    if (url.startsWith(base + '/history/alpha')) return Response.json({ ...alpha, zoneId: 'history-zone',
      transcriptConversationId: 2, messages: [{ entryId: 21, role: 'assistant', text: 'Child body' }], working: false })
  })
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
  await launch(user, 'Alpha')
  const rootCall = { callId: 'root-call', mapTitle: '根流程', conversationId: 1, status: 'active',
    nodes: [{ nodeId: 'child', status: 'launched', attemptId: 'child-call' }] }
  const childCall = { callId: 'child-call', parentCallId: 'root-call', mapTitle: '子流程', conversationId: 2, status: 'active', nodes: [] }
  emitSnapshot(alpha, { working: false, focusedConversationId: 1,
    messages: [{ entryId: 1, role: 'assistant', text: 'Root body while focus is pending' }],
    workflow: { calls: [rootCall, childCall] } })
  const tree = screen.getByRole('region', { name: '会话树' })
  const rootEdge = within(tree).getByRole('button', { name: '根 conversation' })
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
  await act(async () => focusResponse.resolve(Response.json({ chatId: 'alpha', runId: alpha.runId, conversationId: 2 })))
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

it('orchestrate:failed focus keeps the previous conversation body and selection and shows the error', async () => {
  // S1/P23: a rejected switch is not optimistic. The old transcript, edge
  // selection and draft stay in place, the error is visible, and input resumes.
  const failure = '该 Chat 运行实例当前不可切换 conversation。'
  const user = openApp(url => {
    if (url === base + '/alpha/focus') return Response.json({ code: 'orchestrate-focus-unavailable', message: failure }, { status: 409 })
  })
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
  await launch(user, 'Alpha')
  const rootCall = { callId: 'root-call', mapTitle: '根流程', conversationId: 1, status: 'active',
    nodes: [{ nodeId: 'child', status: 'launched', attemptId: 'child-call' }] }
  const childCall = { callId: 'child-call', parentCallId: 'root-call', mapTitle: '子流程', conversationId: 2, status: 'active', nodes: [] }
  emitSnapshot(alpha, { working: false, focusedConversationId: 1,
    messages: [{ entryId: 1, role: 'assistant', text: 'Root body before the failed switch' }],
    workflow: { calls: [rootCall, childCall] } })
  const tree = screen.getByRole('region', { name: '会话树' })
  const rootEdge = within(tree).getByRole('button', { name: '根 conversation' })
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

it('orchestrate:tree updates keep the selected edge and late frames from the old focus stay out of the body', async () => {
  // S1/P22: live tree updates and a delayed snapshot of the previously focused
  // conversation neither reset the selection nor replace the new body.
  const focusCalls: Record<string, unknown>[] = []
  const historyCalls: string[] = []
  const user = openApp((url, init) => {
    if (url === base + '/alpha/focus') {
      const body = JSON.parse(String(init?.body)) as Record<string, unknown>
      focusCalls.push(body)
      return Response.json({ chatId: 'alpha', runId: body.runId, conversationId: body.conversationId })
    }
    if (url.startsWith(base + '/history/alpha')) {
      historyCalls.push(url)
      const conversationId = new URL(url, 'http://owned').searchParams.get('conversationId')
      if (conversationId === '2') return Response.json({ ...alpha, zoneId: 'history-zone', transcriptConversationId: 2,
        messages: [{ entryId: 21, role: 'assistant', text: 'Child body' }], working: false })
      return Response.json({ ...alpha, zoneId: 'history-zone', transcriptConversationId: 1,
        messages: [{ entryId: 11, role: 'assistant', text: 'Root body' }], working: false })
    }
  })
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
  await launch(user, 'Alpha')
  const rootCall = { callId: 'root-call', mapTitle: '根流程', conversationId: 1, status: 'active',
    nodes: [{ nodeId: 'child', status: 'launched', attemptId: 'child-call' }] }
  const childCall = { callId: 'child-call', parentCallId: 'root-call', mapTitle: '子流程', conversationId: 2, status: 'active', nodes: [] }
  emitSnapshot(alpha, { working: false, focusedConversationId: 1,
    messages: [{ entryId: 1, role: 'assistant', text: 'Root body' }], workflow: { calls: [rootCall, childCall] } })
  const tree = screen.getByRole('region', { name: '会话树' })
  const rootEdge = within(tree).getByRole('button', { name: '根 conversation' })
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

it('orchestrate:page refresh and SSE reconnect restore the focused conversation of a live run', async () => {
  // S1/P6: the runtime keeps focus. A new page restores it from the snapshot
  // instead of the root, and a reconnect reads the focused conversation again.
  const focusCalls: Record<string, unknown>[] = []
  let active = false
  let reconnected = false
  const historyCalls: string[] = []
  function handler(url: string, init?: RequestInit) {
    if (url === base && !init?.method) return Response.json({ chats: active ? [alpha] : [] })
    if (url === base + '/alpha/focus') {
      const body = JSON.parse(String(init?.body)) as Record<string, unknown>
      focusCalls.push(body)
      return Response.json({ chatId: 'alpha', runId: body.runId, conversationId: body.conversationId })
    }
    if (url.startsWith(base + '/history/alpha')) {
      historyCalls.push(url)
      const conversationId = new URL(url, 'http://owned').searchParams.get('conversationId')
      if (conversationId === '2') return Response.json({ ...alpha, zoneId: 'history-zone', transcriptConversationId: 2,
        messages: [{ entryId: reconnected ? 31 : 21, role: 'assistant', text: reconnected ? 'Child reconnect tail' : 'Child body' }],
        working: false })
      return Response.json({ ...alpha, zoneId: 'history-zone', transcriptConversationId: 1,
        messages: [{ entryId: 11, role: 'assistant', text: 'Root body only' }], working: false })
    }
  }
  const user = openApp(handler)
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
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
  const restored = openApp(handler)
  await restored.click(screen.getByRole('tab', { name: 'orchestrate' }))
  await screen.findByRole('tabpanel', { name: 'Alpha' })
  const source = chatSource(alpha)
  act(() => source.open())
  emitSnapshot(alpha, { working: false, focusedConversationId: 2,
    messages: [{ entryId: 21, role: 'assistant', text: 'Child body' }], workflow: calls })
  expect(await screen.findByText('Child body')).toBeVisible()
  const tree = screen.getByRole('region', { name: '会话树' })
  const rootEdge = within(tree).getByRole('button', { name: '根 conversation' })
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

it('keeps nested Maps active while managers are idle and only shows explicit finished calls as ended', async () => {
  const user = openApp()
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
  const tab = await launch(user, 'Alpha')
  const parent = { callId: 'map1', mapTitle: '父流程', conversationId: 2, status: 'active',
    nodes: [{ nodeId: 'child', status: 'waiting-child' }] }
  const child = { callId: 'map2', parentCallId: 'map1', mapTitle: '子流程', conversationId: 3, status: 'active',
    nodes: [{ nodeId: 'worker', status: 'launched' }] }
  emitSnapshot(alpha, { working: false, inputCompleted: 'manager-round', workflow: { calls: [parent, child] } })
  expect(tab).toHaveTextContent('流程未结束')
  await user.click(screen.getByText('运行概要 · 2'))
  expect(screen.getByRole('heading', { name: '子流程 · 执行中' })).toBeVisible()
  expect(screen.queryByText('人工批准')).not.toBeInTheDocument()
  expect(screen.queryByText('已收集')).not.toBeInTheDocument()
  emitSnapshot(alpha, { working: false, workflow: { calls: [parent, { ...child, status: 'finished',
    outputs: [{ id: 'result', path: 'C:\\owned\\result.txt' }],
    nodes: [{ nodeId: 'worker', status: 'completed', approved: 'manual', collected: true,
      latestReportBody: '已写入交付文件。', outputs: [{ id: 'draft', path: 'C:\\owned\\draft.txt' }] }] }] } })
  const childCall = within(screen.getByRole('region', { name: '子流程 map2' }))
  expect(childCall.getByRole('heading', { name: '子流程 · 已结束' })).toBeVisible()
  expect(childCall.getByText('人工批准', { exact: false })).toBeVisible()
  expect(childCall.getByText('已收集', { exact: false })).toBeVisible()
  expect(childCall.getByText('已写入交付文件。')).toBeVisible()
  expect(childCall.getByText('draft：C:\\owned\\draft.txt')).toBeVisible()
  expect(childCall.getByText('result：C:\\owned\\result.txt')).toBeVisible()
  expect(screen.getByRole('heading', { name: '父流程 · 执行中' })).toBeVisible()
  expect(tab).toHaveTextContent('流程未结束')
})

it('launches the selected pi-durable chief Task from the shared chief entry', async () => {
  let submitted: Record<string, unknown> | undefined
  const user = openApp((url, init) => {
    if (url === '/api/chief') return Response.json({ current: null })
    if (url === '/api/tasks') return Response.json({
      tasks: [{ id: 'durable-chief-bot', name: 'Durable chief', agent: 'pi-durable', taskType: 'chief', defaultZone: 'zone',
        chatName: '{task.name}', model: 'fixture/model', thinking: 'medium', skill: null, prompt: '' }],
      options: { agents: ['pi-durable'], models: ['fixture/model'], thinking: { 'pi-durable': { 'fixture/model': ['medium'] } }, skills: [] },
    })
    if (url === '/api/chats/preview') return Response.json({ chatNo: 'a7f3c2', name: 'Durable chief', zone: 'C:\\owned',
      taskId: 'durable-chief-bot', agent: 'pi-durable', chatNameRule: '{task.name}', taskName: 'Durable chief', zoneName: 'zone' })
    if (url === base && init?.method === 'POST') {
      submitted = JSON.parse(String(init.body))
      return Response.json(alpha, { status: 201 })
    }
  })
  await user.click(screen.getByRole('button', { name: 'chief bot' }))
  await screen.findByRole('option', { name: 'Durable chief（pi-durable）' })
  await user.selectOptions(screen.getByTestId('task'), 'durable-chief-bot')
  await user.selectOptions(screen.getByTestId('chat-zone'), 'zone')
  expect(await screen.findByText('Durable chief', { selector: 'output' })).toBeVisible()
  await user.click(screen.getByTestId('chat-create-submit'))
  expect(await screen.findByRole('tab', { name: 'Alpha', selected: true })).toBeVisible()
  expect(submitted).toMatchObject({ taskId: 'durable-chief-bot', purpose: 'chief', zoneId: 'zone' })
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
        { id: 'chief-bot', name: 'OMP chief', agent: 'omp', taskType: 'chief', chatName: '{task.name}', model: 'fixture/model', thinking: 'medium', skill: null, prompt: '' },
        { id: 'durable-chief-bot', name: 'Durable chief', agent: 'pi-durable', taskType: 'chief', chatName: '{task.name}', model: 'fixture/model', thinking: 'medium', skill: null, prompt: '' },
      ],
      options: { agents: ['omp', 'pi-durable'], models: ['fixture/model'],
        thinking: { omp: { 'fixture/model': ['medium'] }, 'pi-durable': { 'fixture/model': ['medium'] } }, skills: [] },
    })
  })
  await user.click(screen.getByRole('button', { name: 'chief bot' }))
  const tasks = await screen.findByTestId('task')
  await vi.waitFor(() => expect(within(tasks).getAllByRole('option').map(option => (option as HTMLOptionElement).value)).toEqual(['', 'durable-chief-bot']))
  await user.selectOptions(tasks, 'durable-chief-bot')
  expect(tasks).toHaveValue('durable-chief-bot')
  expect(screen.getByTestId('chat-agent')).toHaveValue('pi-durable')
  expect(within(screen.getByTestId('chat-agent')).getAllByRole('option').map(option => (option as HTMLOptionElement).value)).toEqual(['pi-durable'])
})

it('opens the current native chief from the shared button without creating another Chat', async () => {
  const calls: string[] = []
  const user = openApp((url) => {
    calls.push(url)
    if (url === '/api/chief') return Response.json({ current: { phase: 'registered', chatId: 'native-chief' } })
    if (url === '/api/chief/locate') return Response.json({ outcome: 'located', message: 'Opened native chief' })
  })
  await user.click(screen.getByRole('button', { name: 'chief bot' }))
  expect(await screen.findByText('Opened native chief')).toBeVisible()
  expect(calls.filter(url => url === '/api/chief/locate')).toHaveLength(1)
  expect(screen.queryByTestId('chat-create-submit')).not.toBeInTheDocument()
  expect(screen.queryByRole('tab', { name: 'Alpha' })).not.toBeInTheDocument()
})

it('opens the current chief in orchestrate instead of locating or creating an external agent', async () => {
  const calls: string[] = []
  const user = openApp((url) => {
    calls.push(url)
    if (url === '/api/chief') return Response.json({ current: { phase: 'registered', chatId: alpha.chatId,
      target: { kind: 'pi-durable', chatId: alpha.chatId } } })
    if (url === base) return Response.json({ chats: [alpha] })
  })
  await user.click(screen.getByRole('button', { name: 'chief bot' }))
  expect(await screen.findByRole('tab', { name: 'Alpha', selected: true })).toBeVisible()
  expect(screen.getByRole('tab', { name: 'orchestrate' })).toHaveAttribute('aria-selected', 'true')
  expect(calls).not.toContain('/api/chief/locate')
  expect(screen.queryByTestId('chat-create-submit')).not.toBeInTheDocument()
})

it('renders assistant Markdown safely while preserving literal user text and visible collapsed tool errors', async () => {
  const user = openApp()
  await user.click(screen.getByRole('tab', { name: 'orchestrate' }))
  await launch(user, 'Alpha')
  emitSnapshot(alpha, { working: false, messages: [
    { entryId: 1, role: 'user', text: '**Keep these markers**' },
    { entryId: 3, role: 'assistant', text: '# Findings\n\n**Read carefully**\n\n```ts\nconst answer = 42\n```\n\n<script>window.bad = true</script>\n\n[unsafe](javascript:alert(1))' },
  ], tools: [{ conversationId: 1, entryId: 2, callId: 'failed-read', name: 'read', path: 'missing.txt', offset: 4, status: 'done', isError: true }] })
  expect(screen.getByText('**Keep these markers**')).toBeVisible()
  expect(screen.getByRole('heading', { name: 'Findings', level: 3 })).toBeVisible()
  expect(screen.getByText('Read carefully').tagName).toBe('STRONG')
  expect(screen.getByText('const answer = 42').closest('pre')).not.toBeNull()
  const body = screen.getByRole('list', { name: '对话正文' })
  expect(body.querySelector('script')).toBeNull()
  expect(body.querySelector('a')?.getAttribute('href')).not.toContain('javascript:')
  const tool = screen.getByText('missing.txt').closest('li')!
  expect(within(tool).getByText('错误')).toBeVisible()
  expect(within(tool).getByText('offset=4')).not.toBeVisible()
  await user.click(tool.querySelector('summary')!)
  expect(within(tool).getByText('offset=4')).toBeVisible()
})
