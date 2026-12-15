import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { act } from 'react'
import { describe, expect, it } from 'vitest'

import App from '../../src/app/App'
import type { SessionFeed, SessionFeedSnapshot, SessionView } from '../../src/sessions/sessionFeed'
import { NO_SHUTDOWN } from '../../src/server/shutdown/shutdownView'

/**
 * 假数据源：会话列表的组件测试只通过注入的数据源驱动，不接触全局 EventSource——
 * 页面在 jsdom 里没有任何 EventSource，组件若直接依赖它就会当场失败。
 */
function feedOf(sessions: SessionView[]): SessionFeed {
  const snapshot: SessionFeedSnapshot = { sessions, connection: 'live', shutdown: NO_SHUTDOWN }
  return { subscribe: () => () => {}, getSnapshot: () => snapshot }
}

/** 打开页面并切到「会话列表」tab。 */
async function showSessions(sessions: SessionView[]) {
  const user = userEvent.setup()
  render(<App sessionFeed={feedOf(sessions)} />)
  await user.click(screen.getByTestId('tab-sessions'))
}

/** 在线、agent 工作中、各展示字段齐全的常规会话。 */
const WORKING: SessionView = {
  chatId: '3f9c1a72-aa10-4d0e-9b11-7c2e5f8a0011',
  sessionId: 'native-working-session',
  sessionName: '会话桥契约梳理',
  agentType: 'omp',
  cwd: 'E:\\Developer\\myhub\\herdr-bot',
  model: 'claude-sonnet-4-5',
  online: true,
  state: 'working',
}

