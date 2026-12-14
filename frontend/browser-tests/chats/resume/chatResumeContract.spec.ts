import { expect, test } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { fixtureChatConnection, historyCatalog, historyChat, registerChat, retireChat, startServer, type E2EServer } from '../../support/support'

let server: E2EServer | null = null
test.afterEach(async () => { await server?.cleanup(); server = null })

// Approved S1/S2/S3; P21/P22. Independent old-format identities include a
// same-name/same-cwd decoy and the other agent. A resume writer or a register
// deduplicator keyed by display name would corrupt this literal set. Keep the
// real disk, shipped process restart, page and HTTP path in the exercised path;
// only the external Herdr environment is controlled. This is NOT H-Pi/H-OMP.
for (const kind of ['pi', 'omp'] as const) {
  // P22 cross-path regression from real Herdr 0.9.5: its own readiness
  // deadline returns exit 1 + error.code=timeout, not an adapter timer expiry.
  // Treating all nonzero CLI exits as definite failure violates uncertainty;
  // observe the real adapter's HTTP receipt and the delivered page together.
  test(`${kind} structured Herdr startup timeout stays unconfirmed on HTTP and page`, async ({ page }) => {
    server = await startServer({ herdr: { behavior: { timeout_agent_start: true } } })
    const cwd = path.dirname(server.configPath)
    const register = await fetch(`${server.baseURL}/api/sessions/events`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ sessionId: 'structured-timeout-native', kind: 'register', data: { cwd, agentType: kind, sessionName: 'Structured timeout', forkSources: [{ kind: 'root', sessionId: 'structured-timeout-native' }] } }) })
    expect(register.status).toBe(200)
    await retireChat(server, await register.json())
    await page.goto(server.baseURL)
    await page.getByRole('tab', { name: 'chat', exact: true }).click()
    await page.getByRole('button', { name: '查看历史会话' }).click()
    const row = page.getByRole('row').filter({ hasText: 'Structured timeout' })
    const response = page.waitForResponse(r => r.url().endsWith('/api/chats/resume') && r.request().method() === 'POST')
    await row.getByRole('button', { name: 'Resume', exact: true }).click()
    const reply = await response
    expect(reply.status()).toBe(502)
    const result = await reply.json()
    expect(result.outcome).toBe('unconfirmed')
    expect(result.code).toBe('restore-unconfirmed')
    expect(result.stage).toBe('start')
    expect(result.progress).toEqual({ tabCreated: true, startSubmitted: true, conversationConfirmed: false, focused: false })
    const started = JSON.parse(fs.readFileSync(path.join(cwd, 'herdr', 'started.jsonl'), 'utf8').trim())
    expect(result.target).toEqual({ workspaceId: started.workspace_id, tabId: started.tab_id, paneId: started.pane_id })
    expect(result.agentName).toBe(started.name)
    await expect(row.getByRole('alert')).toHaveText('恢复结果未确认，请先检查 Herdr，避免重复启动。')
    await expect(row.getByRole('status')).toHaveCount(0)
    expect(server.herdrTabs()).toHaveLength(1)
    expect(server.herdrCalls().some(call => ['agent_prompt', 'agent_focus'].includes(String(call.kind)))).toBe(false)
    for (const value of Object.values(result.target)) await expect(row).not.toContainText(String(value))
    await page.screenshot({ path: test.info().outputPath(`${kind}-structured-startup-unconfirmed.png`), fullPage: true })
  })

  test(`${kind} restored history survives normal connect, removal and process restart with consistent page and HTTP results`, async ({ page }) => {
    server = await startServer({ herdr: {} })
    const root = path.dirname(server.configPath)
    const cwd = path.join(root, 'Shared historical cwd with spaces')
    fs.mkdirSync(cwd)
    const native = path.join(cwd, `${kind} old conversation.jsonl`)
    const selected = kind === 'pi' ? 'pi-contract-old-001' : 'omp-contract-old-002'
    const nativeBytes = `${JSON.stringify({ type: 'session', version: 3, id: selected, cwd })}\n${JSON.stringify({ type: 'message', id: 'known-history', message: { role: 'user', content: 'Dedicated history marker; no new input permitted.' } })}\n`
    fs.writeFileSync(native, nativeBytes)
    const historyFile = path.join(root, 'session-history.json')
    const records = [
      historyChat({ sessionId: 'pi-contract-old-001', agentType: 'pi', sessionName: 'Same historical name', cwd, firstRecordedAt: 123, ...(kind === 'pi' ? { sessionFile: native } : {}) }),
      historyChat({ sessionId: 'omp-contract-old-002', agentType: 'omp', sessionName: 'Same historical name', cwd, firstRecordedAt: 456, ...(kind === 'omp' ? { sessionFile: native } : {}) }),
      historyChat({ sessionId: 'same-name-different-native-003', agentType: kind, sessionName: 'Same historical name', cwd, firstRecordedAt: 789 }),
    ]
    const chatId = `chat-${selected}`
    fs.writeFileSync(historyFile, JSON.stringify(historyCatalog(records)))
    await server.restart()
    const readHistory = async () => {
      const reply = await fetch(`${server!.baseURL}/api/chats/history`)
      expect(reply.status).toBe(200)
      const body = await reply.json()
      expect(body.total).toBe(3)
      expect(body.sessions.flatMap((s: { records: { sessionId: string }[] }) => s.records.map(record => record.sessionId)).sort()).toEqual([
        'omp-contract-old-002', 'pi-contract-old-001', 'same-name-different-native-003',
      ])
      expect(body.sessions.find((s: { chatId: string }) => s.chatId === chatId).firstRecordedAt).toBe(kind === 'pi' ? 123 : 456)
      return body
    }
    await readHistory()
    server.setHerdrBehavior({ native_session: { agent: kind, source: `herdr:${kind}`, kind: 'path', value: native } })
    await page.goto(server.baseURL)
    await page.getByRole('tab', { name: 'chat', exact: true }).click()
    await page.getByRole('button', { name: '查看历史会话' }).click()
    // Names deliberately collide; the independently seeded first-recorded
    // timestamp identifies the public row without requiring IDs to be displayed.
    const row = page.getByRole('row').filter({ has: page.locator(`time[datetime="${kind === 'pi' ? '1970-01-01T00:00:00.123Z' : '1970-01-01T00:00:00.456Z'}"]`) })
    const restoredResponse = page.waitForResponse(r => r.url().endsWith('/api/chats/resume') && r.request().method() === 'POST')
    await row.getByRole('button', { name: 'Resume', exact: true }).click()
    const restoredReply = await restoredResponse
    expect(restoredReply.status()).toBe(200)
    const restored = await restoredReply.json()
    expect(restored.outcome).toBe('restored')
    await expect(row.getByRole('status')).toContainText('默认环境')
    await expect(row.getByRole('status')).toContainText('默认 Workspace「bot-playground」')
    const started = JSON.parse(fs.readFileSync(path.join(root, 'herdr', 'started.jsonl'), 'utf8').trim())
    expect(restored.target).toEqual({ workspaceId: started.workspace_id, tabId: started.tab_id, paneId: started.pane_id })
    expect(JSON.parse(fs.readFileSync(path.join(root, 'herdr', 'focused.json'), 'utf8'))).toBe(started.pane_id)
    expect(server.herdrCalls().some(call => call.kind === 'agent_prompt')).toBe(false)
    await readHistory()
    expect(JSON.parse(fs.readFileSync(historyFile, 'utf8'))).toEqual(historyCatalog(records))

    const connection = fixtureChatConnection(server, { chatId })
    const direct = () => fetch(`${server!.baseURL}/api/chats/resume`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ chatId, sessionId: selected, agentType: kind }) })
    const occupied = await direct()
    expect(occupied.status).toBe(409)
    expect((await occupied.json()).code).toBe('session-occupied')
    await expect(row.getByRole('button', { name: 'Resume', exact: true })).toBeDisabled()
    await retireChat(server, connection)
    const reused = await registerChat(server, selected, { agentType: kind, cwd, sessionFile: native, sessionName: 'Independent native reuse' })
    expect(reused.chatId).toBe(chatId)
    await retireChat(server, reused)
    await server.restart()
    const after = await (await fetch(`${server.baseURL}/api/chats/history`)).json()
    expect(after.total).toBe(3)
    expect(after.sessions.filter((entry: { records: { sessionId: string }[] }) => entry.records.some(record => record.sessionId === selected)).map((entry: { chatId: string }) => entry.chatId).sort()).toEqual([chatId])

    server.setHerdrBehavior({ agents: [started], native_session: { agent: kind, source: `herdr:${kind}`, kind: 'path', value: native }, fail_agent_focus: true })
    await page.goto(server.baseURL)
    await page.getByRole('tab', { name: 'chat', exact: true }).click()
    await page.getByRole('button', { name: '查看历史会话' }).click()
    const failedResponse = page.waitForResponse(r => r.url().endsWith('/api/chats/resume') && r.request().method() === 'POST')
    await row.getByRole('button', { name: 'Resume', exact: true }).click()
    const pageFailure = await failedResponse
    expect(pageFailure.status()).toBe(502)
    expect(await pageFailure.json()).toMatchObject({ outcome: 'failed', stage: 'focus' })
    await expect(row.getByRole('alert')).toHaveText('会话已恢复，但无法定位到对应终端。请在 Herdr 中查看。')
    await expect(row.getByRole('status')).toHaveCount(0)
    expect(server.herdrTabs()).toHaveLength(2)
    expect(server.herdrCalls().filter(c => c.kind === 'agent_start')).toHaveLength(2)
    expect(server.herdrCalls().filter(c => c.kind === 'agent_list')).toHaveLength(0)
    expect(server.herdrCalls().some(c => c.kind === 'agent_prompt')).toBe(false)
    expect(fs.readFileSync(native, 'utf8')).toBe(nativeBytes)
    await page.screenshot({ path: test.info().outputPath(`${kind}-cross-path-focus-failed.png`), fullPage: true })
  })
}
