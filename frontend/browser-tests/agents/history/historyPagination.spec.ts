import { expect, test, type Page } from '@playwright/test'
import { appendFileSync } from 'node:fs'
import { postAsAgent, registerAgent, startServer, type E2EServer } from '../../support/support'
import { blockHistoryReads, historyAgent, seedConsoleHistory } from '../../support/history'
import { clickMainTab } from '../../support/ui'

// Approved seams: S1 real delivered browser and S2 independent HTTP client.
// Disk fixtures are time-boundary inputs, not an assertion side channel.
let server: E2EServer | null = null
test.afterEach(async () => { await server?.cleanup(); server = null })

function conversations(count: number) {
  return Array.from({ length: count }, (_, i) => historyAgent({
    sessionId: `native-${String(i + 1).padStart(3, '0')}`,
    sessionName: `Conversation ${i + 1}`,
    harness: 'omp', cwd: 'C:/project/' + 'long-directory-'.repeat(18),
    firstRecordedAt: 946684800000 + (i + 1) * 1000,
  }, { title: `Conversation ${i + 1}` }))
}

async function register(sessionId: string, sessionName: string) {
  return registerAgent(server!, sessionId, { cwd: 'C:/updated', sessionName, harness: 'omp' })
}

function pager(page: Page, position: '顶部' | '底部' = '顶部') {
  return page.getByRole('navigation', { name: '历史分页（' + position + '）', exact: true })
}

async function names(page: Page, expected: string[]) {
  await expect(page.locator('.history-table tbody tr td:first-child')).toHaveText(expected)
}
const range = (high: number, low: number) => Array.from({ length: high - low + 1 }, (_, i) => `Conversation ${high - i}`)

// P12/P13: 123 known distinct first times require exact 50/50/23 pages and
// functional first/last/previous/next controls. A client-side truncated list or
// decorative navigation fails exact row contents on a real delivered page.
for (const viewport of [{ width: 1280, height: 900 }, { width: 390, height: 844 }]) {
  test(`history navigates exact pages with long content at ${viewport.width}px`, async ({ browser }) => {
    server = await startServer({ history: conversations(123) })
    const context = await browser.newContext({ viewport, isMobile: viewport.width < 600, hasTouch: viewport.width < 600 })
    try {
      const page = await context.newPage()
      await page.goto(server.baseURL)
      await clickMainTab(page, 'agent')
      await expect(page.getByRole('heading', { name: '当前会话', exact: true })).toBeVisible()
      await page.getByRole('button', { name: '查看 Agent 历史' }).click()
      await names(page, range(123, 74))
      await expect(pager(page).getByRole('button', { name: '首页', exact: true })).toBeDisabled()
      await expect(pager(page).getByRole('button', { name: '上一页', exact: true })).toBeDisabled()
      const bottom = pager(page, '底部')
      const history = page.getByRole('region', { name: 'Agent 历史', exact: true })
      const firstName = history.locator('tbody tr td:first-child').first()
      await expect(bottom).not.toBeInViewport()
      await bottom.scrollIntoViewIfNeeded()
      await expect(history.locator('tbody tr').last()).toBeInViewport()
      await expect(bottom.getByRole('button', { name: '上一页' })).toBeDisabled()
      const next = bottom.getByRole('button', { name: '下一页' })
      if (viewport.width < 600) await next.tap()
      else await next.press('Enter')
      await names(page, range(73, 24))
      await expect(history).toBeFocused()
      await expect(firstName).toBeInViewport()
      for (const nav of [pager(page), bottom]) {
        await expect(nav.getByText('第 2 / 3 页 · 共 123 条', { exact: true })).toBeVisible()
      }
      await pager(page).getByRole('button', { name: '上一页', exact: true }).click()
      await names(page, range(123, 74))
      await pager(page).getByRole('button', { name: '末页', exact: true }).click()
      await names(page, range(23, 1))
      await expect(pager(page).getByRole('button', { name: '下一页', exact: true })).toBeDisabled()
      await expect(pager(page).getByRole('button', { name: '末页', exact: true })).toBeDisabled()
      await expect(bottom.getByRole('button', { name: '下一页' })).toBeDisabled()
      await bottom.getByRole('button', { name: '首页', exact: true }).click()
      await names(page, range(123, 74))
      await expect(firstName).toBeInViewport()
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
      const geometry = await page.locator('.history-table tbody tr').first().evaluate((row) => Array.from(row.querySelectorAll('td')).map((cell) => ({ x: cell.getBoundingClientRect().x, y: cell.getBoundingClientRect().y, fits: cell.scrollWidth <= cell.clientWidth + 1 })))
      expect(geometry.every((cell) => cell.fits)).toBe(true)
      if (viewport.width < 600) expect(geometry[2].y).toBeGreaterThan(geometry[0].y)
      else expect(geometry[2].x).toBeGreaterThan(geometry[0].x)
      await bottom.scrollIntoViewIfNeeded()
      await page.screenshot({ path: test.info().outputPath(`pagination-${viewport.width}.png`) })
    } finally { await context.close() }
  })
}

