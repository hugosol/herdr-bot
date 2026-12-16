import { act } from 'react'
import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import App from '../../src/app/App'
import { createSseSessionFeed } from '../../src/sessions/sseSessionFeed'
import { FakeSessionEventSource } from '../support/fakeSessionEventSource'

const chatId = 'chat-kept-across-forks'
const cwd = 'C:/private/project'
const now = 1_700_000_000_000
const page = {
  sessions: [{
    chatId, title: 'Independent Pi record', agentType: 'omp', root: { agentType: 'omp', sessionId: 'original-native' }, firstRecordedAt: now,
    records: [
      { sessionId: 'original-native', agentType: 'omp', displayName: 'Original version', firstRecordedAt: now },
      { sessionId: 'fork-native', agentType: 'omp', displayName: 'Edited version', firstRecordedAt: now + 1 },
      { sessionId: 'fork-native', agentType: 'pi', displayName: 'Independent Pi record', firstRecordedAt: now + 2 },
    ],
  }, {
    title: 'Ungrouped record', firstRecordedAt: now,
    records: [{ sessionId: 'ungrouped', agentType: 'pi', displayName: 'Ungrouped record', firstRecordedAt: now }],
  }],
  page: 1, pageSize: 50, total: 2, totalPages: 1,
}

function mockHistoryFetch(reply: (url: string, init?: RequestInit) => Promise<Response>) {
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    if (url === '/api/chats/orchestrate' && (init?.method ?? 'GET') === 'GET') return Response.json({ chats: [] })
    return reply(url, init)
  })
}

async function openHistory() {
  const user = userEvent.setup()
  await user.click(screen.getByRole('tab', { name: 'chat' }))
  await user.click(screen.getByRole('button', { name: '查看历史会话' }))
  return user
}

afterEach(() => vi.unstubAllGlobals())

it('refreshes the selected history page on names, membership and reconnect without losing drafts or Resume feedback', async () => {
  const source = new FakeSessionEventSource('/api/sessions/events')
  const current = { chatId, sessionId: 'fork-native', agentType: 'pi', displayName: 'Independent Pi record', cwd, online: true }
  const shutdown = { phase: 'none', serverTime: now, monitoredChatIds: [] }
  const reads: string[] = []
  const stale = Promise.withResolvers<Response>()
  function history(displayName: string) {
    return Response.json({ ...page, page: 2, totalPages: 2, sessions: [{
      ...page.sessions[0], title: displayName,
      records: [page.sessions[0].records[0], { ...page.sessions[0].records[2], displayName }],
    }] })
  }
  const responses = [history('Independent Pi record'), stale.promise, history('fork-native'), Response.error(), history('Reconnected name')]
  mockHistoryFetch(async url => {
    if (url === '/api/chats/resume') return Response.json({ outcome: 'restored', message: '已恢复会话。' })
    if (url === '/api/chats/history?page=1') return Response.json({ ...page, totalPages: 2 })
    reads.push(url)
    const response = responses.shift()
    if (!response) throw new Error(`Unexpected request ${url}`)
    return response
  })
  render(<App sessionFeed={createSseSessionFeed({ eventSourceFactory: () => source })} />)
  act(() => source.emit('snapshot', { sessions: [current], shutdown }))
  const user = await openHistory()
  const nav = await screen.findByRole('navigation', { name: '历史分页（顶部）' })
  await user.click(within(nav).getByRole('button', { name: '下一页' }))
  const [original] = await screen.findAllByRole('listitem')
  await user.click(within(original).getByRole('button', { name: 'Resume' }))
  expect(await within(original).findByRole('status')).toHaveTextContent('已恢复会话。')
  await user.click(screen.getByRole('button', { name: '新增备忘' }))
  await user.type(screen.getByRole('textbox'), '保留草稿')
  const search = screen.getByRole('searchbox')
  await user.type(search, 'ORIGINAL VERSION')
  expect(screen.getByRole('cell', { name: 'Independent Pi record' })).toBeVisible()
  act(() => source.emit('upsert', { session: { ...current, online: false, state: 'idle', roundSequence: 3 } }))
  expect(screen.getByText(/已离线，但登记仍保留/)).toBeVisible()
  expect(reads).toEqual(['/api/chats/history?page=2'])
  act(() => source.emit('upsert', { session: { ...current, displayName: 'Delayed' } }))
  expect(reads).toHaveLength(2)
  const cleared = { ...current, displayName: 'fork-native', sessionName: null }
  act(() => source.emit('upsert', { session: cleared }))
  expect(await screen.findByRole('cell', { name: 'fork-native' })).toBeVisible()
  await act(async () => { stale.resolve(history('Delayed')) })
  expect(screen.getByRole('cell', { name: 'fork-native' })).toBeVisible()
  act(() => source.emit('remove', current))
  expect(await screen.findByRole('alert')).toHaveTextContent('刷新历史会话失败')
  expect(screen.getByRole('textbox')).toHaveValue('保留草稿')
  act(() => source.fail())
  act(() => source.open())
  expect(reads).toHaveLength(4)
  act(() => source.emit('snapshot', { sessions: [], shutdown }))
  expect(await screen.findByRole('cell', { name: 'Reconnected name' })).toBeVisible()
  expect(screen.queryByRole('alert')).not.toBeInTheDocument()
  expect(screen.getByRole('searchbox')).toHaveValue('ORIGINAL VERSION')
  expect(screen.getByLabelText('Reconnected name的备忘')).toHaveValue('保留草稿')
  expect(screen.getByText('已恢复会话。')).toBeVisible()
  expect(reads).toEqual(Array(5).fill('/api/chats/history?page=2'))
})

