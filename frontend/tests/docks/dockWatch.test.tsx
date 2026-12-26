/// <reference lib="es2024.promise" />
import { act, render, screen, waitFor } from '@testing-library/react'
import userEvent, { type UserEvent } from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import App from '../../src/app/App'
import type { BrowseEntry } from '../../src/controllers/dockBrowserController'
import { createDockWatchFeed } from '../../src/docks/dockWatch'
import { FakeDockEventSource, resetFakeDockEventSources } from './support/fakeDockEventSource'
import { treeResponse } from './support/treeResponse'

const DOCK = 'C:\\work\\project'

function jsonResponse(status: number, body: unknown): Response {
  return {
    ok: status >= 200 && status < 300,
    status,
    json: async () => body,
  } as unknown as Response
}

const README: BrowseEntry = { name: 'README', path: 'README', kind: 'file', size: 16 }

type Fixture = {
  entries: BrowseEntry[]
  pendingCount: number
  changes: Array<{ path: string; kind: string }>
}

function standardHandler(fixture: Fixture) {
  return (url: URL): Response | undefined => {
    if (url.pathname === '/api/docks') {
      return jsonResponse(200, { docks: [{ id: 'test/dock', path: DOCK }] })
    }
    if (url.pathname === '/api/docks/overview') {
      return jsonResponse(200, {
        docks: [
          {
            path: DOCK,
            repository: true,
            conflict: false,
            pendingCount: fixture.pendingCount,
          },
        ],
      })
    }
    if (url.pathname === '/api/docks/git-status') {
      return jsonResponse(200, {
        dock: DOCK,
        repository: true,
        branch: 'main',
        detached: false,
        changes: fixture.changes,
        conflict: false,
        pendingCount: fixture.changes.length,
      })
    }
    if (url.pathname === '/api/docks/tree') {
      return jsonResponse(200, treeResponse(DOCK, { '': fixture.entries }))
    }
    if (url.pathname === '/api/docks/entries') {
      return jsonResponse(200, {
        dock: DOCK,
        path: url.searchParams.get('path') ?? '',
        entries: fixture.entries,
      })
    }
    if (url.pathname === '/api/docks/file') {
      const path = url.searchParams.get('path') ?? ''
      return jsonResponse(200, {
        dock: DOCK,
        path,
        name: path,
        size: 16,
        preview: { kind: 'text', content: 'extensionless text' },
      })
    }
    return undefined
  }
}

function mockFetch(handler: (url: URL) => Response | Promise<Response> | undefined): URL[] {
  const calls: URL[] = []
  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: RequestInfo | URL) => {
      const url = new URL(String(input), 'http://localhost')
      calls.push(url)
      return (
        handler(url) ??
        jsonResponse(404, { code: 'unknown-endpoint', message: '未知请求' })
      )
    }),
  )
  return calls
}

function watchFeed() {
  const feed = createDockWatchFeed({
    eventSourceFactory: (url) => new FakeDockEventSource(url),
  })
  return feed
}

function liveSnapshot(payload: Record<string, unknown> = {}) {
  return {
    intervalSeconds: 10,
    docks: [{ dock: DOCK, health: 'live', generation: 0 }],
    ...payload,
  }
}

/** 订阅者收到帧会产生 React 状态更新；用例统一在 act 内送帧。 */
function emit(source: FakeDockEventSource, type: string, payload: unknown) {
  act(() => {
    source.emit(type, payload)
  })
}

async function openDock(user: UserEvent) {
  await user.click(screen.getByTestId('tab-files'))
  await waitFor(() => expect(FakeDockEventSource.instances.length).toBeGreaterThan(0))
  const source = FakeDockEventSource.instances.at(-1)!
  emit(source, 'snapshot', liveSnapshot())
  await screen.findByTestId('dock-list')
  await user.click(screen.getByTestId('open-dock'))
  await screen.findByTestId('dock-browser')
  await screen.findByTestId('entry:README')
  return source
}

beforeEach(() => {
  resetFakeDockEventSources()
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: 1024 })
})

afterEach(() => {
  vi.unstubAllGlobals()
})