// A match outside the first page must bring its entire Agent into the filtered pages.
test('Agent search waits for composition and pages whole groups across the catalog', { tag: '@time-contract' }, async ({ page }) => {
  const history = conversations(123)
  for (const record of history.slice(1, 51)) record.memo = 'Check %_ reference'
  history[51].memo = 'Check AX reference'
  history.push(historyAgent({
    sessionId: 'matching-fork', harness: 'omp', sessionName: 'Edited branch',
    launchTitle: 'Check %_ reference', firstRecordedAt: history[0].firstRecordedAt + 1,
  }, { agentId: history[0].agentId }))
  server = await startServer({ history })
  const reads: URL[] = []
  page.on('request', request => {
    const url = new URL(request.url())
    if (url.pathname === '/api/agents/history') reads.push(url)
  })
  await page.goto(server.baseURL)
  await page.getByRole('tab', { name: 'agent', exact: true }).click()
  await page.getByRole('button', { name: '查看 Agent 历史' }).click()
  await names(page, range(123, 74))
  await pager(page).getByRole('button', { name: '下一页' }).click()
  await names(page, range(73, 24))
  const search = page.getByRole('searchbox', { name: '搜索历史' })
  const before = reads.length
  await search.dispatchEvent('compositionstart')
  await search.fill('check')
  await page.waitForTimeout(500)
  expect(reads).toHaveLength(before)
  await search.fill('  cHeCk %_  ')
  await search.dispatchEvent('compositionend')
  await names(page, range(51, 2))
  await expect(pager(page)).toContainText('第 1 / 2 页 · 共 51 条')
  await pager(page).getByRole('button', { name: '下一页' }).click()
  await names(page, ['Conversation 1'])
  await expect(pager(page)).toContainText('第 2 / 2 页 · 共 51 条')
  const branches = page.getByRole('table', { name: 'Agent 历史目录' }).getByRole('listitem')
  await expect(branches).toHaveCount(2)
  for (const name of ['Conversation 1', 'Edited branch']) await expect(branches.filter({ hasText: name })).toBeVisible()
  expect(reads.slice(before).map(url => [url.searchParams.get('page'), url.searchParams.get('q')])).toEqual([
    ['1', 'cHeCk %_'], ['2', 'cHeCk %_'],
  ])
  await search.fill('native-001')
  await expect(page.getByText('没有匹配的历史。请更换关键词。', { exact: true })).toBeVisible()
  await expect(page.getByRole('table', { name: 'Agent 历史目录' })).toHaveCount(0)
  await page.getByRole('button', { name: '清空搜索' }).click()
  await expect(search).toHaveValue('')
  await names(page, range(123, 74))
  await expect(pager(page)).toContainText('第 1 / 3 页 · 共 123 条')
})

