import { expect, test } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { retireAgent, startServer, type E2EServer } from '../../support/support'
import { launchReporter } from '../history/dockHistoryLaunch'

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
      body: JSON.stringify({ sessionId: 'timeout-browser-native', kind: 'register', data: { cwd, harness: kind, sessionName: `Unconfirmed ${kind}`, forkSources: [{ kind: 'root', sessionId: 'timeout-browser-native' }] } }),
    })
    expect(register.status).toBe(200)
    const connection = await register.json()
    await retireAgent(server, connection)
    await page.goto(server.baseURL)
    await page.getByRole('tab', { name: 'agent', exact: true }).click()
    await page.getByRole('button', { name: '查看 Agent 历史' }).click()
    const row = page.getByRole('row').filter({ hasText: `Unconfirmed ${kind}` })
    const response = page.waitForResponse((r) => r.url().endsWith('/api/agents/resume') && r.request().method() === 'POST')
    await row.getByRole('button', { name: 'Resume', exact: true }).click()
    await expect.poll(() => server!.herdrCalls().filter((c) => c.kind === 'agent_start').length).toBe(1)
    const startedFile = path.join(path.dirname(server.configPath), 'herdr', 'started.jsonl')
    await expect.poll(() => {
      if (!fs.existsSync(startedFile)) return
      const line = fs.readFileSync(startedFile, 'utf8')
      if (line.endsWith('\n')) return JSON.parse(line)
    }).toMatchObject({ harness: kind, pane_id: server.herdrTabs()[0].pane_id, pid: expect.any(Number) })
    await launchReporter(server, kind, cwd, 'timeout-browser-native')('launch_identity')
    await expect(row.getByRole('button', { name: '正在恢复…' })).toBeDisabled()
    await expect(row.getByRole('status')).toHaveCount(0)
    const duplicate = await fetch(`${server.baseURL}/api/agents/resume`, {
      method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ agentId: connection.agentId, sessionId: 'timeout-browser-native', harness: kind }),
    })
    expect(duplicate.status).toBe(409)
    const reply = await response
    expect(reply.status()).toBe(502)
    const result = await reply.json()
    expect(result.outcome).toBe('unconfirmed')
    expect(result.stage).toBe('confirm')
    expect(result.progress).toEqual({ startSubmitted: true, conversationConfirmed: false, focused: false })
    expect(server.herdrTabs()[0].workspace).toBe('w-target')
    await expect(row.getByRole('alert')).toHaveText('恢复结果未确认，请先检查 Herdr，避免重复启动。')
    await expect(row.getByRole('button', { name: 'Resume', exact: true })).toBeEnabled()
    const started = JSON.parse(fs.readFileSync(startedFile, 'utf8').trim())
    expect(result.target).toBeUndefined()
    for (const value of [started.workspace_id, started.tab_id, started.pane_id]) await expect(row).not.toContainText(String(value))
    await expect(row.getByLabel('Resume 目标')).toHaveCount(0)
    expect(result.agentName).toBeUndefined()
    expect(server.herdrTabs()).toHaveLength(1)
    expect(server.herdrCalls().filter((c) => c.kind === 'agent_focus')).toHaveLength(0)
    await page.screenshot({ path: test.info().outputPath(`${kind}-startup-unconfirmed.png`), fullPage: true })
    await expect(row.getByRole('status')).toHaveCount(0)
    expect(server.herdrCalls().filter((c) => c.kind === 'agent_start')).toHaveLength(1)
    expect(server.herdrCalls().filter((c) => c.kind === 'agent_list')).toHaveLength(0)
    expect(server.herdrCalls().every((c) => ['workspace_list', 'tab_create', 'agent_start', 'agent_get'].includes(String(c.kind)))).toBe(true)
    expect(fs.readFileSync(startedFile, 'utf8').trim().split('\n')).toHaveLength(1)
  })
}
