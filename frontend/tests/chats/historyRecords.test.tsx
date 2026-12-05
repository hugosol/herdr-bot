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
    chatId, title: 'Original Chat', agentType: 'omp', root: { agentType: 'omp', sessionId: 'original-native' }, firstRecordedAt: now,
    records: [
      { sessionId: 'original-native', agentType: 'omp', sessionName: 'Original version', firstRecordedAt: now },
      { sessionId: 'fork-native', agentType: 'omp', sessionName: 'Edited version', firstRecordedAt: now + 1 },
      { sessionId: 'fork-native', agentType: 'pi', sessionName: 'Independent Pi record', firstRecordedAt: now + 2 },
    ],
  }, {
    firstRecordedAt: now,
    records: [{ sessionId: 'ungrouped', agentType: 'pi', sessionName: 'Ungrouped record', firstRecordedAt: now }],
  }],
  page: 1, pageSize: 50, total: 2, totalPages: 1,
}

afterEach(() => vi.unstubAllGlobals())

// Page + HTTP seam (P12/P14): the catalog supplies independent records, not
// a group-wide default. A sibling's facts must not appear on a record without them.
it('shows independent metadata in each Chat and one row per ungrouped session', async () => {
  const group = {
    ...page.sessions[0],
    records: [
      { ...page.sessions[0].records[0], cwd: 'C:/root', sessionFile: 'C:/history/root.jsonl', sourceTaskId: 'task-root', launchOptions: { agent: 'omp', trigger: { model: 'root-model' } } },
      { ...page.sessions[0].records[1], cwd: 'C:/fork', sessionFile: 'C:/history/fork.jsonl', sourceTaskId: 'task-fork', launchOptions: { agent: 'omp', trigger: { model: 'fork-model' } } },
      { ...page.sessions[0].records[2], cwd: 'C:/independent' },
    ],
  }
  const catalog = { ...page, total: 4, sessions: [group, page.sessions[1], {
    chatId: 'other-chat', firstRecordedAt: now, records: [{ sessionId: 'other', agentType: 'pi', sessionName: 'Other Chat record', firstRecordedAt: now }],
  }, {
    firstRecordedAt: now, records: [{ sessionId: 'second-ungrouped', agentType: 'omp', sessionName: 'Second ungrouped record', firstRecordedAt: now }],
  }] }
  vi.stubGlobal('fetch', async (url: string) => {
    if (url === '/api/chats/history?page=1') return Response.json(catalog)
    throw new Error(`Unexpected request ${url}`)
  })
  const source = new FakeSessionEventSource('/api/sessions/events')
  render(<App sessionFeed={createSseSessionFeed({ eventSourceFactory: () => source })} />)
  await userEvent.setup().click(screen.getByRole('button', { name: '查看历史会话' }))
  const table = await screen.findByRole('table', { name: '历史会话目录' })
  const rows = within(table).getAllByRole('row').slice(1).map(row => within(row))
  expect(rows).toHaveLength(4)
  const [original, edited, independent] = rows[0].getAllByRole('listitem').map(item => within(item))
  expect(original.getByText('C:/root')).toBeVisible()
  expect(original.getByText('C:/history/root.jsonl')).toBeVisible()
  expect(original.getByText('task-root')).toBeVisible()
  expect(original.getByText('root-model')).toBeVisible()
  expect(edited.getByText('Edited version')).toBeVisible()
  expect(edited.getByText('C:/fork')).toBeVisible()
  expect(edited.getByText('C:/history/fork.jsonl')).toBeVisible()
  expect(edited.getByText('task-fork')).toBeVisible()
  expect(edited.getByText('fork-model')).toBeVisible()
  expect(independent.getByText('Independent Pi record')).toBeVisible()
  expect(independent.getByText('未记录可靠发起选项')).toBeVisible()
  expect(independent.queryByText('task-root')).not.toBeInTheDocument()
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
    title: 'Chat title', agentType: 'omp', originalWorkspaceId: 'original-workspace',
    sourceTaskId: 'group-task-not-a-branch', launchOptions: { agent: 'omp', trigger: { model: 'group-model' } },
    records: [
      { sessionId: 'left', agentType: 'omp', sessionName: 'Native left', firstRecordedAt: now },
      { sessionId: 'right', agentType: 'pi', sessionName: 'Native right', firstRecordedAt: now + 1 },
    ],
  }] }
  const resumeRequests: unknown[] = []
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    if (url === '/api/chats/history?page=1') return Response.json(catalog)
    if (url === '/api/chats/resume') {
      resumeRequests.push(JSON.parse(String(init?.body)))
      return Response.json({ outcome: 'unconfirmed', message: 'Waiting for selected native session' })
    }
    throw new Error(`Unexpected request ${url}`)
  })
  const source = new FakeSessionEventSource('/api/sessions/events')
  render(<App sessionFeed={createSseSessionFeed({ eventSourceFactory: () => source })} />)
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: '查看历史会话' }))
  const table = await screen.findByRole('table', { name: '历史会话目录' })
  const row = within(table).getAllByRole('row')[1]
  expect(row.querySelector('[data-label="名称"]')).toHaveTextContent(/^Chat title$/)
  expect(row.querySelector('[data-label="agent 类型"]')).toHaveTextContent('omp')
  expect(row.querySelector('[data-label="Workspace"]')).toHaveTextContent('original-workspace')
  const branches = within(row).getAllByRole('listitem').map(item => within(item))
  for (const branch of branches) {
    expect(branch.getByText('未记录可靠发起选项')).toBeVisible()
    expect(branch.queryByText('group-task-not-a-branch')).not.toBeInTheDocument()
    expect(branch.queryByText('group-model')).not.toBeInTheDocument()
    expect(branch.queryByText('original-workspace')).not.toBeInTheDocument()
  }
  await user.click(branches[1].getByRole('button', { name: 'Resume' }))
  await branches[1].findByRole('alert')
  expect(resumeRequests).toEqual([{ chatId, sessionId: 'right', agentType: 'pi' }])
})