it('keeps memo drafts through a page filter and clears that filter on navigation', async () => {
  const reads: string[] = []
  mockHistoryFetch(async (url: string) => {
    reads.push(url)
    const second = url === '/api/chats/history?page=2'
    const sessions = second ? [{ ...page.sessions[0], chatId: 'other', title: 'Another Chat', records: [] }] : page.sessions
    return Response.json({ ...page, sessions, page: second ? 2 : 1, pageSize: 2, total: 3, totalPages: 2 })
  })
  render(<App />)
  const user = await openHistory()
  await user.click(await screen.findByRole('button', { name: '新增备忘' }))
  await user.type(screen.getByLabelText('Independent Pi record的备忘'), '保留草稿')
  const filter = screen.getByRole('searchbox', { name: '筛选本页' })
  await user.type(filter, 'ungrouped')
  expect(screen.queryByRole('cell', { name: 'Independent Pi record' })).toBeNull()
  expect(screen.getByRole('cell', { name: 'Ungrouped record' })).toBeVisible()
  await user.click(screen.getByRole('button', { name: '清空搜索' }))
  expect(filter).toHaveFocus()
  expect(screen.getByLabelText('Independent Pi record的备忘')).toHaveValue('保留草稿')
  await user.type(filter, ' FORK-NATIVE ')
  expect(screen.getByRole('cell', { name: 'Independent Pi record' })).toBeVisible()
  expect(screen.queryByRole('cell', { name: 'Ungrouped record' })).toBeNull()
  const bottom = screen.getByRole('navigation', { name: '历史分页（底部）' })
  expect(bottom).toHaveTextContent('第 1 / 2 页 · 共 3 条')
  await user.click(within(bottom).getByRole('button', { name: '下一页' }))
  expect(await screen.findByRole('cell', { name: 'Another Chat' })).toBeVisible()
  expect(screen.getByRole('region', { name: '历史会话' })).toHaveFocus()
  await user.tab()
  const lastFilter = screen.getByRole('searchbox', { name: '筛选本页' })
  expect(lastFilter).toHaveFocus()
  expect(lastFilter).toHaveValue('')
  await user.type(lastFilter, 'original')
  expect(screen.getByText('本页没有匹配的历史。请更换关键词或翻页。')).toBeVisible()
  expect(screen.queryByRole('table', { name: '历史会话目录' })).toBeNull()
  expect(screen.getByRole('navigation', { name: '历史分页（顶部）' })).toHaveTextContent('第 2 / 2 页 · 共 3 条')
  await user.click(screen.getByRole('button', { name: '清空搜索' }))
  expect(lastFilter).toHaveFocus()
  expect(screen.getByRole('cell', { name: 'Another Chat' })).toBeVisible()
  expect(reads.filter(url => url.startsWith('/api/chats/history'))).toEqual(['/api/chats/history?page=1', '/api/chats/history?page=2'])
})