describe('会话列表（卡片流）', () => {
  it('AH06 AH11 AH12 同组在线状态不代表可投递，轮次与工作状态分别展示', async () => {
    await showSessions([
      { ...WORKING, sessionName: '上报中', deliverable: false, roundSequence: 7 },
      { ...WORKING, sessionId: 'ready', sessionName: '刚接入', state: 'idle', deliverable: true, roundSequence: 0 },
      { ...WORKING, sessionId: 'gone', sessionName: '过期', online: false, state: 'awaiting-input', deliverable: false, roundSequence: 3 },
    ])
    for (const [name, online, delivery, state, rounds] of [
      ['上报中', '在线', '不可投递', '工作中', '7'],
      ['刚接入', '在线', '可投递', '空闲', '0'],
      ['过期', '离线', '不可投递', '等待用户输入', '3'],
    ]) {
      const card = within(screen.getByText(name).closest('article')!)
      expect(card.getByRole('img', { name: online })).toBeVisible()
      expect(card.getByText(delivery)).toBeVisible()
      expect(card.getByText(state)).toBeVisible()
      expect(card.getByText('轮次').nextElementSibling).toHaveTextContent(rounds)
      expect(card.queryByRole('textbox')).toBeNull()
      expect(card.queryByRole('button', { name: /发送/ })).toBeNull()
    }
  })
  it('每个会话一张卡，展示 keepAlive 灯、会话名、agent 状态、cwd 与 model', async () => {
    await showSessions([WORKING])

    const card = screen.getByTestId('session-card')
    expect(within(card).getByTestId('keepalive-dot')).toHaveAttribute('aria-label', '在线')
    expect(within(card).getByTestId('session-name')).toHaveTextContent('会话桥契约梳理')
    expect(within(card).getByTestId('session-state')).toHaveTextContent('工作中')
    expect(within(card).getByTestId('session-cwd')).toHaveTextContent('E:\\Developer\\myhub\\herdr-bot')
    expect(within(card).getByTestId('session-model')).toHaveTextContent('claude-sonnet-4-5')

  })

  it('名称旁常驻显示 pi、omp 或未知，不根据名字或模型猜测且离线仍显示', async () => {
    await showSessions([
      { ...WORKING, chatId: 'pi-session', agentType: 'pi', sessionName: 'omp' },
      { ...WORKING, chatId: 'omp-session', agentType: 'omp', sessionName: 'pi', online: false },
      { ...WORKING, chatId: 'legacy-session', agentType: undefined, sessionName: '旧版 pi', model: 'omp' },
    ])

    for (const [name, expected] of [['omp', 'pi'], ['pi', 'omp'], ['旧版 pi', '未知']]) {
      const card = screen.getByText(name, { selector: '[data-testid="session-name"]' }).closest('article')!
      expect(within(card).getByTestId('session-agent-type')).toHaveTextContent(expected)
    }
  })

  it('会话名为空时回退为「<cwd 目录名> · <chatId 前 8 位>」', async () => {
    const unnamed: SessionView = { ...WORKING, sessionName: undefined }
    const blank: SessionView = {
      ...WORKING,
      chatId: 'aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee',
      sessionName: '   ',
      cwd: 'E:\\Developer\\myhub\\pi-pidgin\\',
    }

    await showSessions([unnamed, blank])

    const names = screen.getAllByTestId('session-name').map((node) => node.textContent)
    expect(names).toEqual(['herdr-bot · 3f9c1a72', 'pi-pidgin · aaaaaaaa'])
  })

  it('model 缺省或为空时隐藏该字段', async () => {
    const missing: SessionView = { ...WORKING, model: undefined }
    const empty: SessionView = { ...WORKING, chatId: 'bbbbbbbb-1111-2222-3333-444455556666', model: '' }

    await showSessions([missing, empty])

    for (const card of screen.getAllByTestId('session-card')) {
      expect(within(card).queryByTestId('session-model')).toBeNull()
    }
  })

  it('keepAlive 与 agent 状态分开显示：在线行无离线标记，离线行仍保留 agent 状态并标「已离线」', async () => {
    const offlineWaiting: SessionView = {
      ...WORKING,
      chatId: '8b2d4e60-1f33-4a5c-9d77-0e6a1b3c5544',
      online: false,
      state: 'awaiting-input',
    }

    await showSessions([WORKING, offlineWaiting])

    const [online, offline] = screen.getAllByTestId('session-card')
    expect(online).toHaveAttribute('data-keepalive', 'online')
    expect(within(online).getByTestId('keepalive-dot')).toHaveAttribute('aria-label', '在线')
    expect(within(online).queryByTestId('offline-tag')).toBeNull()

    // keepAlive 是独立一步：离线只加标记，不改写 agent 状态。
    expect(offline).toHaveAttribute('data-keepalive', 'offline')
    expect(offline).toHaveAttribute('data-state', 'awaiting-input')
    expect(within(offline).getByTestId('keepalive-dot')).toHaveAttribute('aria-label', '离线')
    expect(within(offline).getByTestId('offline-tag')).toHaveTextContent('已离线')
    expect(within(offline).getByTestId('session-state')).toHaveTextContent('等待用户输入')
  })

  it('state 缺省时显示中性占位「状态同步中…」，不预设成任一具体状态', async () => {
    const unsynced: SessionView = {
      chatId: 'cccccccc-1111-2222-3333-444455556666',
      sessionId: 'native-unsynced',
      cwd: 'E:\\Developer\\myhub\\herdr-bot',
      online: true,
    }

    await showSessions([unsynced])

    const card = screen.getByTestId('session-card')
    expect(card).toHaveAttribute('data-state', 'unknown')
    const state = within(card).getByTestId('session-state')
    expect(state).toHaveTextContent('状态同步中…')
    expect(state).not.toHaveTextContent('空闲')
  })

  it('工作中、等待用户输入、离线三种会话同时在场时，agent 状态、keepAlive、会话名与身份字段仍可查看', async () => {
    const waiting: SessionView = {
      ...WORKING,
      chatId: 'waiting-1',
      sessionName: '等待会话',
      state: 'awaiting-input',
    }
    const offline: SessionView = { ...WORKING, chatId: 'offline-1', sessionName: '离线会话', online: false }

    await showSessions([WORKING, waiting, offline])

    const cards = screen.getAllByTestId('session-card')
    // 展示顺序：等待置顶 → 工作中 → 离线沉底。
    expect(cards.map((card) => within(card).getByTestId('session-name').textContent)).toEqual([
      '等待会话',
      '会话桥契约梳理',
      '离线会话',
    ])
    // agent 状态与 keepAlive 是两条独立信息，三类会话各自如实呈现。
    expect(cards.map((card) => card.dataset['state'])).toEqual(['awaiting-input', 'working', 'working'])
    expect(cards.map((card) => card.dataset['keepalive'])).toEqual(['online', 'online', 'offline'])
    expect(cards.map((card) => within(card).getByTestId('session-state').textContent)).toEqual([
      '等待用户输入',
      '工作中',
      '工作中',
    ])
    expect(cards.map((card) => within(card).getByTestId('keepalive-dot').getAttribute('aria-label'))).toEqual([
      '在线',
      '在线',
      '离线',
    ])
    expect(within(cards[2]).getByTestId('offline-tag')).toHaveTextContent('已离线')

    // 会话身份与其他普通字段一张都不少。
    for (const card of cards) {
      expect(within(card).getByTestId('session-cwd')).toBeVisible()
      expect(within(card).getByTestId('session-model')).toBeVisible()
    }
  })

  it('无会话时显示引导空态：面板已就绪、尚无会话接入，且不渲染任何卡片', async () => {
    await showSessions([])

    const empty = screen.getByTestId('sessions-empty')
    expect(empty).toBeVisible()
    expect(empty).toHaveTextContent('面板已就绪')
    expect(empty).toHaveTextContent('尚无会话接入')
    expect(screen.queryAllByTestId('session-card')).toHaveLength(0)
  })

  it('数据源推送新快照时卡片流随之更新', async () => {
    let snapshot: SessionFeedSnapshot = { sessions: [], connection: 'live', shutdown: NO_SHUTDOWN }
    const listeners = new Set<() => void>()
    const feed: SessionFeed = {
      subscribe: (onChange) => {
        listeners.add(onChange)
        return () => listeners.delete(onChange)
      },
      getSnapshot: () => snapshot,
    }

    const user = userEvent.setup()
    render(<App sessionFeed={feed} />)
    await user.click(screen.getByTestId('tab-sessions'))
    expect(screen.getByTestId('sessions-empty')).toBeVisible()

    snapshot = { sessions: [WORKING], connection: 'live', shutdown: NO_SHUTDOWN }
    await act(async () => listeners.forEach((notify) => notify()))
    expect(screen.getByTestId('session-card')).toBeVisible()
    expect(screen.queryByTestId('sessions-empty')).toBeNull()

    snapshot = { sessions: [], connection: 'interrupted', shutdown: NO_SHUTDOWN }
    await act(async () => listeners.forEach((notify) => notify()))
    expect(screen.getByTestId('sessions-empty')).toBeVisible()
    expect(screen.queryAllByTestId('session-card')).toHaveLength(0)
  })

  it('离线登记的最后上报状态被标为「最后上报」，不当作当前事实', async () => {
    const offlineWaiting: SessionView = {
      ...WORKING,
      chatId: 'offline-waiting',
      sessionName: '离线等待会话',
      online: false,
      state: 'awaiting-input',
    }
    const offlineWorking: SessionView = {
      ...WORKING,
      chatId: 'offline-working',
      sessionName: '离线工作会话',
      online: false,
      state: 'working',
    }

    await showSessions([WORKING, offlineWaiting, offlineWorking])

    const cards = screen.getAllByTestId('session-card')
    const online = cards[0]
    expect(within(online).getByTestId('session-state')).toHaveAttribute('data-reported', 'current')
    expect(within(online).queryByTestId('last-reported-tag')).toBeNull()

    // 离线卡：状态仍然显示（不隐藏登记），但带「最后上报」标记，不能被读成当前完成证据。
    for (const card of [cards[1], cards[2]]) {
      expect(card).toHaveAttribute('data-keepalive', 'offline')
      const state = within(card).getByTestId('session-state')
      expect(state).toHaveAttribute('data-reported', 'last-reported')
      expect(within(card).getByTestId('last-reported-tag')).toBeVisible()
      expect(within(card).getByTestId('offline-tag')).toBeVisible()
    }
  })

  it('在线 working、离线 working、离线 awaiting-input 与在线状态缺省混合展示，离线记录不被隐藏', async () => {
    const onlineWorking: SessionView = {
      ...WORKING,
      chatId: 'online-working',
      sessionName: '在线工作会话',
      state: 'working',
    }
    const offlineWorking: SessionView = {
      ...WORKING,
      chatId: 'offline-working',
      sessionName: '离线工作会话',
      online: false,
      state: 'working',
    }
    const offlineWaiting: SessionView = {
      ...WORKING,
      chatId: 'offline-waiting',
      sessionName: '离线等待会话',
      online: false,
      state: 'awaiting-input',
    }
    const onlineUnsynced: SessionView = {
      chatId: 'online-unsynced',
      sessionId: 'native-online-unsynced',
      sessionName: '在线未同步会话',
      cwd: 'E:\\Developer\\myhub\\herdr-bot',
      online: true,
    }

    await showSessions([onlineWorking, offlineWorking, offlineWaiting, onlineUnsynced])

    // 四种登记一张都不少：离线登记同样在列表里；展示顺序为 工作中 → 状态未知 → 离线（末位）。
    const cards = screen.getAllByTestId('session-card')
    expect(cards.map((card) => within(card).getByTestId('session-name').textContent)).toEqual([
      '在线工作会话',
      '在线未同步会话',
      '离线工作会话',
      '离线等待会话',
    ])
    const [onlineWorkingCard, unsyncedCard, offlineWorkingCard, offlineWaitingCard] = cards

    expect(onlineWorkingCard).toHaveAttribute('data-keepalive', 'online')
    expect(onlineWorkingCard).toHaveAttribute('data-state', 'working')
    expect(offlineWorkingCard).toHaveAttribute('data-keepalive', 'offline')
    expect(offlineWorkingCard).toHaveAttribute('data-state', 'working')
    expect(offlineWaitingCard).toHaveAttribute('data-keepalive', 'offline')
    expect(offlineWaitingCard).toHaveAttribute('data-state', 'awaiting-input')

    // 在线状态缺省与离线是两回事：它是「状态同步中…」，且没有离线标记。
    expect(unsyncedCard).toHaveAttribute('data-keepalive', 'online')
    expect(unsyncedCard).toHaveAttribute('data-state', 'unknown')
    expect(within(unsyncedCard).getByTestId('session-state')).toHaveTextContent('状态同步中…')
    expect(within(unsyncedCard).queryByTestId('offline-tag')).toBeNull()
    expect(within(unsyncedCard).queryByTestId('last-reported-tag')).toBeNull()

    // 离线的两个登记都带「最后上报」标记，在线状态缺省的那个不冒充等待用户输入。
    expect(within(offlineWorkingCard).getByTestId('last-reported-tag')).toBeVisible()
    expect(within(offlineWaitingCard).getByTestId('last-reported-tag')).toBeVisible()
    expect(within(unsyncedCard).getByTestId('session-state')).not.toHaveTextContent('等待用户输入')

    // 置顶的等待组只含**在线**的等待用户输入会话：离线的旧等待不算当前完成，因此这里不出现等待组。
    expect(screen.queryByTestId('waiting-group')).toBeNull()
  })
})
