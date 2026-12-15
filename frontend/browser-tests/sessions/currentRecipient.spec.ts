import { expect, test } from '@playwright/test'
import { postChatAgent, registerChat, startLoopbackHttpServer, startServer } from '../support/support'

// AH06: the packaged page must consume both the initial snapshot and live
// increments. A short round can change the sequence without changing state.
test('AH06 AH11 AH12 接入可投递性与轮次来自公开快照和增量，不探测或发送', async ({ page }) => {
  const server = await startServer({ safeShutdown: true })
  let requests = 0
  const receiver = await startLoopbackHttpServer((_request, response) => {
    requests++
    response.end()
  })
  try {
    const cwd = server.cwd
    const online = await registerChat(server, 'observed', { agentType: 'pi', cwd, sessionName: '仅上报' })
    const connected = await registerChat(server, 'receiver', {
      agentType: 'pi', cwd, sessionName: '接收方', inputPort: Number(new URL(receiver.baseURL).port),
      forkSources: [{ kind: 'fork', sessionId: 'receiver', parentSessionId: 'observed' }],
    })
    expect(connected.chatId).toBe(online.chatId)
    const report = async (kind: string, value: string, roundSequence: number) => {
      const response = await postChatAgent(server, '/api/sessions/events', connected, { kind, data: { value, roundSequence } })
      expect(response.status).toBe(200)
    }
    await report('state', 'idle', 0)
    const stream = page.waitForResponse(response => response.url() === `${server.baseURL}/api/sessions/events`)
    await page.goto(server.baseURL)
    await page.getByRole('tab', { name: 'chat', exact: true }).click()
    expect((await stream).headers()['content-type']).toContain('text/event-stream')
    const observer = page.getByTestId('session-card').filter({ hasText: '仅上报' })
    const card = page.getByTestId('session-card').filter({ hasText: '接收方' })
    await expect(observer.getByRole('img', { name: '在线' })).toBeVisible()
    await expect(observer.getByText('不可投递', { exact: true })).toBeVisible()
    await expect(card.getByText('可投递', { exact: true })).toBeVisible()
    await expect(card.getByText('空闲', { exact: true })).toBeVisible()
    await report('state', 'working', 1)
    await expect(card.getByText('工作中', { exact: true })).toBeVisible()
    await expect(card.getByText('1', { exact: true })).toBeVisible()
    await report('state', 'awaiting-input', 1)
    await expect(card.getByText('等待用户输入', { exact: true })).toBeVisible()
    await report('heartbeat', 'awaiting-input', 2)
    await expect(card.getByText('2', { exact: true })).toBeVisible()
    await report('heartbeat', 'awaiting-input', 2)
    await expect(observer.getByText('0', { exact: true })).toBeVisible()
    // Observe a later SSE event before judging the duplicate heartbeat.
    const update = await postChatAgent(server, '/api/sessions/events', online, {
      kind: 'state', data: { value: 'working', roundSequence: 1 },
    })
    expect(update.status).toBe(200)
    await expect(observer.getByText('工作中', { exact: true })).toBeVisible()
    await expect(observer.getByText('不可投递', { exact: true })).toBeVisible()
    await expect(observer.getByRole('img', { name: '在线' })).toBeVisible()
    await expect(card.getByText('2', { exact: true })).toBeVisible()
    await expect(card.getByText('等待用户输入', { exact: true })).toBeVisible()
    await expect(card.getByRole('textbox')).toHaveCount(0)
    await expect(card.getByRole('button', { name: /发送/ })).toHaveCount(0)
    expect(requests).toBe(0)
  } finally {
    await Promise.all([receiver.close(), server.cleanup()])
  }
})