// Page + HTTP seam (P12/P14): the catalog supplies independent records, not
// a group-wide default. A sibling's facts must not appear on a record without them.
it('AH19 keeps distinguishing record facts visible and collapses independent configuration by default', async () => {
  const group = {
    ...page.sessions[0],
    title: 'Edited version', originalWorkspaceId: 'root-workspace-id', originalWorkspaceName: 'Shared workspace', memo: 'Review both versions',
    records: [
      {
        ...page.sessions[0].records[0], cwd: 'C:/root', sessionFile: 'C:/history/root.jsonl', sourceTaskId: 'task-root',
        originalWorkspaceId: 'root-workspace-id', originalWorkspaceName: 'Shared workspace',
        launchOptions: { agent: 'omp', suite: 'suite-root', trigger: { model: 'root-model', thinking: 'high', skill: 'root-skill' } },
      },
      {
        ...page.sessions[0].records[1], firstRecordedAt: now + 3_600_000,
        cwd: 'C:/fork', sessionFile: 'C:/history/fork.jsonl', sourceTaskId: 'task-fork',
        originalWorkspaceId: 'fork-workspace-id',
        launchOptions: { agent: 'omp', trigger: { model: 'fork-model' } },
      },
      { ...page.sessions[0].records[2], cwd: 'C:/independent', originalWorkspaceName: 'Named without ID' },
    ],
  }
  const catalog = { ...page, total: 4, sessions: [group, page.sessions[1], {
    chatId: 'other-chat', title: 'Other Chat record', firstRecordedAt: now, records: [{ sessionId: 'other', agentType: 'pi', displayName: 'Other Chat record', firstRecordedAt: now }],
  }, {
    title: 'Second ungrouped record', firstRecordedAt: now, records: [{ sessionId: 'second-ungrouped', agentType: 'omp', displayName: 'Second ungrouped record', firstRecordedAt: now }],
  }] }
  mockHistoryFetch(async (url: string) => {
    if (url === '/api/chats/history?page=1') return Response.json(catalog)
    throw new Error(`Unexpected request ${url}`)
  })
  const source = new FakeSessionEventSource('/api/sessions/events')
  render(<App sessionFeed={createSseSessionFeed({ eventSourceFactory: () => source })} />)
  const user = await openHistory()
  const table = await screen.findByRole('table', { name: '历史会话目录' })
  const rows = within(table).getAllByRole('row').slice(1).map(row => within(row))
  expect(rows).toHaveLength(4)
  expect(within(table).queryByRole('columnheader', { name: 'Workspace' })).not.toBeInTheDocument()
  expect(rows[0].getByText('Review both versions')).toBeVisible()
  const [originalItem, editedItem, independentItem] = rows[0].getAllByRole('listitem')
  const [original, edited, independent] = [originalItem, editedItem, independentItem].map(item => within(item))
  expect(original.getByText('Original version')).toBeVisible()
  expect(original.getByText(/^omp ·$/)).toBeVisible()
  expect(original.getByText('C:/root')).toBeVisible()
  const originalTime = originalItem.querySelector('time')
  const editedTime = editedItem.querySelector('time')
  expect(originalTime).toBeVisible()
  expect(editedTime).toBeVisible()
  expect(originalTime).toHaveAttribute('datetime', '2023-11-14T22:13:20.000Z')
  expect(editedTime).toHaveAttribute('datetime', '2023-11-14T23:13:20.000Z')
  expect(editedTime?.textContent).not.toBe(originalTime?.textContent)
  expect(edited.getByText('Edited version')).toBeVisible()
  expect(edited.getByText('C:/fork')).toBeVisible()
  expect(independent.getByText('Independent Pi record')).toBeVisible()
  expect(independent.getByText(/^pi ·$/)).toBeVisible()
  expect(independent.getByText('C:/independent')).toBeVisible()

  const rootDetails = ['original-native', 'C:/history/root.jsonl', 'task-root', 'suite-root', 'root-model', 'high', 'root-skill']
  for (const text of rootDetails) expect(original.getByText(text)).not.toBeVisible()
  expect(edited.getByText('fork-model')).not.toBeVisible()
  expect(original.getByRole('button', { name: 'Resume' })).toBeEnabled()
  await user.click(original.getByText('会话详情'))
  for (const text of rootDetails) expect(original.getByText(text)).toBeVisible()
  expect(edited.getByText('fork-model')).not.toBeVisible()
  await user.click(edited.getByText('会话详情'))
  for (const text of ['fork-native', 'C:/history/fork.jsonl', 'task-fork', 'fork-model']) expect(edited.getByText(text)).toBeVisible()
  await user.click(independent.getByText('会话详情'))
  expect(independent.getByText('未记录可靠发起选项')).toBeVisible()
  expect(independent.queryByText('Named without ID')).not.toBeInTheDocument()
  expect(independent.queryByText('task-root')).not.toBeInTheDocument()
  expect(table).not.toHaveTextContent(/root-workspace-id|fork-workspace-id/)
  expect(within(rows[1].getByRole('listitem')).getByText('Ungrouped record')).toBeVisible()
  expect(within(rows[2].getByRole('listitem')).getByText('Other Chat record')).toBeVisible()
  expect(within(rows[3].getByRole('listitem')).getByText('Second ungrouped record')).toBeVisible()
  expect(rows[1].queryByRole('button', { name: '新增备忘' })).not.toBeInTheDocument()
  expect(rows[2].getByRole('button', { name: '新增备忘' })).toBeVisible()
  expect(rows[3].queryByRole('button', { name: '新增备忘' })).not.toBeInTheDocument()
})

