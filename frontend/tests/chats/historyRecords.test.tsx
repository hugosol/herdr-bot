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
    chatId, root: { agentType: 'omp', sessionId: 'original-native' }, firstRecordedAt: now,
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
  expect(rows[1].getByText('Ungrouped record')).toBeVisible()
  expect(rows[2].getByText('Other Chat record')).toBeVisible()
  expect(rows[3].getByText('Second ungrouped record')).toBeVisible()
  expect(rows[1].queryByRole('button', { name: '新增备忘' })).not.toBeInTheDocument()
  expect(rows[2].getByRole('button', { name: '新增备忘' })).toBeVisible()
  expect(rows[3].queryByRole('button', { name: '新增备忘' })).not.toBeInTheDocument()
})

it('offers actions per record, blocks Resume during retained registration and sends only the selected record afterward', async () => {
  const resumeRequests: unknown[] = []
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    if (url === '/api/chats/history?page=1') return Response.json(page)
    if (url === '/api/chats/resume') {
      resumeRequests.push(JSON.parse(String(init?.body)))
      return Response.json({ outcome: 'unconfirmed', message: '终端已打开，但接入未确认', target: { paneId: 'pane-7' } })
    }
    throw new Error(`Unexpected request ${url}`)
  })
  const source = new FakeSessionEventSource('/api/sessions/events')
  const feed = createSseSessionFeed({ eventSourceFactory: () => source })
  const current = { chatId, sessionId: 'fork-native', cwd, online: true }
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
  expect(screen.getByText('此 Chat 已在线接入，不能 Resume。')).toBeVisible()

  act(() => source.emit('upsert', { session: { ...current, online: false } }))
  expect(screen.getByText('此 Chat 已离线，但登记仍保留，暂不能 Resume。')).toBeVisible()
  expect(edited.getByRole('button', { name: 'Resume' })).toBeDisabled()
  expect(resumeRequests).toEqual([])
  act(() => source.emit('remove', { chatId }))
  await user.click(edited.getByRole('button', { name: 'Resume' }))
  expect(await edited.findByRole('alert')).toHaveTextContent('终端已打开，但接入未确认')
  expect(edited.getByText('pane-7')).toBeVisible()
  expect(original.queryByRole('alert')).not.toBeInTheDocument()
  expect(resumeRequests).toEqual([{ chatId, sessionId: 'fork-native', agentType: 'omp' }])
})
