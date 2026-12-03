import { act, render, screen, within } from '@testing-library/react'
import userEvent, { type UserEvent } from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import App from '../../src/app/App'
import { FakeSessionEventSource, resetFakeEventSources } from '../support/fakeSessionEventSource'

const base = '/api/chats/pi-durable'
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

it('pi-durable:abort_release keeps pending and failed operations on their run, then selects an adjacent tab after confirmed exit', async () => {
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
  await user.click(screen.getByRole('tab', { name: 'pi-durable' }))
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
  await act(() => finishRelease(Response.json({ code: 'durable-release-unconfirmed', message: '未确认 Alpha 进程树退出' }, { status: 502 })))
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
  expect(screen.getByText('尚无打开的 pi-durable Chat。')).toBeVisible()
  await user.click(screen.getByRole('tab', { name: '历史' }))
  expect(screen.getByRole('tab', { name: 'pi-durable' })).toHaveAttribute('aria-selected', 'true')
  expect(calls).toEqual([
    [base + '/alpha/abort', 'run-alpha'], [base + '/alpha/release', 'run-alpha'],
    [base + '/alpha/release', 'run-alpha'], [base + '/beta/release', 'run-beta'],
  ])
})

function emitSnapshot(chat: typeof alpha, update: object) {
  act(() => chatSource(chat).emit('snapshot', { ...chat, ...update }))
}

it('pi-durable:history_resume reads released history and focuses the right run without accepting old events or receipts', async () => {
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
      if (++resumes === 1) return Response.json({ code: 'durable-chat-occupied', message: '原存储仍被占用' }, { status: 409 })
      return Response.json(reopened, { status: resumes === 2 ? 201 : 200 })
    }
  })
  const tab = (name: string) => screen.getByRole('tab', { name })
  await user.click(tab('pi-durable'))
  const alphaTab = await launch(user, 'Alpha')
  await launch(user, 'Beta')
  await user.click(alphaTab)
  await user.click(screen.getByRole('button', { name: '释放会话' }))
  emitSnapshot(alpha, { status: 'released', working: false })
  expect(tab('Beta')).toHaveAttribute('aria-selected', 'true')
  await user.click(screen.getByRole('tab', { name: '历史' }))
  const section = within(await screen.findByRole('region', { name: 'pi-durable 历史' }))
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

