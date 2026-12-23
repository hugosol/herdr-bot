import { expect, test } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { fixtureAgentConnection, retireAgent, startServer, type E2EServer } from '../../support/support'

let server: E2EServer | null = null

test('OMP continuation Resume registers the actual native identity without showing it in the result', async ({ page }) => {
  server = await startServer({ herdr: {} })
  const cwd = path.join(path.dirname(server.configPath), 'OMP continuation cwd')
  fs.mkdirSync(cwd)
  const original = path.join(cwd, 'original.jsonl')
  const continued = path.join(cwd, 'continued.jsonl')
  fs.writeFileSync(original, JSON.stringify({ type: 'session', id: 'original-omp', cwd }) + '\n')
  fs.writeFileSync(continued, JSON.stringify({ type: 'session', id: 'continued-omp', cwd, continuationOf: 'original-omp' }) + '\n')
  const reply = await fetch(`${server.baseURL}/api/sessions/events`, {
    method: 'POST', headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ kind: 'register', sessionId: 'original-omp', data: {
      harness: 'omp', cwd, sessionFile: original, sessionName: 'Original OMP record',
      forkSources: [{ kind: 'root', sessionId: 'original-omp' }],
    } }),
  })
  expect(reply.status).toBe(200)
  const connection = await reply.json()
  await retireAgent(server, connection)
  server.setHerdrBehavior({ session_name: 'Continued OMP record', native_session: { agent: 'omp', source: 'herdr:omp', kind: 'path', value: continued } })
  await page.goto(server.baseURL)
  await page.getByRole('tab', { name: 'agent', exact: true }).click()
  await page.getByRole('button', { name: '查看 Agent 历史' }).click()
  const row = page.getByRole('row').filter({ hasText: 'Original OMP record' })
  const response = page.waitForResponse(r => r.url().endsWith('/api/agents/resume') && r.request().method() === 'POST')
  await row.getByRole('button', { name: 'Resume', exact: true }).click()
  const result = await (await response).json()
  expect(result.outcome).toBe('restored')
  expect(result.sessionId).toBe('continued-omp')
  expect(result.sessionFile).toBe(continued)
  expect(result.requestedSessionId).toBe('original-omp')
  await expect(row.getByRole('cell').first()).toHaveText('Continued OMP record')
  await expect(row.getByRole('listitem')).toHaveCount(2)
  await expect(row.getByRole('status')).toContainText('默认环境')
  await expect(row.getByRole('status')).not.toContainText('continued-omp')
  const actualConnection = fixtureAgentConnection(server, { sessionId: 'continued-omp' })
  expect(actualConnection.agentId).toBe(connection.agentId)
  expect(actualConnection.token).not.toBe(connection.token)
  expect(server.herdrCalls().some(call => call.kind === 'agent_prompt')).toBe(false)
  const history = await (await fetch(`${server.baseURL}/api/agents/history`)).json()
  expect(history.sessions[0].records.map((record: { sessionId: string }) => record.sessionId).sort()).toEqual(['continued-omp', 'original-omp'])
  await page.screenshot({ path: test.info().outputPath('omp-continuation-resume.png'), fullPage: true })
})

test.afterEach(async () => { await server?.cleanup(); server = null })

// Approved S1/S2/S3: operate the delivered page, not a rendered component or
// mocked fetch. P6/P10/P11/P13/P14/P15/P22 require identity + focus before
// success, native resume without restore/input/Task settings, and visible failure.
// A UI treating command submission as success would fail the wrong-ID scenario.
test('OMP history Resume confirms identity and focus without input, and exposes failed native loading', async ({ page }) => {
  server = await startServer({ herdr: {} })
  const cwd = path.join(path.dirname(server.configPath), 'OMP historical cwd with spaces')
  fs.mkdirSync(cwd)
  const native = path.join(cwd, 'old omp conversation.jsonl')
  fs.writeFileSync(native, [
    { type: 'session', version: 3, id: 'omp-browser-9ed4-exact', cwd },
    { type: 'model_change', provider: 'native-provider', modelId: 'native-model' },
    { type: 'thinking_level_change', thinkingLevel: 'low' },
  ].map((line) => JSON.stringify(line)).join('\n') + '\n')
  const task = await fetch(`${server.baseURL}/api/tasks`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ name: 'Different Bot', harness: 'omp', model: 'gpt-6.1-sol', thinking: 'high', prompt: 'BOT INITIAL MUST NEVER BE SUBMITTED' }) })
  expect(task.status).toBe(200)
  const register = await fetch(`${server.baseURL}/api/sessions/events`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ sessionId: 'omp-browser-9ed4-exact', kind: 'register', data: { cwd, harness: 'omp', sessionName: 'Historical OMP', sessionFile: native, forkSources: [{ kind: 'root', sessionId: 'omp-browser-9ed4-exact' }] } }) })
  expect(register.status).toBe(200)
  const connection = await register.json()
  await retireAgent(server, connection)
  server.setHerdrBehavior({ native_session: { agent: 'omp', source: 'herdr:omp', kind: 'path', value: native } })
  await page.goto(server.baseURL)
  await page.getByRole('tab', { name: 'agent', exact: true }).click()
  await page.getByRole('button', { name: '查看 Agent 历史' }).click()
  const row = page.getByRole('row').filter({ hasText: 'Historical OMP' })
  const response = page.waitForResponse((r) => r.url().endsWith('/api/agents/resume') && r.request().method() === 'POST')
  await row.getByRole('button', { name: 'Resume', exact: true }).click()
  const result = await (await response).json()
  expect(result.outcome).toBe('restored')
  await expect(row.getByRole('status')).toContainText('默认环境')
  const calls = server.herdrCalls()
  expect(calls.some(call => call.kind === 'agent_prompt')).toBe(false)
  expect(result.target).toBeUndefined()
  expect(server.herdrTabs()[0].cwd).toBe(cwd)
  const args = calls.find((c) => c.kind === 'agent_start')!.args as string[]
  expect(args.slice(-2)).toEqual(['--resume', native])
  expect(args).toContain(path.join(path.dirname(server.configPath), 'extensions', 'omp-connect-argo.ts'))
  for (const forbidden of ['--restore', '--model', '--thinking', 'BOT INITIAL MUST NEVER BE SUBMITTED']) expect(args).not.toContain(forbidden)
  await page.screenshot({ path: test.info().outputPath('omp-resume-confirmed.png'), fullPage: true })

  await retireAgent(server, fixtureAgentConnection(server, { agentId: connection.agentId }))
  server.setHerdrBehavior({ native_session: { agent: 'omp', source: 'herdr:omp', kind: 'id', value: 'different-omp-agent' } })
  const failed = page.waitForResponse((r) => r.url().endsWith('/api/agents/resume') && r.request().method() === 'POST')
  await row.getByRole('button', { name: 'Resume', exact: true }).click()
  expect((await (await failed).json()).code).toBe('native-session-mismatch')
  await expect(row.getByRole('alert')).toHaveText('恢复失败，实际会话与所选记录不一致。')
  expect(server.herdrTabs()).toHaveLength(2)
  expect(server.herdrCalls().filter((c) => c.kind === 'agent_focus')).toHaveLength(1)

  expect(server.herdrCalls().filter((c) => c.kind === 'agent_list')).toHaveLength(0)
  expect(server.herdrCalls().some((c) => c.kind === 'agent_prompt')).toBe(false)
  await page.screenshot({ path: test.info().outputPath('omp-resume-failed.png'), fullPage: true })
})