it('shows normal Chat metadata without assigning it to branch actions', async () => {
  const catalog = { ...page, sessions: [{
    chatId, firstRecordedAt: now,
    title: 'Native right', agentType: 'omp', originalWorkspaceId: 'original-workspace',
    sourceTaskId: 'group-task-not-a-branch', launchOptions: { agent: 'omp', trigger: { model: 'group-model' } },
    records: [
      { sessionId: 'left', agentType: 'omp', displayName: 'Native left', firstRecordedAt: now },
      { sessionId: 'right', agentType: 'pi', displayName: 'Native right', firstRecordedAt: now + 1 },
    ],
  }] }
  const resumeRequests: unknown[] = []
  mockHistoryFetch(async (url: string, init?: RequestInit) => {
    if (url === '/api/chats/history?page=1') return Response.json(catalog)
    if (url === '/api/chats/resume') {
      const selected = JSON.parse(String(init?.body))
      resumeRequests.push(selected)
      if (selected.sessionId === 'left') throw new TypeError('network error')
      return Response.json({ outcome: 'restored', message: '已恢复会话。' })
    }
    throw new Error(`Unexpected request ${url}`)
  })
  const source = new FakeSessionEventSource('/api/sessions/events')
  render(<App sessionFeed={createSseSessionFeed({ eventSourceFactory: () => source })} />)
  const user = await openHistory()
  const table = await screen.findByRole('table', { name: '历史会话目录' })
  const row = within(table).getAllByRole('row')[1]
  expect(row.querySelector('[data-label="名称"]')).toHaveTextContent(/^Native right$/)
  expect(row.querySelector('[data-label="agent 类型"]')).toHaveTextContent('omp')
  expect(row).not.toHaveTextContent('original-workspace')
  const branches = within(row).getAllByRole('listitem').map(item => within(item))
  for (const branch of branches) {
    await user.click(branch.getByText('会话详情'))
    expect(branch.getByText('未记录可靠发起选项')).toBeVisible()
    expect(branch.queryByText('group-task-not-a-branch')).not.toBeInTheDocument()
    expect(branch.queryByText('group-model')).not.toBeInTheDocument()
  }
  await user.click(branches[1].getByRole('button', { name: 'Resume' }))
  expect(await branches[1].findByRole('status')).toHaveTextContent(/^已恢复会话。$/)
  await user.click(branches[0].getByRole('button', { name: 'Resume' }))
  expect(await branches[0].findByRole('alert')).toHaveTextContent(/^无法获取恢复结果，请先检查 Herdr，避免重复启动。$/)
  expect(resumeRequests).toEqual([{ chatId, sessionId: 'right', agentType: 'pi' }, { chatId, sessionId: 'left', agentType: 'omp' }])
})

