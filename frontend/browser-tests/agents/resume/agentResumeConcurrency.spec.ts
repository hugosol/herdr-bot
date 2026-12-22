import { expect, test } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { fixtureAgentConnection, retireAgent, startServer, type E2EServer } from '../../support/support'

let server: E2EServer | null = null
test.afterEach(async () => { await server?.cleanup(); server = null })

// P16/S1/S2/S3: an independent HTTP caller owns a held Resume; the delivered
// browser must report the backend rejection, not infer success from its button.
// The external record, not button state, establishes no duplicate startup.
test('browser presents authoritative busy rejection and only runs again on a fresh user action', async ({ page }) => {
  server = await startServer({ herdr: {} })
  const cwd = path.join(path.dirname(server.configPath), 'concurrent historical cwd')
  fs.mkdirSync(cwd)
  const native = path.join(cwd, 'native.jsonl')
  fs.writeFileSync(native, `${JSON.stringify({ type: 'session', id: 'concurrent-browser', cwd })}\n`)
  const registered = await fetch(`${server.baseURL}/api/sessions/events`, {
    method: 'POST', headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ sessionId: 'concurrent-browser', kind: 'register', data: { cwd, harness: 'pi', sessionName: 'Concurrent Agent', sessionFile: native, forkSources: [{ kind: 'root', sessionId: 'concurrent-browser' }] } }),
  })
  expect(registered.status).toBe(200)
  const connection = await registered.json()
  await retireAgent(server, connection)
  const release = path.join(cwd, 'release-startup')
  server.setHerdrBehavior({
    tab_create_gate: { wait_for_file: release },
    native_session: { source: 'herdr:pi', agent: 'pi', kind: 'path', value: native },
  })
  await page.goto(server.baseURL)
  await page.getByRole('tab', { name: 'agent', exact: true }).click()
  await page.getByRole('button', { name: '查看 Agent 历史' }).click()
  const row = page.getByRole('row').filter({ hasText: 'Concurrent Agent' })
  const firstRequest = fetch(`${server.baseURL}/api/agents/resume`, {
    method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ agentId: connection.agentId, sessionId: 'concurrent-browser', harness: 'pi' }),
  })
  try {
    await expect.poll(() => server!.herdrCalls().filter((call) => call.kind === 'tab_create').length).toBe(1)
    const response = page.waitForResponse((reply) => reply.url().endsWith('/api/agents/resume') && reply.request().method() === 'POST')
    await row.getByRole('button', { name: 'Resume', exact: true }).click()
    const rejection = await response
    expect(rejection.status()).toBe(409)
    const result = await rejection.json()
    expect(result.code).toBe('resume-in-progress')
    await expect(row.getByRole('alert')).toHaveText('此会话或所属 Agent 正在恢复，请稍后再试。')
    await expect(row.getByRole('status')).toHaveCount(0)
    expect(server.herdrCalls().some(call => ['agent_start', 'agent_prompt', 'agent_focus'].includes(String(call.kind)))).toBe(false)
    expect(server.herdrTabs()).toHaveLength(0)
    await page.screenshot({ path: test.info().outputPath('resume-authoritative-busy.png'), fullPage: true })
  } finally { fs.writeFileSync(release, 'release') }
  const first = await firstRequest
  expect(first.status).toBe(200)
  expect((await first.json()).outcome).toBe('restored')
  expect(server.herdrTabs()).toHaveLength(1)
  expect(server.herdrCalls().some(call => call.kind === 'agent_prompt')).toBe(false)
  // The rejected browser request stays rejected even after the owner succeeds.
  await expect(row.getByRole('alert')).toHaveText('此会话或所属 Agent 正在恢复，请稍后再试。')
  await expect(row.getByRole('status')).toHaveCount(0)
  await expect(row.getByRole('button', { name: 'Resume', exact: true })).toBeDisabled()
  await retireAgent(server, fixtureAgentConnection(server, { agentId: connection.agentId }))
  const response = page.waitForResponse((reply) => reply.url().endsWith('/api/agents/resume') && reply.request().method() === 'POST')
  await row.getByRole('button', { name: 'Resume', exact: true }).click()
  const fresh = await response
  expect(fresh.status()).toBe(200)
  expect((await fresh.json()).outcome).toBe('restored')
  await expect(row.getByRole('status')).toContainText('默认环境')
  await expect(row.getByRole('alert')).toHaveCount(0)
  expect(server.herdrCalls().filter((call) => call.kind === 'agent_list')).toHaveLength(0)
  expect(server.herdrCalls().filter((call) => call.kind === 'agent_start')).toHaveLength(2)
  expect(server.herdrTabs()).toHaveLength(2)
  await page.screenshot({ path: test.info().outputPath('resume-after-busy-new-action.png'), fullPage: true })
})
