import { act } from 'react'
import { fireEvent, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import App from '../../src/app/App'
import { createSseSessionFeed } from '../../src/sessions/sseSessionFeed'
import { FakeSessionEventSource } from '../support/fakeSessionEventSource'

const agentId = 'agent-kept-across-forks'
const cwd = 'C:/private/project'
const now = 1_700_000_000_000
const page = {
  sessions: [{
    agentId, title: 'Independent Pi record', harness: 'omp', root: { harness: 'omp', sessionId: 'original-native' }, firstRecordedAt: now,
    records: [
      { sessionId: 'original-native', harness: 'omp', displayName: 'Original version', firstRecordedAt: now },
      { sessionId: 'fork-native', harness: 'omp', displayName: 'Edited version', firstRecordedAt: now + 1 },
      { sessionId: 'fork-native', harness: 'pi', displayName: 'Independent Pi record', firstRecordedAt: now + 2 },
    ],
  }, {
    title: 'Ungrouped record', harness: 'pi', firstRecordedAt: now,
    records: [{ sessionId: 'ungrouped', harness: 'pi', displayName: 'Ungrouped record', firstRecordedAt: now }],
  }],
  page: 1, pageSize: 50, total: 2, totalPages: 1,
}

function mockHistoryFetch(reply: (url: string, init?: RequestInit) => Promise<Response>) {
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    if (url === '/api/agents/orchestrate' && (init?.method ?? 'GET') === 'GET') return Response.json({ agents: [] })
    return reply(url, init)
  })
}

async function openHistory() {
  const user = userEvent.setup()
  await user.click(screen.getByRole('tab', { name: 'agent' }))
  await user.click(screen.getByRole('button', { name: '查看 Agent 历史' }))
  return user
}

async function advanceSearch(ms = 300) {
  await act(async () => { await vi.advanceTimersByTimeAsync(ms) })
}

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

it('refreshes the selected history page on names, membership and reconnect without losing drafts or Resume feedback', async () => {
  const source = new FakeSessionEventSource('/api/sessions/events')
  const current = { agentId, sessionId: 'fork-native', harness: 'pi', displayName: 'Independent Pi record', cwd, online: true }
  const shutdown = { phase: 'none', serverTime: now, monitoredAgentIds: [] }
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
    if (url === '/api/agents/resume') return Response.json({ outcome: 'restored', message: '已恢复会话。' })
    if (url === '/api/agents/history?page=1') return Response.json(page)
    if (url === '/api/agents/history?page=1&q=ORIGINAL+VERSION') return Response.json({ ...page, total: 51, totalPages: 2 })
    reads.push(url)
    const response = responses.shift()
    if (!response) throw new Error(`Unexpected request ${url}`)
    return response
  })
  render(<App sessionFeed={createSseSessionFeed({ eventSourceFactory: () => source })} />)
  act(() => source.emit('snapshot', { sessions: [current], shutdown }))
  const user = await openHistory()
  const search = await screen.findByRole('searchbox', { name: '搜索历史' })
  fireEvent.change(search, { target: { value: 'ORIGINAL VERSION' } })
  const nav = await screen.findByRole('navigation', { name: '历史分页（底部）' })
  await user.click(within(nav).getByRole('button', { name: '下一页' }))
  const [original] = await screen.findAllByRole('listitem')
  await user.click(within(original).getByRole('button', { name: 'Resume' }))
  expect(await within(original).findByRole('status')).toHaveTextContent('已恢复会话。')
  await user.click(screen.getByRole('button', { name: '新增备忘' }))
  await user.type(screen.getByRole('textbox'), '保留草稿')
  expect(screen.getByRole('cell', { name: 'Independent Pi record' })).toBeVisible()
  act(() => source.emit('upsert', { session: { ...current, online: false, state: 'idle', roundSequence: 3 } }))
  expect(screen.getByText(/已离线，但登记仍保留/)).toBeVisible()
  expect(reads).toEqual(['/api/agents/history?page=2&q=ORIGINAL+VERSION'])
  act(() => source.emit('upsert', { session: { ...current, displayName: 'Delayed' } }))
  expect(reads).toHaveLength(2)
  const cleared = { ...current, displayName: 'fork-native', sessionName: null }
  act(() => source.emit('upsert', { session: cleared }))
  expect(await screen.findByRole('cell', { name: 'fork-native' })).toBeVisible()
  await act(async () => { stale.resolve(history('Delayed')) })
  expect(screen.getByRole('cell', { name: 'fork-native' })).toBeVisible()
  act(() => source.emit('remove', current))
  expect(await screen.findByRole('alert')).toHaveTextContent('刷新 Agent 历史失败')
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
  expect(reads).toEqual(Array(5).fill('/api/agents/history?page=2&q=ORIGINAL+VERSION'))
})

