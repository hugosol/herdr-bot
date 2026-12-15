import { expect, test } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { retireChat, startServer, type E2EServer } from '../../support/support'
import { launchReporter } from '../history/zoneHistoryLaunch'

let server: E2EServer | null = null
test.afterEach(async () => { await server?.cleanup(); server = null })

// The controlled terminal reports the selected native identity, but not managed admission.
// The API retains target diagnostics; the page warns of uncertainty without exposing them.
for (const kind of ['pi', 'omp'] as const) {
  test(`${kind} managed registration timeout warns against restarting and retains target diagnostics`, { tag: '@time-contract' }, async ({ page }) => {
    server = await startServer({ herdr: { behavior: { manual_launch_events: true, native_session: { agent: kind, source: `herdr:${kind}`, kind: 'id', value: 'timeout-browser-native' } } } })
    const cwd = path.join(path.dirname(server.configPath), `${kind} timeout cwd`)
    fs.mkdirSync(cwd)
    const register = await fetch(`${server.baseURL}/api/sessions/events`, {
      method: 'POST', headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ sessionId: 'timeout-browser-native', kind: 'register', data: { cwd, agentType: kind, sessionName: `Unconfirmed ${kind}`, forkSources: [{ kind: 'root', sessionId: 'timeout-browser-native' }] } }),
    })
    expect(register.status).toBe(200)
    const connection = await register.json()
    await retireChat(server, connection)
    await page.goto(server.baseURL)
    await page.getByRole('tab', { name: 'chat', exact: true }).click()
    await page.getByRole('button', { name: '查看历史会话' }).click()
    const row = page.getByRole('row').filter({ hasText: `Unconfirmed ${kind}` })
    const response = page.waitForResponse((r) => r.url().endsWith('/api/chats/resume') && r.request().method() === 'POST')
    await row.getByRole('button', { name: 'Resume', exact: true }).click()
    await expect.poll(() => server!.herdrCalls().filter((c) => c.kind === 'agent_start').length).toBe(1)
    await launchReporter(server, kind, cwd, 'timeout-browser-native')('launch_identity')
    await expect(row.getByRole('button', { name: '正在恢复…' })).toBeDisabled()
    await expect(row.getByRole('status')).toHaveCount(0)
    const duplicate = await fetch(`${server.baseURL}/api/chats/resume`, {
      method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ chatId: connection.chatId, sessionId: 'timeout-browser-native', agentType: kind }),
    })
    expect(duplicate.status).toBe(409)
    const reply = await response
    expect(reply.status()).toBe(502)
    const result = await reply.json()
    expect(result.outcome).toBe('unconfirmed')
    expect(result.stage).toBe('confirm')
    expect(result.progress).toEqual({ tabCreated: true, startSubmitted: true, conversationConfirmed: false, focused: false })
    // P15/P20: the preferred Workspace fallback remains in the API receipt.
    expect(result.degradations).toEqual(expect.arrayContaining([
      expect.objectContaining({ element: 'workspace', reason: expect.stringContaining('成功查询确认没有名为'), strategy: expect.stringContaining('默认 Workspace') }),
    ]))
    await expect(row.getByRole('alert')).toHaveText('恢复结果未确认，请先检查 Herdr，避免重复启动。')
    await expect(row.getByRole('button', { name: 'Resume', exact: true })).toBeEnabled()
    const directory = path.join(path.dirname(server.configPath), 'herdr')
    const started = JSON.parse(fs.readFileSync(path.join(directory, 'started.jsonl'), 'utf8').trim())
    expect(result.target).toEqual({ workspaceId: started.workspace_id, tabId: started.tab_id, paneId: started.pane_id })
    for (const value of Object.values(result.target)) await expect(row).not.toContainText(String(value))
    await expect(row.getByLabel('Resume 目标')).toHaveCount(0)
    expect(result.agentName).toBe(started.name)
    expect(server.herdrTabs()).toHaveLength(1)
    expect(server.herdrCalls().filter((c) => c.kind === 'agent_focus')).toHaveLength(0)
    await page.screenshot({ path: test.info().outputPath(`${kind}-startup-unconfirmed.png`), fullPage: true })
    await expect(row.getByRole('status')).toHaveCount(0)
    expect(server.herdrCalls().filter((c) => c.kind === 'agent_start')).toHaveLength(1)
    expect(server.herdrCalls().filter((c) => c.kind === 'agent_list')).toHaveLength(0)
    expect(server.herdrCalls().every((c) => ['workspace_list', 'tab_create', 'agent_start', 'agent_get'].includes(String(c.kind)))).toBe(true)
    expect(fs.readFileSync(path.join(directory, 'started.jsonl'), 'utf8').trim().split('\n')).toHaveLength(1)
  })
}
