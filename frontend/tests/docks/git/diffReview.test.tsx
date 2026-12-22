import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import userEvent, { type UserEvent } from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import App from '../../../src/app/App'
import type { BrowseEntry } from '../../../src/controllers/dockBrowserController'
import { treeResponse } from '../support/treeResponse'
import type { ChangeDiff, DiffSide, GitChange, GitStatus, DockSummary } from '../../../src/controllers/dockGitController'

const DOCK = 'C:\\work\\repository'

function jsonResponse(status: number, body: unknown): Response {
  return {
    ok: status >= 200 && status < 300,
    status,
    json: async () => body,
  } as unknown as Response
}

type Handler = (url: URL) => Response | Promise<Response> | undefined

function mockFetch(handler: Handler): URL[] {
  const calls: URL[] = []
  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: RequestInfo | URL) => {
      const url = new URL(String(input), 'http://localhost')
      calls.push(url)
      return (
        (await handler(url)) ??
        jsonResponse(404, { code: 'unknown-endpoint', message: '未知请求' })
      )
    }),
  )
  return calls
}

const DIRECTORIES: Record<string, BrowseEntry[]> = {
  '': [
    { name: 'src', path: 'src', kind: 'directory' },
    { name: 'README.md', path: 'README.md', kind: 'file', size: 6 },
  ],
  src: [
    { name: 'added.txt', path: 'src/added.txt', kind: 'file', size: 4 },
    { name: 'binary.txt', path: 'src/binary.txt', kind: 'file', size: 5 },
    { name: 'modified.txt', path: 'src/modified.txt', kind: 'file', size: 5 },
    { name: 'script.txt', path: 'src/script.txt', kind: 'file', size: 5 },
    { name: 'too-large.txt', path: 'src/too-large.txt', kind: 'file', size: 5 },
  ],
}

const CHANGES: GitChange[] = [
  { path: 'src/added.txt', kind: 'added' },
  { path: 'src/binary.txt', kind: 'modified' },
  { path: 'src/gone.txt', kind: 'deleted' },
  { path: 'src/modified.txt', kind: 'modified' },
  { path: 'src/renamed-new.txt', oldPath: 'src/renamed-old.txt', kind: 'renamed' },
  { path: 'src/script.txt', kind: 'modified' },
  { path: 'src/too-large.txt', kind: 'modified' },
]

const TEXT = (content: string): DiffSide => ({
  kind: 'text',
  content,
  size: new TextEncoder().encode(content).length,
})

const DIFFS: Record<string, ChangeDiff> = {
  'src/added.txt': {
    dock: DOCK,
    path: 'src/added.txt',
    old: { kind: 'absent' },
    new: TEXT('brand\nnew\n'),
    complete: true,
  },
  'src/binary.txt': {
    dock: DOCK,
    path: 'src/binary.txt',
    old: TEXT('plain old\n'),
    new: { kind: 'binary', reason: '文件包含 NUL 字节，不是可文本预览的文本。', size: 9 },
    complete: false,
  },
  'src/gone.txt': {
    dock: DOCK,
    path: 'src/gone.txt',
    old: TEXT('gone line\n'),
    new: { kind: 'absent' },
    complete: true,
  },
  'src/modified.txt': {
    dock: DOCK,
    path: 'src/modified.txt',
    old: TEXT('alpha\nbeta\ngamma\n'),
    new: TEXT('alpha\nBETA\ngamma\n'),
    complete: true,
  },
  'src/renamed-new.txt': {
    dock: DOCK,
    path: 'src/renamed-new.txt',
    oldPath: 'src/renamed-old.txt',
    old: TEXT('same line\nold tail\n'),
    new: TEXT('same line\nnew tail\n'),
    complete: true,
  },
  'src/script.txt': {
    dock: DOCK,
    path: 'src/script.txt',
    old: TEXT('safe\n'),
    new: TEXT(
      '<script>window.__pwned = 1</script>\n<img src="x" onerror="window.__pwned = 2">\n',
    ),
    complete: true,
  },
  'src/too-large.txt': {
    dock: DOCK,
    path: 'src/too-large.txt',
    old: {
      kind: 'too-large',
      reason: '旧侧内容大小 2048 字节，超过预览上限 1024 字节；未加载完整内容。',
      size: 2048,
      limit: 1024,
    },
    new: TEXT('small\n'),
    complete: false,
  },
}