it('keeps the effective keyword across pages, drops drafts only on navigation and resets to page one on change or clear', async () => {
  const reads: string[] = []
  mockHistoryFetch(async url => {
    reads.push(url)
    if (url === '/api/agents/history?page=1') return Response.json(page)
    if (url === '/api/agents/history?page=1&q=original') return Response.json({ ...page, sessions: [page.sessions[0]], total: 51, totalPages: 2 })
    if (url === '/api/agents/history?page=2&q=original') return Response.json({ ...page, page: 2, total: 51, totalPages: 2,
      sessions: [{ ...page.sessions[0], agentId: 'other', title: 'Another Agent', memo: 'Original memo', records: [] }] })
    if (url === '/api/agents/history?page=1&q=fork-native') return Response.json({ ...page, sessions: [], total: 0 })
    throw new Error(`Unexpected request ${url}`)
  })
  render(<App />)
  const user = await openHistory()
  await user.click(await screen.findByRole('button', { name: '新增备忘' }))
  await user.type(screen.getByRole('textbox'), '未保存')
  const search = screen.getByRole('searchbox', { name: '搜索历史' })
  fireEvent.change(search, { target: { value: 'original' } })
  const bottom = await screen.findByRole('navigation', { name: '历史分页（底部）' })
  expect(bottom).toHaveTextContent('第 1 / 2 页 · 共 51 条')
  expect(screen.queryByRole('textbox')).toBeNull()
  expect(screen.getAllByRole('listitem')).toHaveLength(3)
  await user.click(screen.getByRole('button', { name: '新增备忘' }))
  expect(screen.getByRole('textbox')).toHaveValue('')
  await user.type(screen.getByRole('textbox'), '仅限本页')
  await user.click(within(bottom).getByRole('button', { name: '下一页' }))
  expect(await screen.findByRole('cell', { name: 'Another Agent' })).toBeVisible()
  expect(screen.getByRole('region', { name: 'Agent 历史' })).toHaveFocus()
  await user.tab()
  expect(search).toHaveFocus()
  expect(search).toHaveValue('original')
  const top = screen.getByRole('navigation', { name: '历史分页（顶部）' })
  expect(top).toHaveTextContent('第 2 / 2 页 · 共 51 条')
  await user.click(within(top).getByRole('button', { name: '上一页' }))
  await user.click(await screen.findByRole('button', { name: '新增备忘' }))
  expect(screen.getByRole('textbox')).toHaveValue('')
  await user.click(within(screen.getByRole('navigation', { name: '历史分页（顶部）' })).getByRole('button', { name: '下一页' }))
  await user.click(await screen.findByRole('button', { name: '编辑备忘' }))
  await user.type(screen.getByRole('textbox'), '草稿')
  vi.useFakeTimers()
  fireEvent.change(search, { target: { value: ' original ' } })
  await advanceSearch()
  expect(screen.getByRole('textbox')).toHaveValue('Original memo草稿')
  fireEvent.change(search, { target: { value: 'fork-native' } })
  await advanceSearch()
  expect(screen.getByText('没有匹配的历史。请更换关键词。')).toBeVisible()
  expect(screen.queryByRole('table', { name: 'Agent 历史目录' })).toBeNull()
  expect(screen.getByRole('navigation', { name: '历史分页（顶部）' })).toHaveTextContent('共 0 条')
  fireEvent.click(screen.getByRole('button', { name: '清空搜索' }))
  await advanceSearch()
  expect(search).toHaveFocus()
  expect(search).toHaveValue('')
  expect(screen.getByRole('cell', { name: 'Ungrouped record' })).toBeVisible()
  expect(reads).toEqual([
    '/api/agents/history?page=1', '/api/agents/history?page=1&q=original', '/api/agents/history?page=2&q=original',
    '/api/agents/history?page=1&q=original', '/api/agents/history?page=2&q=original',
    '/api/agents/history?page=1&q=fork-native', '/api/agents/history?page=1',
  ])
})