it('shows the rootless Chat agent independently of its record and displays ungrouped native facts', async () => {
  const catalog = { ...page, sessions: [{
    chatId, title: 'Sole native title', agentType: 'omp', originalWorkspaceName: 'Group workspace', firstRecordedAt: now,
    records: [{ sessionId: 'only', agentType: 'pi', displayName: 'Sole native title', originalWorkspaceName: 'Sole workspace', firstRecordedAt: now }],
  }, page.sessions[1]] }
  mockHistoryFetch(async (url: string) => {
    if (url === '/api/chats/history?page=1') return Response.json(catalog)
    throw new Error(`Unexpected request ${url}`)
  })
  const source = new FakeSessionEventSource('/api/sessions/events')
  render(<App sessionFeed={createSseSessionFeed({ eventSourceFactory: () => source })} />)
  const user = await openHistory()
  const table = await screen.findByRole('table', { name: '历史会话目录' })
  const rows = within(table).getAllByRole('row').slice(1)
  expect(rows[0].querySelector('[data-label="名称"]')).toHaveTextContent('Sole native title')
  expect(rows[0].querySelector('[data-label="agent 类型"]')).toHaveTextContent('omp')
  const member = within(within(rows[0]).getByRole('listitem'))
  expect(member.getByText('Sole native title')).toBeVisible()
  await user.click(member.getByText('会话详情'))
  expect(member.queryByText('Sole workspace')).not.toBeInTheDocument()
  expect(rows[1].querySelector('[data-label="名称"]')).toHaveTextContent('Ungrouped record')
  expect(rows[1].querySelector('[data-label="agent 类型"]')).toHaveTextContent('pi')
  expect(within(rows[1]).getByRole('button', { name: 'Resume' })).toBeDisabled()
  expect(within(rows[1]).getByText('尚未确定 Chat 分组。')).toBeVisible()
})

// AH20 P15: a failed directory decision belongs to the selected native record,
// not its identically named Pi sibling. The user must not supply a replacement.
it.each(['未配置全局缺省恢复目录', '全局缺省恢复目录不可用'])('AH20 shows %s without a directory picker', async reason => {
  const requests: unknown[] = []
  mockHistoryFetch(async (url, init) => {
    if (url === '/api/chats/history?page=1') return Response.json(page)
    if (url !== '/api/chats/resume') throw new Error(`Unexpected request ${url}`)
    requests.push(JSON.parse(String(init?.body)))
    return Response.json({ outcome: 'failed', stage: 'cwd', code: 'resume-directory-unavailable',
      message: `恢复失败，无法确定可用的工作目录。${reason}。`, agentStartOutcome: 'not_started' }, { status: 502 })
  })
  render(<App />)
  const user = await openHistory()
  const [, omp, pi] = (await screen.findAllByRole('listitem')).map(item => within(item))
  await user.click(omp.getByRole('button', { name: 'Resume' }))
  expect(await omp.findByRole('alert')).toHaveTextContent(reason)
  expect(pi.queryByRole('alert')).not.toBeInTheDocument()
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  expect(requests).toEqual([{ chatId, sessionId: 'fork-native', agentType: 'omp' }])
})