it('pi-durable history searches names, zones and IDs without resuming, and keeps only the selected transcript open', async () => {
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
  await user.click(screen.getByRole('tab', { name: 'pi-durable' }))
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

it('pi-durable:tools updates the original row through all native states and restores history without duplicates', async () => {
  // S1 view fixture only (P28/P30), not evidence of tool execution. A view
  // appending snapshots, keying by state/callId alone, or translating native
  // statuses cannot preserve the original row through progress and replay.
  const user = openApp()
  await user.click(screen.getByRole('tab', { name: 'pi-durable' }))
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

it('pi-durable:tools shows only the approved single-line fields and does not treat done as success', async () => {
  // S1/P29/P31/P32: fixed examples distinguish preserving the pipeline
  // from program-only output, clipping from wrapping, and an absent result
  // from a successful one. Payload sentinels remain valid assistant text.
  const user = openApp()
  await user.click(screen.getByRole('tab', { name: 'pi-durable' }))
  await launch(user, 'Alpha')
  const transcript = within(screen.getByRole('list', { name: '对话正文' }))
  const tool = { conversationId: 1, entryId: 2, status: 'done', isError: false }
  const payload = ['private-write', 'private-old', 'private-new', 'private-result', 'private-stdout', 'private-stderr']
  const short = "printf 'a  b' |\r\n  sed 's/a/A/'\n\t| tee output.txt"
  const longPrefix = 'printf %s "' + 'x'.repeat(108)
  emitSnapshot(alpha, { working: false, tools: [
    { ...tool, callId: 'r', name: 'read', path: 'left/same.txt', offset: 2, limit: 1, result: payload[3] },
    { ...tool, callId: 'w', name: 'write', path: 'right/same.txt', content: payload[0] },
    { ...tool, callId: 'e', name: 'edit', path: 'edits/same.txt', edits: [{ oldText: payload[1], newText: payload[2] }] },
    { ...tool, callId: 'b1', name: 'bash', command: short, timeout: 3, isError: undefined, stdout: payload[4], stderr: payload[5] },
    { ...tool, callId: 'b2', name: 'bash', command: longPrefix + '" | tee discarded.txt' },
  ], messages: [{ entryId: 3, role: 'assistant', text: payload.join(' ') }] })
  const [read, write, edit, shell, clipped, answer] = transcript.getAllByRole('listitem')
  expect(within(read).getByText('left/same.txt', { exact: true })).toBeVisible()
  await user.click(read.querySelector('summary')!)
  await user.click(shell.querySelector('summary')!)
  expect(within(read).getByText('offset=2', { exact: true })).toBeVisible()
  expect(within(read).getByText('limit=1', { exact: true })).toBeVisible()
  expect(within(write).getByText('right/same.txt', { exact: true })).toBeVisible()
  expect(within(edit).getByText('edits/same.txt', { exact: true })).toBeVisible()
  expect(shell.querySelector('code')?.textContent).toBe("printf 'a  b' | sed 's/a/A/' | tee output.txt")
  expect(within(shell).getByText('timeout=3s', { exact: true })).toBeVisible()
  expect(within(shell).getByText('done', { exact: true })).toBeVisible()
  expect(within(shell).getByText('结果未确认', { exact: true })).toBeVisible()
  expect(clipped.querySelector('code')?.textContent).toBe(longPrefix + '…')
  expect(within(clipped).queryByText(/timeout|结果未确认|错误/)).not.toBeInTheDocument()
  for (const row of [read, write, edit, shell, clipped]) {
    for (const sentinel of payload) expect(row).not.toHaveTextContent(sentinel)
  }
  expect(answer).toHaveTextContent(payload.join(' '))
})

it('pi-durable:reconnect attaches an active run read-only and fills the SSE gap without stale tool state', async () => {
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
  await user.click(screen.getByRole('tab', { name: 'pi-durable' }))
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
  expect(panel.getAllByRole('listitem').map(row => row.textContent)).toEqual([
    expect.stringContaining(old.text), expect.stringContaining('owned.txt'),
    expect.stringContaining(gap.text), expect.stringContaining(latest.text),
  ])
  expect(writes).toEqual([])
})

it('pi-durable:reconnect retries an unknown submission only by explicit action and keeps independent inputs distinct', async () => {
  // S1/P42: simulate a server that processed the first POST but whose receipt
  // was lost. A second click must not send the original text under a new ID.
  const calls: { runId: string; requestId: string; text: string }[] = []
  const user = openApp((url, init) => {
    if (url !== base + '/alpha/input') return
    const input = JSON.parse(String(init?.body)) as typeof calls[number]
    calls.push(input)
    if (calls.length === 1) return Promise.reject(new TypeError('connection lost'))
    if (calls.length === 2) return Response.json({ code: 'durable-input-unconfirmed', message: '未确认输入是否提交；不自动重发。' }, { status: 502 })
    return Response.json({ ...input, chatId: 'alpha', submissionId: calls.length === 3 ? 8 : 9 }, { status: 202 })
  })
  await user.click(screen.getByRole('tab', { name: 'pi-durable' }))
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

it('pi-durable:viewport follows keyboard resize and pan, preserves zoom, and releases listeners outside the conversation', async () => {
  const viewport = Object.assign(new EventTarget(), { height: 844, offsetTop: 0, scale: 1 })
  vi.stubGlobal('visualViewport', viewport)
  const user = openApp()
  await user.click(screen.getByRole('tab', { name: 'pi-durable' }))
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

it('pi-durable:viewport remains usable without the visual viewport API', async () => {
  vi.stubGlobal('visualViewport', undefined)
  const user = openApp()
  await user.click(screen.getByRole('tab', { name: 'pi-durable' }))
  await launch(user, 'Alpha')
  await user.type(screen.getByRole('textbox', { name: '消息' }), 'Draft without viewport API')
  expect(screen.getByRole('textbox', { name: '消息' })).toHaveValue('Draft without viewport API')
  expect(screen.getByRole('button', { name: '发送' })).toBeEnabled()
})

afterEach(() => {
  vi.unstubAllGlobals()
  resetFakeEventSources()
})

it('pi-durable:interaction renders native user text and replaces the live partial with a single final answer', async () => {
  // S1/P14: a final-only UI or one appending snapshots would hide the literal
  // partial while generation is open or duplicate text at the final commit.
  const user = openApp()
  await user.click(screen.getByRole('tab', { name: 'pi-durable' }))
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

it('pi-durable:interaction keeps draft and delayed send feedback on their original Chat', async () => {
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
  await user.click(screen.getByRole('tab', { name: 'pi-durable' }))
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
  await act(() => finishAlpha(Response.json({ code: 'durable-run-not-ready', message: 'Alpha rejected this send' }, { status: 409 })))
  expect(screen.getByText('Alpha rejected this send')).not.toBeVisible()
  expect(draft()).toHaveValue('Beta fixed draft')
  await user.click(screen.getByRole('button', { name: '发送' }))
  expect(draft()).toHaveValue('')
  await user.click(alphaTab)
  expect(screen.getByRole('alert')).toHaveTextContent('Alpha rejected this send')
  expect(draft()).toHaveValue('Alpha fixed draft')
  expect(calls.map(({ url, runId, text }) => [url, runId, text])).toEqual([
    ['/api/chats/pi-durable/alpha/input', 'run-alpha', 'Alpha fixed draft'],
    ['/api/chats/pi-durable/beta/input', 'run-beta', 'Beta fixed draft'],
  ])
})

it('pi-durable:interaction surfaces progress, background success and background failure on the receiving tab', async () => {
  // S1/P11/P13/P18: the selected Chat differs at both settlements; a
  // snapshot carrying the wrong run must not change the tab or its transcript.
  const user = openApp()
  await user.click(screen.getByRole('tab', { name: 'pi-durable' }))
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

it('keeps Enter as a newline and sends the same draft with Ctrl or Meta Enter, but not during composition', async () => {
  const inputs: { text: string; requestId: string }[] = []
  const user = openApp((url, init) => {
    if (url !== base + '/alpha/input') return
    const input = JSON.parse(String(init?.body))
    inputs.push(input)
    return Response.json({ ...input, chatId: alpha.chatId, submissionId: inputs.length })
  })
  await user.click(screen.getByRole('tab', { name: 'pi-durable' }))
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

it('renders assistant Markdown safely while preserving literal user text and visible collapsed tool errors', async () => {
  const user = openApp()
  await user.click(screen.getByRole('tab', { name: 'pi-durable' }))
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