for (const width of [1280, 390]) {
  test(`console pages the full set of matches and returns to the top at ${width}px`, async ({ page }) => {
    server = await startServer()
    appendFileSync(server.localConfigPath, "\n[core.agent.pi-durable]\nauth_file = 'auth.json'\n")
    await server.restart()
    const midnight = await page.evaluate(() => new Date(2000, 0, 1).getTime())
    const longTitle = 'Report 0 Review %_ ' + 'longTitle'.repeat(16)
    const records = Array.from({ length: 101 }, (_, index) => ({
      agentId: index.toString(16).padStart(32, '0'), name: index === 0 ? longTitle : `Report ${index} Review ${index % 2 ? 'AX' : '%_'}`,
      purpose: index === 0 ? 'chief' as const : index === 2 ? 'manager' as const : null,
      dockId: 'dock-only', firstRecordedAt: midnight - index * 1000,
    }))
    seedConsoleHistory(server, records)
    const reads: URL[] = []
    const transcripts: string[] = []
    page.on('request', request => {
      const url = new URL(request.url())
      if (url.pathname === '/api/agents/console/history') reads.push(url)
      if (url.pathname.startsWith('/api/agents/console/history/')) transcripts.push(url.pathname)
    })
    await page.setViewportSize({ width, height: 844 })
    await page.goto(server.baseURL)
    const consoleTab = page.getByRole('tab', { name: 'console', exact: true })
    await consoleTab.click()
    await expect(consoleTab).toHaveAttribute('aria-selected', 'true')
    await page.getByRole('tab', { name: '历史', exact: true }).click()
    const history = page.getByRole('region', { name: 'Console 历史' })
    const search = history.getByRole('searchbox', { name: '查找历史' })
    const bottom = pager(page, '底部')
    const filters = history.getByRole('group', { name: '会话用途' })
    const all = filters.getByRole('button', { name: '全部' })
    const rows = history.getByRole('list', { name: '历史 Agent' }).getByRole('listitem')
    const titles = rows.locator('.console-history-title')
    await expect(rows).toHaveCount(50)
    await expect(all).toHaveAttribute('aria-pressed', 'true')
    await expect(history.getByRole('heading', { level: 3 })).toHaveText(['2000年1月1日', '1999年12月31日'])
    await expect(rows.first().locator('time')).toHaveText('00:00')
    await expect(rows.nth(1).locator('time')).toHaveText('23:59')
    const title = titles.first()
    const resume = rows.first().getByRole('button', { name: `Resume ${longTitle}`, exact: true })
    await expect(title).toHaveText(longTitle)
    await expect(resume).toBeInViewport()
    const fullyWrapped = () => title.evaluate(element => {
      const range = document.createRange()
      range.selectNodeContents(element)
      return range.getClientRects().length > 1 && element.scrollWidth <= element.clientWidth && element.scrollHeight <= element.clientHeight
    })
    if (width === 1280) {
      await expect(title).toHaveCSS('text-overflow', 'ellipsis')
      expect(await title.evaluate(element => element.scrollWidth > element.clientWidth)).toBe(true)
      await title.hover()
      await expect.poll(fullyWrapped).toBe(true)
      await search.hover()
      await expect.poll(fullyWrapped).toBe(false)
      await rows.nth(1).getByRole('button', { name: '新增备注' }).focus()
      await page.keyboard.press('Shift+Tab')
      await expect(resume).toBeFocused()
    }
    await expect.poll(fullyWrapped).toBe(true)
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
    await expect(bottom).not.toBeInViewport()
    await bottom.getByRole('button', { name: '末页' }).click()
    await expect(history).toBeFocused()
    await expect(pager(page)).toContainText('第 3 / 3 页 · 共 101 条')
    await expect(titles).toHaveText('Report 100 Review %_')
    await expect(search).toBeInViewport()
    await search.fill('  rEvIeW %_  ')
    await expect(rows).toHaveCount(50)
    await expect(titles.last()).toHaveText('Report 98 Review %_')
    await expect(bottom).toContainText('第 1 / 2 页 · 共 51 条')
    await bottom.getByRole('button', { name: '下一页' }).click()
    await expect(rows).toHaveCount(1)
    await expect(titles).toHaveText('Report 100 Review %_')
    await expect(rows).toBeInViewport()
    await expect(search).toHaveValue('  rEvIeW %_  ')
    await expect(pager(page)).toContainText('第 2 / 2 页 · 共 51 条')
    expect(reads.map(url => [url.searchParams.get('page'), url.searchParams.get('q')])).toEqual([
      ['1', null], ['3', null], ['1', 'rEvIeW %_'], ['2', 'rEvIeW %_'],
    ])
    await page.screenshot({ path: test.info().outputPath(`console-pagination-${width}.png`) })
    await pager(page).getByRole('button', { name: '上一页' }).click()
    await expect(titles.first()).toHaveText(longTitle)
    await expect(rows.first()).toBeInViewport()

    for (const [label, purpose, expected] of [
      ['Chief', 'chief', [longTitle]],
      ['Map', 'manager', ['Report 2 Review %_']],
      ['Chat', 'normal', Array.from({ length: 49 }, (_, i) => `Report ${4 + 2 * i} Review %_`)],
    ] as const) {
      const filter = filters.getByRole('button', { name: label, exact: true })
      await filter.click()
      await expect(filter).toHaveAttribute('aria-pressed', 'true')
      await expect(filters.getByRole('button', { pressed: true })).toHaveCount(1)
      await expect(titles).toHaveText([...expected])
      await expect(rows.first().getByText(label, { exact: true })).toBeVisible()
      await expect(search).toHaveValue('  rEvIeW %_  ')
      expect(reads.at(-1)?.searchParams.get('purpose')).toBe(purpose)
    }
    await history.getByRole('button', { name: '清空搜索' }).click()
    await expect(bottom).toContainText('第 1 / 2 页 · 共 99 条')
    await bottom.getByRole('button', { name: '下一页' }).click()
    await expect(pager(page)).toContainText('第 2 / 2 页 · 共 99 条')
    await expect(titles.first()).toHaveText('Report 52 Review %_')
    expect(reads.at(-1)?.searchParams.get('purpose')).toBe('normal')
    await all.click()
    await expect(all).toHaveAttribute('aria-pressed', 'true')
    await expect(bottom).toContainText('第 1 / 3 页 · 共 101 条')
    expect(reads.at(-1)?.searchParams.has('purpose')).toBe(false)
    for (const excluded of [records[100].dockId, records[100].agentId]) {
      await search.fill(excluded)
      await expect(history.getByText('没有匹配的历史。试试其他名称、备注或用途。')).toBeVisible()
      await expect(history.getByRole('navigation')).toHaveCount(0)
      await expect(rows).toHaveCount(0)
      await history.getByRole('button', { name: '清空搜索' }).click()
      await expect(search).toBeFocused()
      await expect(bottom).toContainText('第 1 / 3 页 · 共 101 条')
      await expect(titles.last()).toHaveText('Report 49 Review AX')
    }
    expect(transcripts).toEqual([])
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
  })
}