it('waits for composition and idle input, then ignores a late result even when fetch does not honor abort', async () => {
  const stale = Promise.withResolvers<Response>()
  const reads: string[] = []
  mockHistoryFetch(async url => {
    reads.push(url)
    if (url === '/api/agents/history?page=1') return Response.json(page)
    if (url === '/api/agents/history?page=1&q=%E5%A4%87%E5%BF%98') return stale.promise
    if (url === '/api/agents/history?page=1&q=%25_%2B%26') return Response.json({ ...page, total: 1,
      sessions: [{ ...page.sessions[0], memo: 'literal %_+& only in memo' }] })
    throw new Error(`Unexpected request ${url}`)
  })
  const source = new FakeSessionEventSource('/api/sessions/events')
  render(<App sessionFeed={createSseSessionFeed({ eventSourceFactory: () => source })} />)
  act(() => source.emit('snapshot', { sessions: [], shutdown: { phase: 'none', serverTime: now, monitoredAgentIds: [] } }))
  await openHistory()
  await screen.findByRole('table', { name: 'Agent 历史目录' })
  const search = screen.getByRole('searchbox', { name: '搜索历史' })
  search.focus()
  vi.useFakeTimers()
  fireEvent.change(search, { target: { value: 'b' } })
  await advanceSearch(200)
  fireEvent.compositionStart(search)
  act(() => source.emit('upsert', { session: { agentId, sessionId: 'fork-native', harness: 'pi', displayName: 'Renamed', cwd, online: true } }))
  fireEvent.change(search, { target: { value: 'bei' } })
  await advanceSearch(600)
  fireEvent.change(search, { target: { value: '备忘' } })
  fireEvent.compositionEnd(search)
  await advanceSearch(299)
  expect(reads).toEqual(['/api/agents/history?page=1'])
  await advanceSearch(1)
  expect(screen.getByText('正在读取 Agent 历史…')).toBeVisible()
  expect(search).toHaveFocus()
  fireEvent.change(search, { target: { value: '%' } })
  await advanceSearch(180)
  fireEvent.change(search, { target: { value: '  %_+&  ' } })
  await advanceSearch(299)
  expect(reads).toHaveLength(2)
  await advanceSearch(1)
  expect(screen.getByText('literal %_+& only in memo')).toBeVisible()
  await act(async () => { stale.resolve(Response.json(page)) })
  expect(screen.getByText('literal %_+& only in memo')).toBeVisible()
  expect(screen.queryByRole('cell', { name: 'Ungrouped record' })).toBeNull()
  expect(search).toHaveFocus()
})