describe('Dock 列表分批加载', () => {
  const registrations = Array.from({ length: 17 }, (_, index) => ({
    id: `test/dock-${17 - index}`,
    path: index === 0 ? DOCK : `D:\\work\\folder-${17 - index}`,
  }))
  const summaries = registrations.map(({ path }, index) => ({
    path, repository: true, conflict: false, pendingCount: index + 1,
  }))

  function mockBatches(total: number, ...responses: (Response | Promise<Response>)[]) {
    const calls = mockFetch(url => {
      if (url.pathname === '/api/docks') return jsonResponse(200, { docks: registrations.slice(0, total) })
      if (url.pathname === '/api/docks/overview') return responses.shift()
    })
    return () => calls.filter(url => url.pathname === '/api/docks/overview').map(url => url.search)
  }

  function visibleIds() {
    return screen.queryAllByTestId('dock-item').map(row => row.dataset.dockId)
  }

  function badges() {
    return screen.getAllByTestId('dock-badge').map(badge => badge.textContent)
  }

  it('按登记顺序逐批显示完整行，单项失败不阻塞后续批次，全部就绪前只能浏览、发起和搜索', async () => {
    const user = userEvent.setup()
    const first = Promise.withResolvers<Response>()
    const last = Promise.withResolvers<Response>()
    const offsets = mockBatches(9, first.promise, last.promise)
    render(<App />)
    await user.click(screen.getByTestId('tab-files'))
    await waitFor(() => expect(offsets()).toEqual(['?offset=0']))
    expect(screen.queryByTestId('dock-list')).toBeNull()
    expect(visibleIds()).toEqual([])
    expect(screen.queryByTestId('dock-empty')).toBeNull()

    await act(async () => first.resolve(jsonResponse(200, {
      docks: [
        ...summaries.slice(0, 7),
        { path: registrations[7].path, repository: true, conflict: false, error: '读取索引超时' },
      ],
    })))
    expect(offsets()).toEqual(['?offset=0', '?offset=8'])
    expect(visibleIds()).toEqual(registrations.slice(0, 8).map(dock => dock.id))
    expect(badges()).toEqual(['1', '2', '3', '4', '5', '6', '7', '状态不可用'])
    expect(screen.getByLabelText('待提交状态不可用：读取索引超时')).toBeVisible()
    const heading = screen.getByRole('heading', { name: /已登记的目录/ })
    expect(heading).toHaveTextContent('已加载 8 / 9')
    expect(screen.getByRole('button', { name: `浏览 ${DOCK}` })).toBeEnabled()
    expect(screen.getByRole('button', { name: `从 ${DOCK} 发起 Agent` })).toBeEnabled()
    expect(screen.getByRole('button', { name: '排序 test/dock-17' })).toBeDisabled()

    const search = screen.getByRole('searchbox', { name: '查找 Dock' })
    await user.type(search, 'dock-10')
    expect(visibleIds()).toEqual(['test/dock-10'])
    await user.clear(search)
    await user.type(search, 'folder-9')
    expect(visibleIds()).toEqual([])
    await act(async () => last.resolve(jsonResponse(200, { docks: [summaries[8]] })))
    expect(visibleIds()).toEqual(['test/dock-9'])
    expect(badges()).toEqual(['9'])
    await user.clear(search)
    expect(visibleIds()).toEqual(registrations.slice(0, 9).map(dock => dock.id))
    expect(heading).not.toHaveTextContent('已加载')
    expect(screen.getByRole('button', { name: '排序 test/dock-17' })).toBeEnabled()
    expect(offsets()).toEqual(['?offset=0', '?offset=8'])
  })

  it('下一批从实际返回条数继续，拒绝把登记顺序已变化的批次拼到现有行后', async () => {
    const user = userEvent.setup()
    const offsets = mockBatches(4,
      jsonResponse(200, { docks: summaries.slice(0, 2) }),
      jsonResponse(200, { docks: [summaries[3], summaries[2]] }),
    )
    render(<App />)
    await user.click(screen.getByTestId('tab-files'))
    expect(await screen.findByTestId('dock-overview-error')).toBeVisible()
    expect(offsets()).toEqual(['?offset=0', '?offset=2'])
    expect(visibleIds()).toEqual(['test/dock-17', 'test/dock-16'])
    expect(badges()).toEqual(['1', '2'])
  })

  it('中间批次失败后保留完整行并停止，不提供重试或开放排序', async () => {
    const user = userEvent.setup()
    const offsets = mockBatches(17,
      jsonResponse(200, { docks: summaries.slice(0, 8) }),
      jsonResponse(500, { code: 'git-command-failed', message: '第二批读取失败' }),
    )
    render(<App />)
    await user.click(screen.getByTestId('tab-files'))
    expect(await screen.findByTestId('dock-overview-error')).toHaveTextContent('第二批读取失败')
    expect(visibleIds()).toEqual(registrations.slice(0, 8).map(dock => dock.id))
    expect(badges()).toEqual(['1', '2', '3', '4', '5', '6', '7', '8'])
    expect(screen.getByRole('button', { name: '排序 test/dock-17' })).toBeDisabled()
    expect(screen.queryByRole('button', { name: /重试/ })).toBeNull()
    expect(offsets()).toEqual(['?offset=0', '?offset=8'])
  })

  it('多次监听通知只在当前批次全部结束后刷新一次，刷新逐批更新并保留未更新行', async () => {
    const user = userEvent.setup()
    const last = Promise.withResolvers<Response>()
    const refreshFirst = Promise.withResolvers<Response>()
    const refreshLast = Promise.withResolvers<Response>()
    const offsets = mockBatches(9,
      jsonResponse(200, { docks: summaries.slice(0, 8) }), last.promise,
      refreshFirst.promise, refreshLast.promise,
    )
    render(<App dockWatchFeed={watchFeed()} />)
    await user.click(screen.getByTestId('tab-files'))
    await waitFor(() => expect(offsets()).toEqual(['?offset=0', '?offset=8']))
    const source = FakeDockEventSource.instances.at(-1)!
    emit(source, 'snapshot', liveSnapshot())
    for (const generation of [1, 2, 3]) {
      emit(source, 'refresh', { dock: DOCK, at: generation * 100, generation })
    }
    expect(offsets()).toEqual(['?offset=0', '?offset=8'])

    await act(async () => last.resolve(jsonResponse(200, { docks: [summaries[8]] })))
    expect(offsets()).toEqual(['?offset=0', '?offset=8', '?offset=0'])
    expect(badges()).toEqual(['1', '2', '3', '4', '5', '6', '7', '8', '9'])
    const updated = summaries.map(summary => ({ ...summary, pendingCount: summary.pendingCount + 10 }))
    await act(async () => refreshFirst.resolve(jsonResponse(200, { docks: updated.slice(0, 8) })))
    expect(badges()).toEqual(['11', '12', '13', '14', '15', '16', '17', '18', '9'])
    await act(async () => refreshLast.resolve(jsonResponse(200, { docks: [updated[8]] })))
    expect(badges()).toEqual(['11', '12', '13', '14', '15', '16', '17', '18', '19'])
    expect(offsets()).toEqual(['?offset=0', '?offset=8', '?offset=0', '?offset=8'])
  })
})