// P16: a registration refreshes the current page once. Status changes and maintenance must not poll history.
test('history follows membership changes without polling and reopens with fresh durable results', { tag: '@time-contract' }, async ({ page }) => {
  server = await startServer({ history: conversations(123) })
  const reads: string[] = []
  page.on('request', (request) => { if (new URL(request.url()).pathname === '/api/agents/history') reads.push(request.url()) })
  await page.goto(server.baseURL)
  await page.getByRole('tab', { name: 'agent', exact: true }).click()
  await expect(page.getByRole('heading', { name: '当前会话', exact: true })).toBeVisible()
  expect(reads).toHaveLength(0)
  await page.getByRole('button', { name: '查看 Agent 历史' }).click()
  await names(page, range(123, 74))
  expect(reads).toHaveLength(1)
  const arrival = await register('new-independent-arrival', 'New independent arrival')
  await names(page, ['New independent arrival', ...range(123, 75)])
  expect(reads).toHaveLength(2)
  const status = await postAsAgent(server, '/api/sessions/events', arrival, { kind: 'state', data: { value: 'working' } })
  expect(status.status).toBe(200)
  // Observe beyond the 5s maintenance cadence to catch unintended polling.
  await page.waitForTimeout(6100)
  await names(page, ['New independent arrival', ...range(123, 75)])
  expect(reads).toHaveLength(2)
  await pager(page).getByRole('button', { name: '下一页', exact: true }).click()
  await names(page, range(74, 25))
  expect(reads).toHaveLength(3)
  await pager(page).getByRole('button', { name: '上一页', exact: true }).click()
  await names(page, ['New independent arrival', ...range(123, 75)])
  await pager(page).getByRole('button', { name: '末页', exact: true }).click()
  await names(page, range(24, 1))
  await page.getByRole('button', { name: '查看当前会话' }).click()
  await register('new-after-exit', 'Added after exit')
  await page.getByRole('button', { name: '查看 Agent 历史' }).click()
  await names(page, ['Added after exit', 'New independent arrival', ...range(123, 76)])
  await page.reload()
  await expect(page.getByRole('tab', { name: 'task', exact: true })).toHaveAttribute('aria-selected', 'true')
  await page.getByRole('tab', { name: 'agent', exact: true }).click()
  await expect(page.getByRole('heading', { name: '当前会话', exact: true })).toBeVisible()
  await expect(page.getByRole('region', { name: 'Agent 历史' })).toHaveCount(0)
})