function gitStatus(overrides: Partial<GitStatus> = {}): GitStatus {
  return {
    dock: DOCK,
    repository: true,
    branch: 'main',
    detached: false,
    changes: CHANGES,
    conflict: false,
    pendingCount: CHANGES.length,
    ...overrides,
  }
}

function overview(): { docks: DockSummary[] } {
  return {
    docks: [
      {
        path: DOCK,
        repository: true,
        branch: 'main',
        pendingCount: CHANGES.length,
        conflict: false,
      },
    ],
  }
}

function standardHandler(url: URL): Response | undefined {
  if (url.pathname === '/api/docks') {
    return jsonResponse(200, { docks: [{ id: 'test/dock', path: DOCK }] })
  }
  if (url.pathname === '/api/docks/overview') {
    return jsonResponse(200, overview())
  }
  if (url.pathname === '/api/docks/git-status') {
    return jsonResponse(200, gitStatus())
  }
  if (url.pathname === '/api/docks/tree') {
    return jsonResponse(200, treeResponse(DOCK, DIRECTORIES))
  }
  if (url.pathname === '/api/docks/entries') {
    const path = url.searchParams.get('path') ?? ''
    return jsonResponse(200, {
      dock: DOCK,
      path,
      entries: DIRECTORIES[path] ?? [],
    })
  }
  if (url.pathname === '/api/docks/file') {
    const path = url.searchParams.get('path') ?? ''
    return jsonResponse(200, {
      dock: DOCK,
      path,
      name: path.split('/').pop() ?? path,
      size: 4,
      preview: { kind: 'text', content: `content of ${path}` },
    })
  }
  if (url.pathname === '/api/docks/diff') {
    const path = url.searchParams.get('path') ?? ''
    const diff = DIFFS[path]
    return diff === undefined
      ? jsonResponse(404, { code: 'path-not-found', message: '路径不存在' })
      : jsonResponse(200, diff)
  }
  return undefined
}

async function openDock(user: UserEvent) {
  await user.click(screen.getByTestId('tab-files'))
  await screen.findByTestId('dock-list')
  await user.click(screen.getByTestId('open-dock'))
  await screen.findByTestId('dock-browser')
  await screen.findByTestId('browser-branch')
}

async function openChanges(user: UserEvent) {
  await openDock(user)
  await user.click(screen.getByTestId('browser-view-changes'))
  await screen.findByTestId('change-list')
}

beforeEach(() => {
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: 1024 })
  delete (window as unknown as Record<string, unknown>).__pwned
})

afterEach(() => {
  vi.unstubAllGlobals()
  delete (window as unknown as Record<string, unknown>).__pwned
})