it('preserves a failed memo draft when refresh moves its Agent off page and rechecks matching after saving', async () => {
  const source = new FakeSessionEventSource('/api/sessions/events')
  const shutdown = { phase: 'none', serverTime: now, monitoredAgentIds: [] }
  const writes: unknown[] = []
  let displaced = false
  mockHistoryFetch(async (url, init) => {
    if (url === '/api/agents/history?page=1') return Response.json(page)
    if (url === '/api/agents/history?page=1&q=old') {
      if (displaced || writes.length === 2) return Response.json({ ...page, sessions: [], total: 0 })
      return Response.json({ ...page, sessions: [{ ...page.sessions[0], memo: 'old' }], total: 1 })
    }
    if (url === '/api/agents/history/memo') {
      writes.push(JSON.parse(String(init?.body)))
      return writes.length === 1 ? Response.error() : Response.json({ agentId, memo: 'replacement' })
    }
    throw new Error(`Unexpected request ${url}`)
  })
  render(<App sessionFeed={createSseSessionFeed({ eventSourceFactory: () => source })} />)
  act(() => source.emit('snapshot', { sessions: [], shutdown }))
  const user = await openHistory()
  fireEvent.change(await screen.findByRole('searchbox'), { target: { value: 'old' } })
  await user.click(await screen.findByRole('button', { name: '编辑备忘' }))
  const editor = screen.getByRole('textbox')
  await user.clear(editor)
  await user.type(editor, 'replacement')
  await user.click(screen.getByRole('button', { name: '保存' }))
  expect(await screen.findByRole('alert')).toHaveTextContent('保存备忘失败，草稿已保留')
  const current = { agentId, sessionId: 'fork-native', harness: 'pi', displayName: 'Another name', cwd, online: true }
  displaced = true
  act(() => source.emit('upsert', { session: current }))
  expect(await screen.findByText(/此 Agent 已不在当前页/)).toBeVisible()
  expect(screen.getByRole('textbox')).toHaveValue('replacement')
  expect(screen.queryByRole('button', { name: 'Resume' })).toBeNull()
  displaced = false
  act(() => source.emit('remove', current))
  await screen.findByText('Original version')
  expect(screen.getByRole('textbox')).toHaveValue('replacement')
  await user.click(screen.getByRole('button', { name: '保存' }))
  expect(await screen.findByText('没有匹配的历史。请更换关键词。')).toBeVisible()
  expect(screen.queryByRole('textbox')).toBeNull()
  expect(writes).toEqual([{ agentId, memo: 'replacement' }, { agentId, memo: 'replacement' }])
})

it('uses an exact Agent ID instead of a keyword for history links', async () => {
  const id = 'agent+id/with&punctuation'
  mockHistoryFetch(async url => {
    if (url === '/api/agents/history?agentId=agent%2Bid%2Fwith%26punctuation') {
      return Response.json({ ...page, sessions: [{ ...page.sessions[0], agentId: id }], total: 1 })
    }
    throw new Error(`Unexpected request ${url}`)
  })
  const original = window.location.href
  window.history.replaceState(null, '', `#agent/history/${encodeURIComponent(id)}`)
  try {
    render(<App />)
    expect(await screen.findByRole('cell', { name: 'Independent Pi record' })).toBeVisible()
    expect(screen.queryByRole('searchbox')).toBeNull()
    expect(screen.queryByRole('navigation', { name: '历史分页（顶部）' })).toBeNull()
  } finally {
    window.history.replaceState(null, '', original)
  }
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
        launchOptions: { harness: 'omp', suite: 'suite-root', trigger: { model: 'root-model', thinking: 'high', skill: 'root-skill' } },
      },
      {
        ...page.sessions[0].records[1], firstRecordedAt: now + 3_600_000,
        cwd: 'C:/fork', sessionFile: 'C:/history/fork.jsonl', sourceTaskId: 'task-fork',
        originalWorkspaceId: 'fork-workspace-id',
        launchOptions: { harness: 'omp', trigger: { model: 'fork-model' } },
      },
      { ...page.sessions[0].records[2], cwd: 'C:/independent', originalWorkspaceName: 'Named without ID' },
    ],
  }
  const catalog = { ...page, total: 4, sessions: [group, page.sessions[1], {
    agentId: 'other-agent', title: 'Other Agent record', firstRecordedAt: now, records: [{ sessionId: 'other', harness: 'pi', displayName: 'Other Agent record', firstRecordedAt: now }],
  }, {
    title: 'Second ungrouped record', firstRecordedAt: now, records: [{ sessionId: 'second-ungrouped', harness: 'omp', displayName: 'Second ungrouped record', firstRecordedAt: now }],
  }] }
  mockHistoryFetch(async (url: string) => {
    if (url === '/api/agents/history?page=1') return Response.json(catalog)
    throw new Error(`Unexpected request ${url}`)
  })
  const source = new FakeSessionEventSource('/api/sessions/events')
  render(<App sessionFeed={createSseSessionFeed({ eventSourceFactory: () => source })} />)
  const user = await openHistory()
  const table = await screen.findByRole('table', { name: 'Agent 历史目录' })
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
  expect(within(rows[2].getByRole('listitem')).getByText('Other Agent record')).toBeVisible()
  expect(within(rows[3].getByRole('listitem')).getByText('Second ungrouped record')).toBeVisible()
  expect(rows[1].queryByRole('button', { name: '新增备忘' })).not.toBeInTheDocument()
  expect(rows[2].getByRole('button', { name: '新增备忘' })).toBeVisible()
  expect(rows[3].queryByRole('button', { name: '新增备忘' })).not.toBeInTheDocument()
})

