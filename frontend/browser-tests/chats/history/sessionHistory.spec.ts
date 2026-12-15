import { expect, test } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { historyCatalog, historyChat, registerChat, startServer, type E2EServer } from '../../support/support'

let server: E2EServer | null = null
test.afterEach(async () => { await server?.cleanup(); server = null })

// Approved S1/S2. P14/P15: a durable metadata directory, not a second status list.
// A plausible violation is a cosmetic triangle that leaves both panels present,
// or current-session cards reused with live status/actions. Real clicks and the
// metadata columns plus the explicit Resume action distinguish those errors. Long unbroken strings exercise actual wrapping.
for (const viewport of [{ width: 1280, height: 900 }, { width: 390, height: 844 }]) {
  test(`chat current/history are exclusive and readable at ${viewport.width}px`, async ({ page }) => {
    await page.setViewportSize(viewport)
    server = await startServer()
    const longName = 'Long native conversation name ' + '名称'.repeat(45)
    const longPath = 'C:/project/' + 'long-directory-'.repeat(16) + '/source'
    const workspaceId = 'workspace-' + 'stable-id-'.repeat(20)
    const file = path.join(path.dirname(server.configPath), 'session-history.json')
    fs.writeFileSync(file, JSON.stringify(historyCatalog([historyChat({ sessionId: 'history-unknown-full-session-id-not-a-prefix', agentType: 'unknown', firstRecordedAt: 1 })])))
    await registerChat(server, 'history-long-full-id', { cwd: longPath, originalWorkspaceId: workspaceId, sessionName: longName, agentType: 'omp', model: 'SECRET-MODEL', sessionFile: 'C:/private/native.jsonl' })
    await page.goto(server.baseURL)
    await page.getByRole('tab', { name: 'chat', exact: true }).click()
    await expect(page.getByTestId('session-board')).toBeVisible()
    await page.getByRole('button', { name: '查看历史会话' }).click()
    const history = page.getByRole('region', { name: '历史会话' })
    await expect(history).toBeVisible()
    await expect(page.getByRole('heading', { name: '历史会话', exact: true })).toBeVisible()
    await expect(page.getByTestId('session-board')).toHaveCount(0)
    const longRow = history.getByRole('row').filter({ hasText: longName })
    await expect(longRow.getByRole('cell').nth(0)).toHaveText(longName)
    await expect(longRow.getByRole('cell').nth(1)).toHaveText('omp')
    await expect(longRow.getByRole('cell').nth(2)).toHaveText('名称未记录')
    await expect(longRow).not.toContainText(workspaceId)
    await expect(longRow.getByRole('listitem')).toContainText(longPath)
    await expect(longRow.getByRole('cell').nth(3).locator('time')).toHaveAttribute('datetime', /\d{4}-\d{2}-\d{2}T/)
    await expect(longRow.getByRole('listitem').locator('time')).toHaveAttribute('datetime', /\d{4}-\d{2}-\d{2}T/)
    const missing = history.getByRole('row').filter({ hasText: 'chat-history-unknown-full-session-id-not-a-prefix' })
    await expect(missing.getByRole('cell').nth(0)).toHaveText('chat-history-unknown-full-session-id-not-a-prefix')
    await expect(missing.getByRole('cell').nth(1)).toHaveText('—')
    await expect(missing.getByRole('cell').nth(2)).toHaveText('未记录')
    await expect(missing.getByRole('button', { name: 'Resume' })).toBeDisabled()
    await expect(missing.getByRole('button', { name: 'Retro' })).toBeDisabled()
    const nativeFile = longRow.getByRole('listitem').getByText('C:/private/native.jsonl', { exact: true })
    await expect(nativeFile).toBeHidden()
    await longRow.getByText('会话详情', { exact: true }).click()
    await expect(nativeFile).toBeVisible()
    await expect(history).not.toContainText(/SECRET-MODEL|keepAlive|关机/)
    await expect(history.getByRole('table').getByRole('button', { name: 'Resume', exact: true })).toHaveCount(2)
    await expect(history.getByRole('navigation', { name: '历史分页' })).toHaveCount(1)
    await expect(history.getByRole('textbox')).toHaveCount(0)
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
    const rowGeometry = await longRow.evaluate((row) => {
      const cells = Array.from(row.querySelectorAll('td'))
      return cells.map((cell) => ({ x: cell.getBoundingClientRect().x, y: cell.getBoundingClientRect().y, scroll: cell.scrollWidth, width: cell.clientWidth, text: cell.textContent }))
    })
    expect(rowGeometry.every((cell) => cell.scroll <= cell.width + 1)).toBe(true)
    if (viewport.width < 600) expect(rowGeometry[1].y).toBeGreaterThan(rowGeometry[0].y)
    else expect(rowGeometry[1].x).toBeGreaterThan(rowGeometry[0].x)
    const historyColor = await page.getByTestId('chat-views').evaluate((element) => getComputedStyle(element).backgroundColor)
    await page.screenshot({ path: test.info().outputPath(`history-${viewport.width}.png`), fullPage: true })
    await page.getByRole('button', { name: '查看当前会话' }).click()
    await expect(page.getByRole('heading', { name: '当前会话', exact: true })).toBeVisible()
    await expect(page.getByTestId('session-board')).toBeVisible()
    await expect(history).toHaveCount(0)
    const currentColor = await page.getByTestId('chat-views').evaluate((element) => getComputedStyle(element).backgroundColor)
    expect(currentColor).not.toBe(historyColor)
  })
}