describe('变更审查 diff：HEAD 到最终本地内容', () => {
  it('宽屏左列表右 diff，默认左右对照并显示删除/新增行', async () => {
    const user = userEvent.setup()
    const calls = mockFetch(standardHandler)

    render(<App />)
    await openChanges(user)

    expect(screen.getByTestId('changes-layout')).toBeVisible()
    expect(screen.getByTestId('diff-placeholder')).toBeVisible()

    await user.click(screen.getByTestId('change:src/modified.txt'))
    const diff = await screen.findByTestId('diff-view')
    expect(diff).toHaveAttribute('data-mode', 'side-by-side')
    expect(screen.getByTestId('diff-basis')).toHaveTextContent(
      '最新本地提交 → 最终本地内容',
    )
    expect(screen.getByTestId('diff-path')).toHaveTextContent('src/modified.txt')

    expect(screen.getAllByTestId('diff-old-removed')[0]).toHaveTextContent('beta')
    expect(screen.getAllByTestId('diff-new-added')[0]).toHaveTextContent('BETA')
    expect(screen.getAllByTestId('diff-old-context')[0]).toHaveTextContent('alpha')
    expect(screen.getAllByTestId('diff-new-context')).toHaveLength(
      screen.getAllByTestId('diff-old-context').length,
    )
    expect(screen.getByTestId('change:src/modified.txt')).toHaveAttribute(
      'aria-current',
      'true',
    )

    const request = calls.find((call) => call.pathname === '/api/docks/diff')
    expect(request?.searchParams.get('dock')).toBe(DOCK)
    expect(request?.searchParams.get('path')).toBe('src/modified.txt')
    expect(request?.searchParams.has('oldPath')).toBe(false)
  })

  it('树与列表切换或折叠目录不改变选中项和已加载的 diff', async () => {
    const user = userEvent.setup()
    const calls = mockFetch(standardHandler)
    render(<App />)
    await openChanges(user)
    await user.click(screen.getByTestId('change:src/modified.txt'))
    const diff = await screen.findByTestId('diff-view')
    const requestCount = calls.filter((call) => call.pathname === '/api/docks/diff').length

    await user.click(screen.getByRole('button', { name: '目录 src' }))
    expect(diff).toBeVisible()
    await user.click(screen.getByRole('button', { name: '列表' }))
    expect(screen.getByTestId('change:src/modified.txt')).toHaveAttribute('aria-current', 'true')
    expect(screen.getByTestId('diff-view')).toBe(diff)
    await user.click(screen.getByRole('button', { name: '树形' }))
    await user.click(screen.getByRole('button', { name: '目录 src' }))
    expect(screen.getByTestId('change:src/modified.txt')).toHaveAttribute('aria-current', 'true')
    expect(screen.getByTestId('diff-view')).toBe(diff)
    expect(calls.filter((call) => call.pathname === '/api/docks/diff')).toHaveLength(requestCount)
  })

  it('重命名审查使用 Git 的旧路径读取旧侧', async () => {
    const user = userEvent.setup()
    const calls = mockFetch(standardHandler)

    render(<App />)
    await openChanges(user)
    await user.click(screen.getByTestId('change:src/renamed-new.txt'))

    const diff = await screen.findByTestId('diff-view')
    expect(diff).toHaveAttribute('data-mode', 'side-by-side')
    expect(screen.getByTestId('diff-path')).toHaveTextContent('src/renamed-old.txt')
    expect(screen.getByTestId('diff-path')).toHaveTextContent('src/renamed-new.txt')
    expect(screen.getAllByTestId('diff-old-removed')[0]).toHaveTextContent('old tail')
    expect(screen.getAllByTestId('diff-new-added')[0]).toHaveTextContent('new tail')

    const request = calls.find((call) => call.pathname === '/api/docks/diff')
    expect(request?.searchParams.get('oldPath')).toBe('src/renamed-old.txt')
  })

  it('新增与删除变更分别显示旧侧为空、新侧为空', async () => {
    const user = userEvent.setup()
    mockFetch(standardHandler)

    render(<App />)
    await openChanges(user)

    await user.click(screen.getByTestId('change:src/added.txt'))
    await screen.findByTestId('diff-view')
    expect(screen.getAllByTestId('diff-new-text').map((cell) => cell.textContent)).toEqual([
      'brand',
      'new',
    ])
    expect(screen.queryByTestId('diff-old-removed')).toBeNull()

    await user.click(screen.getByTestId('change:src/gone.txt'))
    await waitFor(() =>
      expect(screen.getAllByTestId('diff-old-text').map((cell) => cell.textContent)).toEqual([
        'gone line',
      ]),
    )
    expect(screen.queryByTestId('diff-new-added')).toBeNull()
  })

  it('diff 内容按纯文本展示，HTML 与脚本不会执行', async () => {
    const user = userEvent.setup()
    mockFetch(standardHandler)

    const { container } = render(<App />)
    await openChanges(user)
    await user.click(screen.getByTestId('change:src/script.txt'))

    const diff = await screen.findByTestId('diff-view')
    expect(diff).toHaveTextContent('<script>window.__pwned = 1</script>')
    expect(diff).toHaveTextContent('<img src="x" onerror="window.__pwned = 2">')
    expect(container.querySelector('script')).toBeNull()
    expect(container.querySelector('img')).toBeNull()
    expect((window as unknown as Record<string, unknown>).__pwned).toBeUndefined()
  })

  it('任一侧超限或二进制时不渲染完整 diff，明确限制且不隐藏变更行', async () => {
    const user = userEvent.setup()
    mockFetch(standardHandler)

    render(<App />)
    await openChanges(user)

    // 所有待提交项仍然在列表中，角标计数与类别着色不变。
    expect(screen.getByTestId('browser-view-changes')).toHaveTextContent('变更（7）')
    for (const change of CHANGES) {
      const row = screen.getByTestId(`change:${change.path}`)
      expect(row).toHaveAttribute('data-change', change.kind)
      expect(row).toHaveClass(
        change.kind === 'added'
          ? 'change-added'
          : change.kind === 'deleted'
            ? 'change-deleted'
            : 'change-modified',
      )
    }

    await user.click(screen.getByTestId('change:src/too-large.txt'))
    const unavailable = await screen.findByTestId('diff-unavailable')
    expect(unavailable).toHaveTextContent('旧侧')
    expect(unavailable).toHaveTextContent('2048')
    expect(unavailable).toHaveTextContent('1024')
    expect(screen.queryByTestId('diff-view')).toBeNull()

    await user.click(screen.getByTestId('change:src/binary.txt'))
    await waitFor(() =>
      expect(screen.getByTestId('diff-unavailable')).toHaveTextContent('NUL'),
    )
    expect(screen.getByTestId('diff-unavailable')).toHaveTextContent('新侧')
    expect(screen.queryByTestId('diff-view')).toBeNull()
    expect(screen.getByTestId('change:src/too-large.txt')).toBeVisible()

    // 浏览视图同样保留这些文件与待提交着色，预览不可用不会缩小审查集合或变更计数。
    await user.click(screen.getByTestId('browser-view-browse'))
    await user.click(await screen.findByTestId('entry:src'))
    expect(await screen.findByTestId('entry:src/too-large.txt')).toHaveAttribute(
      'data-change',
      'modified',
    )
    expect(screen.getByTestId('entry:src/binary.txt')).toHaveAttribute(
      'data-change',
      'modified',
    )
    expect(screen.getByTestId('browser-view-changes')).toHaveTextContent('变更（7）')
  })

  it('切换内部视图与顶层 tab 后保留所选变更、diff 和列表滚动位置', async () => {
    const user = userEvent.setup()
    mockFetch(standardHandler)

    render(<App />)
    await openChanges(user)

    const list = screen.getByTestId('changes-list-scroll')
    list.scrollTop = 180
    fireEvent.scroll(list)

    await user.click(screen.getByTestId('change:src/modified.txt'))
    await screen.findByTestId('diff-view')

    await user.click(screen.getByTestId('browser-view-browse'))
    expect(screen.getByTestId('change:src/modified.txt')).toHaveAttribute(
      'aria-current',
      'true',
    )
    await user.click(screen.getByTestId('browser-view-changes'))
    expect(await screen.findByTestId('diff-view')).toHaveAttribute(
      'data-mode',
      'side-by-side',
    )
    expect(screen.getByTestId('changes-list-scroll').scrollTop).toBe(180)

    await user.click(screen.getByTestId('tab-agent'))
    await user.click(screen.getByTestId('tab-files'))
    await waitFor(() =>
      expect(screen.getByTestId('diff-view')).toHaveAttribute(
        'data-mode',
        'side-by-side',
      ),
    )
    expect(screen.getByTestId('change:src/modified.txt')).toHaveAttribute(
      'aria-current',
      'true',
    )
    expect(screen.getByTestId('changes-list-scroll').scrollTop).toBe(180)
  })
})