describe('Dock 自动刷新与监听健康', () => {
  it('文件事件只重读 Git 状态，手动刷新才重读目录树', async () => {
    const user = userEvent.setup()
    const fixture: Fixture = {
      entries: [README],
      pendingCount: 0,
      changes: [],
    }
    const calls = mockFetch(standardHandler(fixture))
    const feed = watchFeed()
    render(<App dockWatchFeed={feed} />)
    const source = await openDock(user)

    expect(screen.queryByTestId('entry:new.txt')).toBeNull()
    const treeReadsBefore = calls.filter(
      (url) => url.pathname === '/api/docks/tree',
    ).length
    const statusReadsBefore = calls.filter(
      (url) => url.pathname === '/api/docks/git-status',
    ).length

    fixture.entries = [
      README,
      { name: 'new.txt', path: 'new.txt', kind: 'file', size: 7 },
    ]
    emit(source, 'refresh', { dock: DOCK, at: 100, generation: 1 })

    await waitFor(() =>
      expect(
        calls.filter((url) => url.pathname === '/api/docks/git-status').length,
      ).toBeGreaterThan(statusReadsBefore),
    )
    // 自动事件不接触目录树：新文件只有手动刷新后才出现。
    expect(screen.queryByTestId('entry:new.txt')).toBeNull()
    expect(
      calls.filter((url) => url.pathname === '/api/docks/tree'),
    ).toHaveLength(treeReadsBefore)

    await user.click(screen.getByTestId('browser-refresh'))
    expect(await screen.findByTestId('entry:new.txt')).toBeVisible()
    expect(
      calls.filter((url) => url.pathname === '/api/docks/tree').length,
    ).toBeGreaterThan(treeReadsBefore)
  })

  it('Dock 列表的待提交角标随合并后的刷新通知更新', async () => {
    const user = userEvent.setup()
    const fixture: Fixture = {
      entries: [README],
      pendingCount: 0,
      changes: [],
    }
    mockFetch(standardHandler(fixture))
    const feed = watchFeed()
    render(<App dockWatchFeed={feed} />)

    await user.click(screen.getByTestId('tab-files'))
    await waitFor(() => expect(FakeDockEventSource.instances.length).toBeGreaterThan(0))
    const source = FakeDockEventSource.instances.at(-1)!
    emit(source, 'snapshot', liveSnapshot())
    await screen.findByTestId('dock-list')
    expect(screen.queryByTestId('dock-badge')).toBeNull()

    fixture.pendingCount = 1
    emit(source, 'refresh', { dock: DOCK, at: 100, generation: 1 })
    await waitFor(() => {
      const badge = screen.getByTestId('dock-badge')
      expect(badge).toHaveAttribute('aria-label', '1 项待提交')
    })
  })

  it('监听失效明确显示错误与过期提示，不自动宣称恢复；手动刷新仍取得当前事实', async () => {
    const user = userEvent.setup()
    const fixture: Fixture = {
      entries: [README],
      pendingCount: 0,
      changes: [],
    }
    mockFetch(standardHandler(fixture))
    const feed = watchFeed()
    render(<App dockWatchFeed={feed} />)
    const source = await openDock(user)

    emit(source, 'health', {
      dock: DOCK,
      health: 'error',
      message: 'Dock 根目录已被替换，自动更新已停止。',
      generation: 0,
    })
    const banner = await screen.findByTestId('watch-error')
    expect(banner).toHaveTextContent('自动更新已停止')
    expect(banner).toHaveTextContent('可能已过期')
    expect(banner).toHaveTextContent('刷新')

    // 旧监听已经失效：即使再收到一个迟到事件，也不能把错误状态洗成正常。
    emit(source, 'refresh', { dock: DOCK, at: 200, generation: 1 })
    expect(screen.getByTestId('watch-error')).toBeVisible()

    fixture.entries = [
      README,
      { name: 'current.txt', path: 'current.txt', kind: 'file', size: 8 },
    ]
    await user.click(screen.getByTestId('browser-refresh'))
    expect(await screen.findByTestId('entry:current.txt')).toBeVisible()
    expect(screen.getByTestId('watch-error')).toBeVisible()
  })

  it('连接中断显示可能过期，只有完整 snapshot 才恢复自动更新状态', async () => {
    const user = userEvent.setup()
    const fixture: Fixture = {
      entries: [README],
      pendingCount: 0,
      changes: [],
    }
    mockFetch(standardHandler(fixture))
    const feed = watchFeed()
    render(<App dockWatchFeed={feed} />)
    const source = await openDock(user)

    emit(source, 'error', {})
    expect(await screen.findByTestId('watch-stale')).toHaveTextContent('可能已过期')

    // 增量帧不是恢复证据。
    emit(source, 'refresh', { dock: DOCK, at: 300, generation: 1 })
    expect(screen.getByTestId('watch-stale')).toBeVisible()

    emit(source, 'snapshot', liveSnapshot())
    await waitFor(() => expect(screen.queryByTestId('watch-stale')).toBeNull())
  })

  it('普通目录的文件事件也不重读树，手动刷新才更新', async () => {
    const user = userEvent.setup()
    const fixture: Fixture = {
      entries: [README],
      pendingCount: 0,
      changes: [],
    }
    const calls = mockFetch((url) => {
      if (url.pathname === '/api/docks/git-status') {
        return jsonResponse(200, {
          dock: DOCK,
          repository: false,
          branch: null,
          detached: false,
          changes: [],
          conflict: false,
          pendingCount: 0,
        })
      }
      return standardHandler(fixture)(url)
    })
    const feed = watchFeed()
    render(<App dockWatchFeed={feed} />)
    const source = await openDock(user)
    const treeReadsBefore = calls.filter(
      (url) => url.pathname === '/api/docks/tree',
    ).length
    const statusReadsBefore = calls.filter(
      (url) => url.pathname === '/api/docks/git-status',
    ).length

    fixture.entries = [
      README,
      { name: 'plain.txt', path: 'plain.txt', kind: 'file', size: 6 },
    ]
    emit(source, 'refresh', { dock: DOCK, at: 400, generation: 1 })
    await waitFor(() =>
      expect(
        calls.filter((url) => url.pathname === '/api/docks/git-status').length,
      ).toBeGreaterThan(statusReadsBefore),
    )
    expect(screen.queryByTestId('entry:plain.txt')).toBeNull()
    expect(
      calls.filter((url) => url.pathname === '/api/docks/tree'),
    ).toHaveLength(treeReadsBefore)

    await user.click(screen.getByTestId('browser-refresh'))
    expect(await screen.findByTestId('entry:plain.txt')).toBeVisible()
  })
})
