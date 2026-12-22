import { expect, test } from '@playwright/test'
import { startServer } from '../../support/support'
import { blockHistoryReads } from '../../support/history'

// S1/P21: a fresh read after a previously successful view must show failure,
// never an empty collection or old rows presented as freshly read history.
test('history read failure is visible and cannot impersonate a fresh successful read', async ({ page }) => {
  const server = await startServer()
  try {
    const registered = await fetch(`${server.baseURL}/api/sessions/events`, {
      method: 'POST', headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ sessionId: 'browser-preserved-native-id', kind: 'register', data: { cwd: 'C:/literal/browser', sessionName: 'Preserved conversation', harness: 'pi', forkSources: [{ kind: 'root', sessionId: 'browser-preserved-native-id' }] } }),
    })
    expect(registered.status).toBe(200)
    await page.goto(server.baseURL)
    await page.getByRole('tab', { name: 'agent', exact: true }).click()
    await page.getByRole('button', { name: '查看 Agent 历史' }).click()
    await expect(page.getByRole('cell', { name: 'Preserved conversation', exact: true })).toBeVisible()
    await page.getByRole('button', { name: '查看当前会话' }).click()
    const restoreReads = blockHistoryReads(server)
    const failedRead = page.waitForResponse(response => response.url().includes('/api/agents/history'))
    await page.getByRole('button', { name: '查看 Agent 历史' }).click()
    expect((await failedRead).status()).toBe(500)
    await expect(page.getByRole('alert')).toContainText('读取 Agent 历史失败')
    await expect(page.getByText('尚无 Agent 历史', { exact: false })).toHaveCount(0)
    await expect(page.getByRole('cell', { name: 'Preserved conversation', exact: true })).toHaveCount(0)
    await page.screenshot({ path: test.info().outputPath('history-read-failed.png'), fullPage: true })
    restoreReads()
    await page.getByRole('button', { name: '查看当前会话' }).click()
    await page.getByRole('button', { name: '查看 Agent 历史' }).click()
    await expect(page.getByRole('cell', { name: 'Preserved conversation', exact: true })).toBeVisible()
    await expect(page.getByRole('alert')).toHaveCount(0)
  } finally {
    await server.cleanup()
  }
})