describe('自定义比较', () => {
  const id = '0123456789abcdef0123456789abcdef01234567'
  const history = {
    branches: ['main'], branch: 'main', hasMore: false,
    commits: [{ id, subject: '固定版本', author: 'Tester', date: '2026-01-01T00:00:00Z' }],
  }

  it('临时标签替换与固定标签互不干扰，刷新淘汰当前文件时不自动跳转', async () => {
    const user = userEvent.setup()
    let changes = CHANGES
    const calls = mockFetch(url => url.pathname === '/api/docks/git-status'
      ? jsonResponse(200, gitStatus({ changes, pendingCount: changes.length })) : standardHandler(url))
    render(<App />)
    await openChanges(user)
    const requests = () => calls.filter(url => url.pathname === '/api/docks/diff').map(url => url.searchParams.get('path'))
    expect(requests()).toEqual([])
    await user.click(screen.getByTestId('change:src/modified.txt'))
    await screen.findByTestId('diff-view')
    await user.click(screen.getByRole('button', { name: '固定 src/modified.txt' }))
    const detail = screen.getByTestId('changes-detail')
    detail.scrollTop = 92
    fireEvent.scroll(detail)
    await user.click(screen.getByTestId('change:src/gone.txt'))
    await screen.findByTestId('diff-view')
    expect(screen.queryByRole('button', { name: '打开文件' })).toBeNull()
    await user.click(screen.getByTestId('change:src/added.txt'))
    await screen.findByTestId('diff-view')
    expect(screen.queryByRole('tab', { name: 'src/gone.txt' })).toBeNull()
    await user.click(screen.getByRole('tab', { name: 'src/modified.txt' }))
    await screen.findByTestId('diff-view')
    expect(detail.scrollTop).toBe(92)
    expect(requests()).toEqual(['src/modified.txt', 'src/gone.txt', 'src/added.txt', 'src/modified.txt'])
    changes = CHANGES.filter(change => change.path !== 'src/modified.txt')
    await user.click(screen.getByTestId('browser-refresh'))
    expect(await screen.findByTestId('diff-placeholder')).toBeVisible()
    expect(screen.queryByRole('tab', { name: 'src/modified.txt' })).toBeNull()
    expect(screen.getByRole('tab', { name: 'src/added.txt' })).toHaveAttribute('aria-selected', 'false')
    await user.click(screen.getByRole('button', { name: '关闭 src/added.txt' }))
    expect(screen.queryByRole('tab', { name: 'src/added.txt' })).toBeNull()
  })

  it('历史差异打开的是当前文件，文件浏览查看变更始终恢复默认比较', async () => {
    const user = userEvent.setup()
    const calls = mockFetch(url => {
      if (url.pathname === '/api/docks/git-history') return jsonResponse(200, history)
      if (url.pathname === '/api/docks/git-compare') return jsonResponse(200, { changes: [CHANGES[3]], head: null })
      return standardHandler(url)
    })
    render(<App />)
    await openChanges(user)
    await user.click(screen.getByRole('button', { name: /^源/ }))
    await user.click(await screen.findByText('固定版本'))
    await user.click(await screen.findByTestId('change:src/modified.txt'))
    await user.click(await screen.findByRole('button', { name: '打开工作树文件' }))
    expect(await screen.findByTestId('file-path')).toHaveTextContent('src/modified.txt')
    await user.click(screen.getByTestId('browser-view-changes'))
    expect(screen.queryByTestId('commit-bar')).toBeNull()
    await user.click(screen.getByTestId('browser-view-browse'))
    await user.click(screen.getByRole('button', { name: '查看变更' }))
    expect(await screen.findByTestId('diff-path')).toHaveTextContent('src/modified.txt')
    expect(screen.getByTestId('commit-bar')).toBeVisible()
    expect(calls.filter(url => url.pathname === '/api/docks/diff').map(url => url.searchParams.get('source'))).toEqual([id, null])
  })

  it('固定当前 HEAD 也只读，恢复默认后迟到的比较响应不能替换待提交文件', async () => {
    const user = userEvent.setup()
    const { promise: pending, resolve: finish } = Promise.withResolvers<Response>()
    mockFetch(url => {
      if (url.pathname === '/api/docks/git-status') return jsonResponse(200, gitStatus({ head: id }))
      if (url.pathname === '/api/docks/git-history') return jsonResponse(200, history)
      if (url.pathname === '/api/docks/git-compare') return pending
      return standardHandler(url)
    })
    render(<App />)
    await openChanges(user)
    await user.click(screen.getByTestId('change:src/modified.txt'))
    await screen.findByTestId('diff-pane')
    await user.click(screen.getByRole('button', { name: /^源/ }))
    await user.click(await screen.findByText('固定版本'))
    expect(screen.queryByTestId('diff-pane')).toBeNull()
    expect(screen.queryByTestId('commit-bar')).toBeNull()
    expect(screen.getByTestId('browser-view-changes')).not.toHaveTextContent('（0）')
    await user.click(screen.getByRole('button', { name: '恢复默认' }))
    finish(jsonResponse(200, { changes: [], head: null }))
    await user.click(screen.getByTestId('change:src/modified.txt'))
    await screen.findByTestId('diff-pane')
    expect(screen.getByTestId('browser-view-changes')).toHaveTextContent('变更（7）')
    expect(screen.getByTestId('commit-bar')).toBeVisible()
  })

  it('点击时固定 HEAD 和父提交，返回默认后才跟随最新提交，工作树仍展示最终内容', async () => {
    const user = userEvent.setup()
    const next = 'a'.repeat(40)
    const path = 'src/modified.txt'
    let head = id
    let local = 'local version'
    mockFetch(url => {
      if (url.pathname === '/api/docks/git-status') return jsonResponse(200, gitStatus({ head, reviewToken: head + local }))
      if (url.pathname === '/api/docks/git-history') return jsonResponse(200, history)
      if (url.pathname === '/api/docks/git-revision') return jsonResponse(200, {
        id: url.searchParams.get('id') === 'HEAD' ? head : url.searchParams.get('id'), parent: id,
      })
      if (url.pathname === '/api/docks/git-records') return jsonResponse(200, {
        total: 1, commits: [{ ...history.commits[0], id: next, parents: [id], subject: '新提交', body: '完整正文' }],
      })
      const source = url.searchParams.get('source')
      const target = url.searchParams.get('target') === 'worktree' ? local : url.searchParams.get('target')
      if (url.pathname === '/api/docks/git-compare') return jsonResponse(200, {
        changes: source === target ? [] : [{ path, kind: 'modified' }],
      })
      if (url.pathname === '/api/docks/diff') return jsonResponse(200, {
        dock: DOCK, path, old: TEXT(source!), new: TEXT(target!), complete: true,
      })
      return standardHandler(url)
    })
    render(<App />)
    await openChanges(user)
    const choose = async (side: RegExp, option: string) => {
      await user.click(screen.getByRole('button', { name: side }))
      const dialog = within(screen.getByRole('dialog'))
      await user.click(await dialog.findByText(option))
    }
    const returnToDock = async () => {
      await user.click(screen.getByTestId('tab-agent'))
      await user.click(screen.getByTestId('tab-files'))
    }
    await user.click(screen.getByRole('button', { name: /^目标/ }))
    head = next
    await user.click(within(screen.getByRole('dialog')).getByText('HEAD'))
    await screen.findByText('完整正文')
    expect(screen.queryByRole('button', { name: '预览 新提交' })).toBeNull()
    head = 'b'.repeat(40)
    local = 'updated file'
    await returnToDock()
    await user.click(await screen.findByTestId(`change:${path}`))
    expect(await screen.findByTestId('diff-old-removed')).toHaveTextContent(id)
    expect(screen.getByTestId('diff-new-added')).toHaveTextContent(next)
    await choose(/^源/, 'HEAD')
    await user.click(await screen.findByTestId(`change:${path}`))
    expect(await screen.findByTestId('diff-old-removed')).toHaveTextContent(head)
    await choose(/^目标/, '当前工作树')
    expect(await screen.findByTestId('commit-bar')).toBeVisible()
    expect(screen.getByRole('button', { name: /^源/ })).toHaveTextContent(head.slice(0, 8))
    await choose(/^源/, '固定版本')
    await user.click(await screen.findByTestId(`change:${path}`))
    expect(await screen.findByTestId('diff-new-added')).toHaveTextContent(local)
    local = 'final version'
    await returnToDock()
    await waitFor(() => expect(screen.getByTestId('diff-new-added')).toHaveTextContent(local))
    expect(screen.getByTestId('diff-old-removed')).toHaveTextContent(id)
    await choose(/^源/, 'HEAD')
    expect(await screen.findByTestId('commit-bar')).toBeVisible()
  })

  it('记录读取失败不影响空差异，重试后可向上翻页、预览和重置比较', async () => {
    const user = userEvent.setup()
    const records = Array.from({ length: 21 }, (_, index) => ({
      ...history.commits[0], id: (index + 1).toString(16).padStart(40, '0'),
      parents: [index === 0 ? id : index.toString(16).padStart(40, '0')],
      subject: `版本 ${index + 1}`, body: '',
    }))
    const last = records[20]
    const response = Promise.withResolvers<Response>()
    let fail = true
    mockFetch(url => {
      if (url.pathname === '/api/docks/git-status') return jsonResponse(200, gitStatus({ head: last.id }))
      if (url.pathname === '/api/docks/git-history') return jsonResponse(200, history)
      if (url.pathname === '/api/docks/git-revision') return jsonResponse(200, { id: last.id, parent: last.parents[0] })
      if (url.pathname === '/api/docks/git-compare') return jsonResponse(200, { changes: [] })
      if (url.pathname === '/api/docks/git-records') {
        if (url.searchParams.get('source') !== id) return jsonResponse(200, { commits: [last], total: 1 })
        if (fail) return response.promise
        const end = records.length - Number(url.searchParams.get('offset'))
        return jsonResponse(200, { commits: records.slice(Math.max(0, end - 20), end), total: records.length })
      }
      return standardHandler(url)
    })
    render(<App />)
    await openChanges(user)
    await user.click(screen.getByRole('button', { name: /^目标/ }))
    await user.click(within(screen.getByRole('dialog')).getByText('HEAD'))
    await screen.findByText('版本 21')
    await user.click(screen.getByRole('button', { name: /^源/ }))
    await user.click(await screen.findByText('固定版本'))
    expect(await screen.findByText(/正在读取提交记录/)).toBeVisible()
    expect(await screen.findByTestId('changes-empty')).toBeVisible()
    response.resolve(jsonResponse(500, { code: 'git-command-failed', message: '读取历史超时' }))
    expect(await screen.findByText('读取历史超时')).toBeVisible()
    fail = false
    await user.click(screen.getByRole('button', { name: '重试' }))
    const older = await screen.findByRole('button', { name: '加载更早的提交记录' })
    expect(screen.queryByText('版本 1')).toBeNull()
    await user.click(older)
    await user.click(await screen.findByRole('button', { name: '预览 版本 1' }))
    const toggle = screen.getByRole('button', { name: '提交记录' })
    await user.click(toggle)
    expect(screen.getByRole('button', { name: '返回整体比较' })).toBeVisible()
    await user.click(screen.getByRole('button', { name: /^目标/ }))
    await user.click(within(screen.getByRole('dialog')).getByText('HEAD'))
    expect(screen.queryByRole('button', { name: '返回整体比较' })).toBeNull()
    const reset = screen.getByRole('button', { name: '提交记录' })
    expect(reset).toHaveAttribute('aria-expanded', 'false')
    await user.click(reset)
    expect(await screen.findByText('版本 21')).toBeVisible()
    expect(screen.queryByText('版本 1')).toBeNull()
  })

  it('选中版本失效时保留选择器，不把失败显示成零差异', async () => {
    const user = userEvent.setup()
    let deleted = false
    mockFetch(url => {
      if (url.pathname === '/api/docks/git-history') return jsonResponse(200, history)
      if (url.pathname === '/api/docks/git-compare') return deleted
        ? jsonResponse(400, { code: 'invalid-revision', message: '所选提交已不在本地分支历史中。' })
        : jsonResponse(200, { changes: [CHANGES[0]], head: null })
      return standardHandler(url)
    })
    render(<App />)
    await openChanges(user)
    await user.click(screen.getByRole('button', { name: /^源/ }))
    await user.click(await screen.findByText('固定版本'))
    await user.click(await screen.findByTestId('change:src/added.txt'))
    await screen.findByTestId('diff-pane')
    deleted = true
    await user.click(screen.getByTestId('browser-refresh'))
    await screen.findByText('所选提交已不在本地分支历史中。')
    expect(screen.queryByTestId('diff-pane')).toBeNull()
    expect(screen.queryByTestId('changes-empty')).toBeNull()
    expect(screen.getByTestId('browser-view-changes')).toHaveTextContent(/^变更$/)
    await user.click(screen.getByRole('button', { name: '恢复默认' }))
    expect(screen.getByTestId('change-list')).toBeVisible()
  })
})