it('allows ordinary sibling Resume while retaining same-native exclusion across online and offline states', async () => {
  mockHistoryFetch(async (url: string) => {
    if (url === '/api/chats/history?page=1') return Response.json(page)
    throw new Error(`Unexpected request ${url}`)
  })
  const source = new FakeSessionEventSource('/api/sessions/events')
  render(<App sessionFeed={createSseSessionFeed({ eventSourceFactory: () => source })} />)
  const current = { chatId, sessionId: 'fork-native', displayName: 'Edited version', agentType: 'omp', business: false, cwd, online: true }
  act(() => source.emit('snapshot', { sessions: [current], shutdown: { phase: 'none', serverTime: now, monitoredChatIds: [] } }))
  await openHistory()
  const [original, edited, pi] = (await screen.findAllByRole('listitem')).map(item => within(item))
  expect(original.getByRole('button', { name: 'Resume' })).toBeEnabled()
  expect(edited.getByRole('button', { name: 'Resume' })).toBeDisabled()
  expect(pi.getByRole('button', { name: 'Resume' })).toBeEnabled()
  act(() => source.emit('upsert', { session: { ...current, online: false } }))
  expect(edited.getByRole('button', { name: 'Resume' })).toBeDisabled()
  expect(original.getByRole('button', { name: 'Resume' })).toBeEnabled()
  act(() => source.emit('remove', { chatId, sessionId: current.sessionId, agentType: current.agentType }))
  act(() => source.emit('upsert', { session: { ...current, sessionId: 'business-sibling', business: true } }))
  expect(original.getByRole('button', { name: 'Resume' })).toBeEnabled()
  expect(edited.getByRole('button', { name: 'Resume' })).toBeEnabled()
  expect(pi.getByRole('button', { name: 'Resume' })).toBeEnabled()
})

// P39/S1: a failed focus follows confirmed admission. An error on one
// native record must not turn a sibling into the resumed session.
it('AH34 Resume 定位失败只在所选记录提示已接入，不阻止相邻记录恢复', async () => {
  mockHistoryFetch(async (url: string) => {
    if (url === '/api/chats/history?page=1') return Response.json(page)
    if (url === '/api/chats/resume') return Response.json({
      outcome: 'failed', stage: 'focus', agentStartOutcome: 'started',
      message: '会话已恢复，但无法定位到对应终端。请在 Herdr 中查看。',
    }, { status: 502 })
    throw new Error(`Unexpected request ${url}`)
  })
  render(<App />)
  const user = await openHistory()
  const [other, selected] = (await screen.findAllByRole('listitem')).map(item => within(item))
  await user.click(selected.getByRole('button', { name: 'Resume' }))
  expect(await selected.findByRole('alert')).toHaveTextContent('会话已恢复，但无法定位')
  expect(selected.getByText(/Chat 已接入；恢复不重发初始指示/)).toBeVisible()
  expect(other.queryByRole('alert')).not.toBeInTheDocument()
  expect(other.getByRole('button', { name: 'Resume' })).toBeEnabled()
})