it('keeps a rootless Chat summary independent from its sole member and shows ungrouped native facts', async () => {
  const catalog = { ...page, sessions: [{
    chatId, title: 'Chat display title', agentType: 'omp', originalWorkspaceId: 'group-workspace', firstRecordedAt: now,
    records: [{ sessionId: 'only', agentType: 'pi', sessionName: 'Sole native title', originalWorkspaceId: 'sole-workspace', firstRecordedAt: now }],
  }, page.sessions[1]] }
  vi.stubGlobal('fetch', async (url: string) => {
    if (url === '/api/chats/history?page=1') return Response.json(catalog)
    throw new Error(`Unexpected request ${url}`)
  })
  const source = new FakeSessionEventSource('/api/sessions/events')
  render(<App sessionFeed={createSseSessionFeed({ eventSourceFactory: () => source })} />)
  await userEvent.setup().click(screen.getByRole('button', { name: '查看历史会话' }))
  const table = await screen.findByRole('table', { name: '历史会话目录' })
  const rows = within(table).getAllByRole('row').slice(1)
  expect(rows[0].querySelector('[data-label="名称"]')).toHaveTextContent('Chat display title')
  expect(rows[0].querySelector('[data-label="agent 类型"]')).toHaveTextContent('omp')
  expect(rows[0].querySelector('[data-label="Workspace"]')).toHaveTextContent('group-workspace')
  expect(within(rows[0]).getByRole('listitem')).toHaveTextContent('Sole native title')
  expect(within(rows[0]).getByRole('listitem')).toHaveTextContent('sole-workspace')
  expect(rows[1].querySelector('[data-label="名称"]')).toHaveTextContent('Ungrouped record')
  expect(rows[1].querySelector('[data-label="agent 类型"]')).toHaveTextContent('pi')
  expect(within(rows[1]).getByRole('button', { name: 'Resume' })).toBeDisabled()
})