describe('窄屏变更审查：统一 diff 与明确返回', () => {
  beforeEach(() => {
    Object.defineProperty(window, 'innerWidth', { configurable: true, value: 390 })
  })

  it('默认在列表中进入统一 diff，返回后恢复列表滚动位置', async () => {
    const user = userEvent.setup()
    mockFetch(standardHandler)

    render(<App />)
    await openChanges(user)

    expect(screen.getByTestId('changes-mobile')).toBeVisible()
    expect(screen.queryByTestId('diff-view')).toBeNull()
    await user.click(screen.getByRole('button', { name: '列表' }))

    const list = screen.getByTestId('changes-list-scroll')
    list.scrollTop = 320
    fireEvent.scroll(list)

    await user.click(screen.getByTestId('change:src/modified.txt'))
    const diff = await screen.findByTestId('diff-view')
    expect(diff).toHaveAttribute('data-mode', 'unified')
    expect(screen.getAllByTestId('diff-row-removed')[0]).toHaveTextContent('beta')
    expect(screen.getAllByTestId('diff-row-added')[0]).toHaveTextContent('BETA')
    expect(screen.getByTestId('back-to-changes-list')).toBeVisible()

    await user.click(screen.getByTestId('back-to-changes-list'))
    const restored = await screen.findByTestId('changes-list-scroll')
    expect(restored).toBeVisible()
    expect(restored.scrollTop).toBe(320)
    expect(screen.queryByTestId('diff-view')).toBeNull()
    expect(screen.getByRole('button', { name: '列表' })).toHaveAttribute('aria-pressed', 'true')
  })

  it('窄屏下超限/二进制仍可见并显示限制说明', async () => {
    const user = userEvent.setup()
    mockFetch(standardHandler)

    render(<App />)
    await openChanges(user)

    await user.click(screen.getByTestId('change:src/too-large.txt'))
    const unavailable = await screen.findByTestId('diff-unavailable')
    expect(unavailable).toHaveTextContent('2048')
    expect(unavailable).toHaveTextContent('1024')
    expect(screen.queryByTestId('diff-view')).toBeNull()

    const back = screen.getByTestId('back-to-changes-list')
    await user.click(back)
    const list = await screen.findByTestId('changes-list-scroll')
    expect(within(list).getByTestId('change:src/too-large.txt')).toBeVisible()
    expect(within(list).getByTestId('change:src/binary.txt')).toBeVisible()
  })
})