it('shows normal Agent metadata without assigning it to branch actions', async () => {
  const catalog = { ...page, sessions: [{
    agentId, firstRecordedAt: now,
    title: 'Native right', harness: 'omp', originalWorkspaceId: 'original-workspace',
    root: { harness: 'omp', sessionId: 'left' },
    records: [
      { sessionId: 'left', harness: 'omp', displayName: 'Native left', firstRecordedAt: now,
        sourceTaskId: 'left-task', launchOptions: { harness: 'omp', trigger: { model: 'left-model' } } },
      { sessionId: 'right', harness: 'pi', displayName: 'Native right', firstRecordedAt: now + 1 },
    ],
  }] }
  const resumeRequests: unknown[] = []
  mockHistoryFetch(async (url: string, init?: RequestInit) => {
    if (url === '/api/agents/history?page=1') return Response.json(catalog)
    if (url === '/api/agents/resume') {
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
  const table = await screen.findByRole('table', { name: 'Agent 历史目录' })
  const row = within(table).getAllByRole('row')[1]
  expect(row.querySelector('[data-label="名称"]')).toHaveTextContent(/^Native right$/)
  expect(row.querySelector('[data-label="harness 类型"]')).toHaveTextContent('omp')
  expect(row).not.toHaveTextContent('original-workspace')
  const branches = within(row).getAllByRole('listitem').map(item => within(item))
  for (const branch of branches) await user.click(branch.getByText('会话详情'))
  expect(branches[0].getByText('left-task')).toBeVisible()
  expect(branches[0].getByText('left-model')).toBeVisible()
  expect(branches[1].getByText('未记录可靠发起选项')).toBeVisible()
  expect(branches[1].queryByText('left-task')).not.toBeInTheDocument()
  expect(branches[1].queryByText('left-model')).not.toBeInTheDocument()
  await user.click(branches[1].getByRole('button', { name: 'Resume' }))
  expect(await branches[1].findByRole('status')).toHaveTextContent(/^已恢复会话。$/)
  await user.click(branches[0].getByRole('button', { name: 'Resume' }))
  expect(await branches[0].findByRole('alert')).toHaveTextContent(/^无法获取恢复结果，请先检查 Herdr，避免重复启动。$/)
  expect(resumeRequests).toEqual([{ agentId, sessionId: 'right', harness: 'pi' }, { agentId, sessionId: 'left', harness: 'omp' }])
})

it('shows resolved rootless and ungrouped harness types, leaving the harness unknown for an empty Agent', async () => {
  const catalog = { ...page, total: 3, sessions: [{
    agentId, title: 'Sole native title', harness: 'pi', originalWorkspaceName: 'Group workspace', firstRecordedAt: now,
    records: [{ sessionId: 'only', harness: 'pi', displayName: 'Sole native title', originalWorkspaceName: 'Sole workspace', firstRecordedAt: now }],
  }, page.sessions[1], { agentId: 'empty', title: 'Empty', firstRecordedAt: now, records: [] }] }
  mockHistoryFetch(async (url: string) => {
    if (url === '/api/agents/history?page=1') return Response.json(catalog)
    throw new Error(`Unexpected request ${url}`)
  })
  const source = new FakeSessionEventSource('/api/sessions/events')
  render(<App sessionFeed={createSseSessionFeed({ eventSourceFactory: () => source })} />)
  const user = await openHistory()
  const table = await screen.findByRole('table', { name: 'Agent 历史目录' })
  const rows = within(table).getAllByRole('row').slice(1)
  expect(rows[0].querySelector('[data-label="名称"]')).toHaveTextContent('Sole native title')
  expect(rows[0].querySelector('[data-label="harness 类型"]')).toHaveTextContent('pi')
  expect(rows[2].querySelector('[data-label="harness 类型"]')).toHaveTextContent('—')
  const member = within(within(rows[0]).getByRole('listitem'))
  expect(member.getByText('Sole native title')).toBeVisible()
  await user.click(member.getByText('会话详情'))
  expect(member.queryByText('Sole workspace')).not.toBeInTheDocument()
  expect(rows[1].querySelector('[data-label="名称"]')).toHaveTextContent('Ungrouped record')
  expect(rows[1].querySelector('[data-label="harness 类型"]')).toHaveTextContent('pi')
  expect(within(rows[1]).getByRole('button', { name: 'Resume' })).toBeDisabled()
  expect(within(rows[1]).getByText('尚未确定 Agent 分组。')).toBeVisible()
})

// AH20 P15: a failed directory decision belongs to the selected native record,
// not its identically named Pi sibling. The user must not supply a replacement.
it.each(['未配置全局缺省恢复目录', '全局缺省恢复目录不可用'])('AH20 shows %s without a directory picker', async reason => {
  const requests: unknown[] = []
  mockHistoryFetch(async (url, init) => {
    if (url === '/api/agents/history?page=1') return Response.json(page)
    if (url !== '/api/agents/resume') throw new Error(`Unexpected request ${url}`)
    requests.push(JSON.parse(String(init?.body)))
    return Response.json({ outcome: 'failed', stage: 'cwd', code: 'resume-directory-unavailable',
      message: `恢复失败，无法确定可用的工作目录。${reason}。`, harnessStartOutcome: 'not_started' }, { status: 502 })
  })
  render(<App />)
  const user = await openHistory()
  const [, omp, pi] = (await screen.findAllByRole('listitem')).map(item => within(item))
  await user.click(omp.getByRole('button', { name: 'Resume' }))
  expect(await omp.findByRole('alert')).toHaveTextContent(reason)
  expect(pi.queryByRole('alert')).not.toBeInTheDocument()
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  expect(requests).toEqual([{ agentId, sessionId: 'fork-native', harness: 'omp' }])
})

it('allows ordinary sibling Resume while retaining same-native exclusion across online and offline states', async () => {
  mockHistoryFetch(async (url: string) => {
    if (url === '/api/agents/history?page=1') return Response.json(page)
    throw new Error(`Unexpected request ${url}`)
  })
  const source = new FakeSessionEventSource('/api/sessions/events')
  render(<App sessionFeed={createSseSessionFeed({ eventSourceFactory: () => source })} />)
  const current = { agentId, sessionId: 'fork-native', displayName: 'Edited version', harness: 'omp', business: false, cwd, online: true }
  act(() => source.emit('snapshot', { sessions: [current], shutdown: { phase: 'none', serverTime: now, monitoredAgentIds: [] } }))
  await openHistory()
  const [original, edited, pi] = (await screen.findAllByRole('listitem')).map(item => within(item))
  expect(original.getByRole('button', { name: 'Resume' })).toBeEnabled()
  expect(edited.getByRole('button', { name: 'Resume' })).toBeDisabled()
  expect(pi.getByRole('button', { name: 'Resume' })).toBeEnabled()
  act(() => source.emit('upsert', { session: { ...current, online: false } }))
  expect(edited.getByRole('button', { name: 'Resume' })).toBeDisabled()
  expect(original.getByRole('button', { name: 'Resume' })).toBeEnabled()
  act(() => source.emit('remove', { agentId, sessionId: current.sessionId, harness: current.harness }))
  act(() => source.emit('upsert', { session: { ...current, sessionId: 'business-sibling', business: true } }))
  expect(original.getByRole('button', { name: 'Resume' })).toBeEnabled()
  expect(edited.getByRole('button', { name: 'Resume' })).toBeEnabled()
  expect(pi.getByRole('button', { name: 'Resume' })).toBeEnabled()
})

// P39/S1: a failed focus follows confirmed admission. An error on one
// native record must not turn a sibling into the resumed session.
it('AH34 Resume 定位失败只在所选记录提示已接入，不阻止相邻记录恢复', async () => {
  mockHistoryFetch(async (url: string) => {
    if (url === '/api/agents/history?page=1') return Response.json(page)
    if (url === '/api/agents/resume') return Response.json({
      outcome: 'failed', stage: 'focus', harnessStartOutcome: 'started',
      message: '会话已恢复，但无法定位到对应终端。请在 Herdr 中查看。',
    }, { status: 502 })
    throw new Error(`Unexpected request ${url}`)
  })
  render(<App />)
  const user = await openHistory()
  const [other, selected] = (await screen.findAllByRole('listitem')).map(item => within(item))
  await user.click(selected.getByRole('button', { name: 'Resume' }))
  expect(await selected.findByRole('alert')).toHaveTextContent('会话已恢复，但无法定位')
  expect(selected.getByText(/Agent 已接入；恢复不重发初始指示/)).toBeVisible()
  expect(other.queryByRole('alert')).not.toBeInTheDocument()
  expect(other.getByRole('button', { name: 'Resume' })).toBeEnabled()
})

// AH21 / P38 S1: an admission timeout must not hide the confirmed launch
// behind the generic unconfirmed message, or invent a live session.
it('AH21 AH33 Resume 接入超时仍可检查终端和历史，不重放初始指示', async () => {
  mockHistoryFetch(async (url: string) => {
    if (url === '/api/agents/history?page=1') return Response.json(page)
    if (url === '/api/agents/resume') return Response.json({
      outcome: 'unconfirmed', stage: 'confirm', harnessStartOutcome: 'started', admissionTimedOut: true,
      message: '恢复结果未确认，请先检查终端，避免重复启动。',
    }, { status: 502 })
    throw new Error(`Unexpected request ${url}`)
  })
  render(<App />)
  const user = await openHistory()
  const [record] = await screen.findAllByRole('listitem')
  await user.click(within(record).getByRole('button', { name: 'Resume' }))
  expect(await within(record).findByRole('alert')).toHaveTextContent('避免重复启动')
  expect(record).toHaveTextContent('harness 已启动；Agent 接入超时；恢复不重发初始指示')
  expect(within(record).getByRole('button', { name: 'Retro' })).toBeEnabled()
  expect(screen.queryByTestId('session-card')).not.toBeInTheDocument()
})

it('AH31 offers actions per record, blocks Resume during retained registration and sends only the selected record afterward', async () => {
  const resumeRequests: unknown[] = []
  mockHistoryFetch(async (url: string, init?: RequestInit) => {
    if (url === '/api/agents/history?page=1') return Response.json({ ...page, sessions: [page.sessions[0], page.sessions[1]] })
    if (url === '/api/agents/resume') {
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
  const current = { agentId, sessionId: 'fork-native', displayName: 'Edited version', harness: 'omp', cwd, online: true }
  render(<App sessionFeed={feed} />)
  act(() => source.emit('snapshot', { sessions: [current], shutdown: { phase: 'none', serverTime: now, monitoredAgentIds: [] } }))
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
  act(() => source.emit('remove', { agentId, sessionId: 'fork-native', harness: 'omp' }))
  await user.click(edited.getByRole('button', { name: 'Resume' }))
  const feedback = await edited.findByRole('alert')
  expect(feedback).toBeVisible()
  expect(feedback).toHaveTextContent(/^恢复结果未确认，请先检查 Herdr，避免重复启动。$/)
  expect(records[1]).not.toHaveTextContent(/workspace-5|tab-6|pane-7|startup-name|harness 启动名称/)
  expect(original.queryByRole('alert')).not.toBeInTheDocument()
  expect(resumeRequests).toEqual([{ agentId, sessionId: 'fork-native', harness: 'omp' }])
})