it('allows ordinary sibling Resume while retaining same-native exclusion across online and offline states', async () => {
  vi.stubGlobal('fetch', async (url: string) => {
    if (url === '/api/chats/history?page=1') return Response.json(page)
    throw new Error(`Unexpected request ${url}`)
  })
  const source = new FakeSessionEventSource('/api/sessions/events')
  render(<App sessionFeed={createSseSessionFeed({ eventSourceFactory: () => source })} />)
  const current = { chatId, sessionId: 'fork-native', agentType: 'omp', business: false, cwd, online: true }
  act(() => source.emit('snapshot', { sessions: [current], shutdown: { phase: 'none', serverTime: now, monitoredChatIds: [] } }))
  await userEvent.setup().click(screen.getByRole('button', { name: '查看历史会话' }))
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

it('offers actions per record, blocks Resume during retained registration and sends only the selected record afterward', async () => {
  const resumeRequests: unknown[] = []
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    if (url === '/api/chats/history?page=1') return Response.json({ ...page, sessions: [{
      ...page.sessions[0], records: page.sessions[0].records.map(record => ({ ...record, business: record.agentType === 'omp' })),
    }, page.sessions[1]] })
    if (url === '/api/chats/resume') {
      resumeRequests.push(JSON.parse(String(init?.body)))
      return Response.json({ outcome: 'unconfirmed', message: '终端已打开，但接入未确认', target: { paneId: 'pane-7' } })
    }
    throw new Error(`Unexpected request ${url}`)
  })
  const source = new FakeSessionEventSource('/api/sessions/events')
  const feed = createSseSessionFeed({ eventSourceFactory: () => source })
  const current = { chatId, sessionId: 'fork-native', agentType: 'omp', business: true, cwd, online: true }
  render(<App sessionFeed={feed} />)
  act(() => source.emit('snapshot', { sessions: [current], shutdown: { phase: 'none', serverTime: now, monitoredChatIds: [] } }))
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: '查看历史会话' }))
  const records = await screen.findAllByRole('listitem')
  expect(records).toHaveLength(4)
  const [original, edited, pi, ungrouped] = records.map(record => within(record))
  expect(edited.getByText('Edited version')).toBeVisible()
  expect(pi.getByText('Independent Pi record')).toBeVisible()
  expect(edited.getByRole('button', { name: 'Retro' })).toBeEnabled()
  expect(ungrouped.getByText('Ungrouped record')).toBeVisible()
  expect(ungrouped.getByRole('button', { name: 'Resume' })).toBeDisabled()
  expect(ungrouped.getByRole('button', { name: 'Retro' })).toBeDisabled()
  expect(original.getByRole('button', { name: 'Resume' })).toBeDisabled()
  expect(edited.getByText('此原生会话已在线接入，不能 Resume。')).toBeVisible()
  expect(original.getByText('此 Chat 已有业务会话接入，不能 Resume。')).toBeVisible()
  expect(pi.getByRole('button', { name: 'Resume' })).toBeEnabled()

  act(() => source.emit('upsert', { session: { ...current, online: false } }))
  expect(edited.getByText('此原生会话已离线，但登记仍保留，暂不能 Resume。')).toBeVisible()
  expect(original.getByText('此 Chat 的业务接入仍在离线保留期，暂不能 Resume。')).toBeVisible()
  expect(edited.getByRole('button', { name: 'Resume' })).toBeDisabled()
  expect(resumeRequests).toEqual([])
  act(() => source.emit('remove', { chatId, sessionId: 'fork-native', agentType: 'omp' }))
  await user.click(edited.getByRole('button', { name: 'Resume' }))
  expect(await edited.findByRole('alert')).toHaveTextContent('终端已打开，但接入未确认')
  expect(edited.getByText('pane-7')).toBeVisible()
  expect(original.queryByRole('alert')).not.toBeInTheDocument()
  expect(resumeRequests).toEqual([{ chatId, sessionId: 'fork-native', agentType: 'omp' }])
})