// P13 boundary UI: exact content, no phantom next page for empty/full data,
// and precisely one row on the 51st-record page.
for (const count of [0, 1, 50, 51]) {
  test(`history boundary ${count} has truthful navigation`, async ({ page }) => {
    server = await startServer({ history: conversations(count) })
    await page.goto(server.baseURL)
    await page.getByRole('tab', { name: 'agent', exact: true }).click()
    await page.getByRole('button', { name: '查看 Agent 历史' }).click()
    if (count === 0) {
      await expect(page.getByText('尚无 Agent 历史。已登记的会话会收录在这里。', { exact: true })).toBeVisible()
      await expect(page.locator('.history-table')).toHaveCount(0)
    } else await names(page, range(count, count === 51 ? 2 : 1))
    await expect(pager(page).getByRole('button', { name: '首页', exact: true })).toBeDisabled()
    await expect(pager(page).getByRole('button', { name: '上一页', exact: true })).toBeDisabled()
    const next = pager(page).getByRole('button', { name: '下一页', exact: true })
    if (count < 51) {
      await expect(pager(page, '底部')).toHaveCount(0)
      await expect(next).toBeDisabled()
      await expect(pager(page).getByRole('button', { name: '末页', exact: true })).toBeDisabled()
    } else {
      await pager(page, '底部').getByRole('button', { name: '下一页' }).click()
      await names(page, ['Conversation 1'])
      await expect(pager(page, '底部')).toContainText('第 2 / 2 页 · 共 51 条')
      await expect(next).toBeDisabled()
      await pager(page).getByRole('button', { name: '上一页', exact: true }).click()
      await names(page, range(51, 2))
    }
  })
}

test('a history deep link bypasses paging and can reopen the full catalog', async ({ page }) => {
  server = await startServer({ history: conversations(51) })
  await page.goto(server.baseURL + '/#agent/history/agent-native-001')
  await names(page, ['Conversation 1'])
  await expect(page.getByRole('navigation', { name: '历史分页' })).toHaveCount(0)
  await expect(page.getByRole('searchbox', { name: '搜索历史' })).toHaveCount(0)
  await page.getByRole('button', { name: '查看当前会话' }).click()
  await page.getByRole('button', { name: '查看 Agent 历史' }).click()
  await names(page, range(51, 2))
  await expect(pager(page, '底部')).toContainText('第 1 / 2 页 · 共 51 条')
})

// An unavailable SQLite table on the next page must not look empty or
// leave stale rows labelled as the new page. Recovery uses the existing toggle.
test('page read failure is explicit and never a fabricated empty page', async ({ page }) => {
  server = await startServer({ history: conversations(51) })
  await page.goto(server.baseURL)
  await page.getByRole('tab', { name: 'agent', exact: true }).click()
  await page.getByRole('button', { name: '查看 Agent 历史' }).click()
  await names(page, range(51, 2))
  const restoreReads = blockHistoryReads(server)
  await pager(page, '底部').getByRole('button', { name: '下一页', exact: true }).click()
  await expect(page.getByRole('alert')).toContainText('读取 Agent 历史失败')
  await expect(page.getByText('尚无 Agent 历史。已登记的会话会收录在这里。', { exact: true })).toHaveCount(0)
  await expect(page.locator('.history-table')).toHaveCount(0)
  await expect(page.getByRole('navigation', { name: '历史分页' })).toHaveCount(0)
  restoreReads()
  await page.getByRole('button', { name: '查看当前会话' }).click()
  await page.getByRole('button', { name: '查看 Agent 历史' }).click()
  await names(page, range(51, 2))
  await pager(page).getByRole('button', { name: '下一页', exact: true }).click()
  await names(page, ['Conversation 1'])
})