// P06: a real process restart, independent HTTP clients and two browser contexts
// distinguish server persistence from a browser cache or process-local list.
test('durable history survives refresh, browser closure and backend restart for independent device contexts', async ({ browser }) => {
  server = await startServer()
  const startedAt = Date.now()
  const one = await registerChat(server, 'durable-native-one-full-id', { cwd: 'C:/durable/one', sessionName: 'Durable one', agentType: 'pi' })
  const two = await registerChat(server, 'durable-native-two-full-id', { cwd: 'C:/durable/two', agentType: 'omp' })
  const first = await fetch(`${server.baseURL}/api/chats/history`).then((response) => response.json())
  // On Windows Node's wall clock can still show the previous tick when Rust
  // has already timestamped and persisted both records. Bound them by the next tick.
  const readAt = Date.now()
  await expect.poll(Date.now, { intervals: [1] }).toBeGreaterThan(readAt)
  const savedBy = Date.now()
  expect(first.sessions).toHaveLength(2)
  expect(first.sessions.find((row: { chatId: string }) => row.chatId === one.chatId)).toMatchObject({ chatId: one.chatId, records: [{ sessionId: 'durable-native-one-full-id', agentType: 'pi', sessionName: 'Durable one', cwd: 'C:/durable/one' }] })
  expect(first.sessions.find((row: { chatId: string }) => row.chatId === two.chatId)).toMatchObject({ chatId: two.chatId, records: [{ sessionId: 'durable-native-two-full-id', agentType: 'omp', sessionName: null, cwd: 'C:/durable/two' }] })
  for (const chat of first.sessions) { expect(chat.firstRecordedAt).toBeGreaterThanOrEqual(startedAt); expect(chat.firstRecordedAt).toBeLessThanOrEqual(savedBy) }
  const desktop = await browser.newContext({ viewport: { width: 1280, height: 900 } })
  try {
    const page = await desktop.newPage()
    await page.goto(server.baseURL)
    await page.getByRole('tab', { name: 'chat', exact: true }).click()
    await page.getByRole('button', { name: '查看历史会话' }).click()
    await expect(page.getByRole('row').filter({ hasText: 'Durable one' })).toBeVisible()
    await page.reload()
    await expect(page.getByRole('tab', { name: 'Orchestrate', exact: true })).toHaveAttribute('aria-selected', 'true')
    await page.getByRole('tab', { name: 'chat', exact: true }).click()
    await expect(page.getByRole('heading', { name: '当前会话', exact: true })).toBeVisible()
    await expect(page.getByRole('region', { name: '历史会话' })).toHaveCount(0)
  } finally { await desktop.close() }
  expect(await fetch(`${server.baseURL}/api/chats/history`).then((response) => response.json())).toEqual(first)
  await server.restart()
  expect(await fetch(`${server.baseURL}/api/chats/history`).then((response) => response.json())).toEqual(first)
  const mobile = await browser.newContext({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true })
  try {
    const reopened = await mobile.newPage()
    const url = server.baseURL
    test.info().annotations.push({ type: 'independent browser read', description: url })
    await reopened.goto(url)
    await expect(reopened.getByRole('tab', { name: 'Orchestrate', exact: true })).toHaveAttribute('aria-selected', 'true')
    await reopened.getByRole('tab', { name: 'chat', exact: true }).click()
    await expect(reopened.getByRole('heading', { name: '当前会话', exact: true })).toBeVisible()
    await expect(reopened.getByTestId('session-card')).toHaveCount(0)
    await reopened.getByRole('button', { name: '查看历史会话' }).click()
    const history = reopened.getByRole('region', { name: '历史会话' })
    await expect(history.getByRole('row')).toHaveCount(3)
    await expect(history.getByRole('row').filter({ hasText: 'Durable one' })).toBeVisible()
    await expect(history.getByRole('row').filter({ hasText: two.chatId })).toBeVisible()
    const readback = await reopened.request.get(`${url}/api/chats/history`)
    expect(readback.status()).toBe(200)
    expect(await readback.json()).toEqual(first)
    await reopened.reload()
    await expect(reopened.getByRole('tab', { name: 'Orchestrate', exact: true })).toHaveAttribute('aria-selected', 'true')
    await reopened.getByRole('tab', { name: 'chat', exact: true }).click()
    await expect(reopened.getByRole('heading', { name: '当前会话', exact: true })).toBeVisible()
    expect(await fetch(`${server.baseURL}/api/chats/history`).then((response) => response.json())).toEqual(first)
  } finally { await mobile.close() }
})