// AH21 / P38 S1: an admission timeout must not hide the confirmed launch
// behind the generic unconfirmed message, or invent a live session.
it('AH21 AH33 Resume 接入超时仍可检查终端和历史，不重放初始指示', async () => {
  mockHistoryFetch(async (url: string) => {
    if (url === '/api/chats/history?page=1') return Response.json(page)
    if (url === '/api/chats/resume') return Response.json({
      outcome: 'unconfirmed', stage: 'confirm', agentStartOutcome: 'started', admissionTimedOut: true,
      message: '恢复结果未确认，请先检查终端，避免重复启动。',
    }, { status: 502 })
    throw new Error(`Unexpected request ${url}`)
  })
  render(<App />)
  const user = await openHistory()
  const [record] = await screen.findAllByRole('listitem')
  await user.click(within(record).getByRole('button', { name: 'Resume' }))
  expect(await within(record).findByRole('alert')).toHaveTextContent('避免重复启动')
  expect(record).toHaveTextContent('agent 已启动；Chat 接入超时；恢复不重发初始指示')
  expect(within(record).getByRole('button', { name: 'Retro' })).toBeEnabled()
  expect(screen.queryByTestId('session-card')).not.toBeInTheDocument()
})

it('AH31 offers actions per record, blocks Resume during retained registration and sends only the selected record afterward', async () => {
  const resumeRequests: unknown[] = []
  mockHistoryFetch(async (url: string, init?: RequestInit) => {
    if (url === '/api/chats/history?page=1') return Response.json({ ...page, sessions: [page.sessions[0], page.sessions[1]] })
    if (url === '/api/chats/resume') {
      resumeRequests.push(JSON.parse(String(init?.body)))
      return Response.json({
        outcome: 'unconfirmed', message: '恢复结果未确认，请先检查 Herdr，避免重复启动。',
        target: { workspaceId: 'workspace-5', tabId: 'tab-6', paneId: 'pane-7' }, agentName: 'startup-name',
      })
    }
    throw new Error(`Unexpected request ${url}`)
  })
  const source = new FakeSessionEventSource('/api/sessions/events')
  const feed = createSseSessionFeed({ eventSourceFactory: () => source })
  const current = { chatId, sessionId: 'fork-native', displayName: 'Edited version', agentType: 'omp', cwd, online: true }
  render(<App sessionFeed={feed} />)
  act(() => source.emit('snapshot', { sessions: [current], shutdown: { phase: 'none', serverTime: now, monitoredChatIds: [] } }))
  const user = await openHistory()
  const records = await screen.findAllByRole('listitem')
  expect(records).toHaveLength(4)
  const [original, edited, pi, ungrouped] = records.map(record => within(record))
  expect(edited.getByText('Edited version')).toBeVisible()
  expect(pi.getByText('Independent Pi record')).toBeVisible()
  expect(edited.getByRole('button', { name: 'Retro' })).toBeEnabled()
  expect(ungrouped.getByText('Ungrouped record')).toBeVisible()
  expect(ungrouped.getByRole('button', { name: 'Resume' })).toBeDisabled()
  expect(ungrouped.getByRole('button', { name: 'Retro' })).toBeDisabled()
  expect(original.getByRole('button', { name: 'Resume' })).toBeEnabled()
  expect(edited.getByText('此原生会话已在线接入，不能 Resume。')).toBeVisible()
  expect(pi.getByRole('button', { name: 'Resume' })).toBeEnabled()

  act(() => source.emit('upsert', { session: { ...current, online: false } }))
  expect(edited.getByText('此原生会话已离线，但登记仍保留，暂不能 Resume。')).toBeVisible()
  expect(edited.getByRole('button', { name: 'Resume' })).toBeDisabled()
  expect(resumeRequests).toEqual([])
  act(() => source.emit('remove', { chatId, sessionId: 'fork-native', agentType: 'omp' }))
  await user.click(edited.getByRole('button', { name: 'Resume' }))
  const feedback = await edited.findByRole('alert')
  expect(feedback).toBeVisible()
  expect(feedback).toHaveTextContent(/^恢复结果未确认，请先检查 Herdr，避免重复启动。$/)
  expect(records[1]).not.toHaveTextContent(/workspace-5|tab-6|pane-7|startup-name|agent 启动名称/)
  expect(original.queryByRole('alert')).not.toBeInTheDocument()
  expect(resumeRequests).toEqual([{ chatId, sessionId: 'fork-native', agentType: 'omp' }])
})
