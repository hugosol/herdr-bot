import { expect, test } from '@playwright/test'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { postAsAgent, registerAgent, retireAgent, startServer, type E2EServer } from '../../support/support'
import { blockHistoryWrites, historySnapshot } from '../../support/history'
import { beginDockAgent, currentSnapshot, keepControlSessionOnline, launchReporter, readLaunch } from './dockHistoryLaunch'

// Parallel cases run in separate worker processes; each keeps its own server and cleanup hooks.
test.describe.configure({ mode: 'parallel' })

let server: E2EServer | null = null
let root = ''
test.beforeEach(() => { root = fs.mkdtempSync(path.join(os.tmpdir(), 'omp-dock-history-browser-')) })
test.afterEach(async () => {
  try { await server?.cleanup() }
  finally {
    server = null
    fs.rmSync(root, { recursive: true, force: true })
  }
})
async function post(endpoint: string, body: unknown) {
  const response = await fetch(`${server!.baseURL}${endpoint}`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) })
  expect(response.status).toBeGreaterThanOrEqual(200)
  expect(response.status).toBeLessThan(300)
  return response.json()
}
async function history() { return fetch(`${server!.baseURL}/api/agents/history`).then(r => r.json()) }
async function prepare() {
  const dock = path.join(root, 'dock'); fs.mkdirSync(dock)
  const docks = await post('/api/docks', { id: 'test/dock', path: dock })
  await post('/api/tasks', { name: 'OMP history browser', harness: 'omp', model: 'default', thinking: 'default', skill: null, prompt: '' })
  return docks.docks[0] as { id: string; path: string }
}
function native(id: string) { return { source: 'herdr:omp', agent: 'omp', kind: 'id', value: id } }

// P01/P05/P17: Ready alone does not authorize input. Registration and persistence survive page closure.
test('OMP managed startup survives page closure and retirement keeps history', { tag: '@time-contract' }, async ({ page, browser }) => {
  const sessionId = 'omp-browser-exact-full-id'
  server = await startServer({ herdr: { behavior: { manual_launch_events: true, native_session: native(sessionId) } } })
  const dock = await prepare()
  const requests: string[] = []
  page.on('request', r => { if (r.url().includes('/api/agents/history')) requests.push(r.url()) })
  const { dialog, launchId, name } = await beginDockAgent(page, server, dock.id)
  const report = launchReporter(server, 'omp', dock.path, sessionId)
  await report('launch_identity')
  await expect(dialog.getByTestId('agent-launch-stage')).toHaveText('正在初始化输入')
  await expect(dialog).not.toContainText(/历史收录|历史保存/)
  expect(server.herdrCalls().filter(c => c.kind === 'connect_input')).toHaveLength(0)
  expect((await history()).sessions).toEqual([])
  await page.waitForTimeout(300)
  expect(requests).toEqual([])
  await page.close()
  await report('launch_ready')
  expect(await readLaunch(server, launchId)).toMatchObject({ stage: 'initializing', inputSubmitted: false })
  const connection = await report.register({ sessionName: 'OMP reported name' })
  await expect.poll(() => readLaunch(server!, launchId)).toMatchObject({ agentId: connection.agentId, stage: 'succeeded', inputSubmitted: true })
  await expect.poll(async () => (await history()).sessions).toMatchObject([{ agentId: connection.agentId, title: name, records: [{ sessionId, displayName: 'OMP reported name', sessionName: 'OMP reported name', launchTitle: name, cwd: dock.path }] }])
  expect((await currentSnapshot(server)).sessions).toMatchObject([{ agentId: connection.agentId, sessionId }])
  const fresh = await browser.newPage()
  try {
    await fresh.goto(server.baseURL)
    await fresh.getByRole('tab', { name: 'agent', exact: true }).click()
    await expect(fresh.getByTestId('session-board')).toContainText('OMP reported name')
    await fresh.getByRole('button', { name: '查看 Agent 历史' }).click()
    const title = fresh.getByRole('cell', { name, exact: true })
    const session = fresh.getByRole('listitem').locator('strong')
    await expect(title).toBeVisible()
    await expect(session).toHaveText('OMP reported name')
    const rename = await postAsAgent(server, '/api/sessions/events', connection, {
      kind: 'heartbeat', data: { sessionName: 'OMP auto title' },
    })
    expect(rename.status).toBe(200)
    await expect(session).toHaveText('OMP auto title')
    await expect(title).toBeVisible()
    await fresh.getByRole('button', { name: '查看当前会话' }).click()
    await expect(fresh.getByTestId('session-name')).toHaveText('OMP auto title')
    await fresh.getByRole('button', { name: '查看 Agent 历史' }).click()
    await expect(fresh.getByRole('button', { name: 'Resume' })).toBeDisabled()
    await retireAgent(server, connection)
    await fresh.getByRole('button', { name: '查看当前会话' }).click()
    await expect(fresh.getByTestId('session-board')).not.toContainText('OMP auto title')
    await fresh.getByRole('button', { name: '查看 Agent 历史' }).click()
    await expect(title).toBeVisible()
    await expect(session).toHaveText('OMP auto title')
    expect((await history()).sessions).toHaveLength(1)
    expect(server.herdrCalls().filter(c => c.kind === 'connect_input')).toHaveLength(1)
    expect(server.diagnostics()).not.toContain(`launch=${launchId}`)
    await fresh.screenshot({ path: test.info().outputPath('omp-history-after-unregister.png'), fullPage: true })
  } finally { await fresh.close() }
})

// P30: a temporarily unavailable exact header may arrive before the budget;
// taking only the physical first line (OMP title) would miss the literal ID.
test('OMP exact header becoming readable at 29 seconds records once', { tag: '@time-contract' }, async ({ page }) => {
  const file = path.join(root, 'late-native.jsonl')
  const sessionId = 'omp-header-before-deadline'
  server = await startServer({ herdr: { behavior: { manual_launch_events: true, native_session: { source: 'herdr:omp', agent: 'omp', kind: 'path', value: file } } } })
  const dock = await prepare()
  const { launchId } = await beginDockAgent(page, server, dock.id)
  const startedAt = server.herdrCalls().find(c => c.kind === 'agent_start')?.at as number
  expect(startedAt).toBeGreaterThan(0)
  const report = launchReporter(server, 'omp', dock.path, sessionId, file)
  await page.close()
  await delay(Math.max(0, startedAt + 28_500 - Date.now()))
  expect(await readLaunch(server, launchId)).toMatchObject({ stage: 'initializing', inputSubmitted: false })
  expect((await history()).sessions).toEqual([])
  expect(server.herdrCalls().filter(c => c.kind === 'connect_input')).toHaveLength(0)
  const bytes = '{"type":"title","title":"metadata"}\n{"type":"session","version":3,"id":"omp-header-before-deadline","cwd":"C:/old/header-directory"}\nBODY MUST NOT BE IMPORTED\n'
  await delay(Math.max(0, startedAt + 29_000 - Date.now()))
  fs.writeFileSync(file, bytes)
  await report('launch_identity')
  const connection = await report.register()
  await report('launch_ready')
  await expect.poll(() => readLaunch(server!, launchId)).toMatchObject({ agentId: connection.agentId, stage: 'succeeded', inputSubmitted: true })
  await expect.poll(async () => (await history()).sessions).toMatchObject([{ agentId: connection.agentId, records: [{ sessionId, cwd: dock.path }] }])
  const reads = server.herdrCalls().filter(c => c.kind === 'agent_get').length
  await delay(400)
  expect(server.herdrCalls().filter(c => c.kind === 'agent_get')).toHaveLength(reads)
  expect(server.herdrCalls().filter(c => c.kind === 'connect_input')).toHaveLength(1)
  expect(fs.readFileSync(file, 'utf8')).toBe(bytes)
  expect(server.diagnostics()).not.toContain(`launch=${launchId}`)
})

for (const failure of ['missing', 'wrong-harness', 'unreadable-header'] as const) {
  // P19/P22/P30: the correlated launch fails at startup, not in history.
  // Even valid evidence arriving afterward cannot reopen the launch.
  test(`OMP ${failure} identity fails initialization without prompt, late retry or shutdown changes`, { tag: '@time-contract' }, async ({ page }, info) => {
    const file = path.join(root, 'missing-native.jsonl')
    const sessionId = 'omp-exact-but-too-late'
    server = await startServer({ safeShutdown: true, herdr: { behavior: { manual_launch_events: true } } })
    await keepControlSessionOnline(server)
    const dock = await prepare()
    const { launchId, dialog } = await beginDockAgent(page, server, dock.id)
    const report = launchReporter(server, 'omp', dock.path, sessionId, failure === 'unreadable-header' ? file : undefined)
    const control = await registerAgent(server, 'omp-control', { cwd: dock.path, harness: 'omp' })
    expect((await postAsAgent(server, '/api/sessions/events', control, { kind: 'state', data: { value: 'working' } })).status).toBe(200)
    await post('/api/shutdown/monitor', { agentId: control.agentId, selected: true })
    const before = await currentSnapshot(server)
    expect(before.shutdown).toMatchObject({ phase: 'none', monitoredAgentIds: [control.agentId] })
    const saved = await history()
    expect(saved.sessions).toMatchObject([{ agentId: control.agentId, records: [{ sessionId: 'omp-control' }] }])

    if (failure === 'missing') {
      await report('launch_identity')
      await expect(dialog.getByTestId('agent-launch-stage')).toHaveText('正在初始化输入')
    } else if (failure === 'wrong-harness') {
      await launchReporter(server, 'pi', dock.path, sessionId)('launch_identity', 409)
    } else {
      fs.writeFileSync(file, '{"type":')
      await report('launch_identity', 409)
    }
    const failed = dialog.getByTestId('agent-launch-failure')
    // Rejected reports cannot end a launch or substitute for valid admission.
    await expect(failed).toContainText('Agent 接入超时', { timeout: 35_000 })
    await expect(failed).toContainText('初始指示尚未提交；不会自动重发')
    await expect(dialog.getByTestId('agent-launch-success')).toHaveCount(0)
    await expect(dialog).not.toContainText(/历史收录|历史保存|identity-timeout|save-failed/)
    const terminal = await readLaunch(server, launchId)
    expect(terminal).toMatchObject({ launchId, stage: 'failed', inputSubmitted: false, failure: {
      stage: 'start', code: 'herdr-timeout', message: expect.stringContaining('native launch and Agent registration'),
    } })
    const reads = server.herdrCalls().filter(c => c.kind === 'agent_get').length
    if (failure === 'unreadable-header') fs.writeFileSync(file, JSON.stringify({ type: 'session', id: sessionId, cwd: dock.path }) + '\n')
    await report('launch_identity', 409)
    await report('launch_ready', 409)
    await page.waitForTimeout(800)
    expect(server.herdrCalls().filter(c => c.kind === 'agent_get')).toHaveLength(reads)
    expect(server.herdrCalls().filter(c => c.kind === 'connect_input' || c.kind === 'tab_close')).toHaveLength(0)
    expect(await readLaunch(server, launchId)).toEqual(terminal)
    expect(await history()).toEqual(saved)
    const after = await currentSnapshot(server)
    expect(after.sessions).toEqual(before.sessions)
    expect(after.shutdown).toMatchObject({ phase: 'none', monitoredAgentIds: [control.agentId] })
    await info.attach('terminal-launch', { body: JSON.stringify(terminal), contentType: 'application/json' })
    await info.attach('delivered-server-diagnostics', { body: server.diagnostics(), contentType: 'text/plain' })
  })
}

// P19/P22/P26/P30: real write failure, not a fake receipt. Restoring writable
// storage cannot autonomously retry; launch and live registration stay intact.
test('OMP history save failure leaves current state intact and does not admit the launch', { tag: '@time-contract' }, async ({ page }) => {
  const sessionId = 'omp-save-failure-id'
  const control = 'unrelated-live-omp'
  server = await startServer({ safeShutdown: true, herdr: { behavior: { manual_launch_events: true, native_session: native(sessionId) } } })
  const dock = await prepare()
  const { launchId, dialog } = await beginDockAgent(page, server, dock.id)
  const report = launchReporter(server, 'omp', dock.path, sessionId)
  await report('launch_identity')
  const controlAgent = await registerAgent(server, control, { cwd: dock.path, sessionName: 'Current stays', harness: 'omp' })
  expect((await postAsAgent(server, '/api/sessions/events', controlAgent, { kind: 'state', data: { value: 'working' } })).status).toBe(200)
  await post('/api/shutdown/monitor', { agentId: controlAgent.agentId, selected: true })
  const before = await currentSnapshot(server)
  expect(before.shutdown).toMatchObject({ phase: 'none', monitoredAgentIds: [controlAgent.agentId] })
  const saved = await history()
  expect(saved.sessions).toMatchObject([{ agentId: controlAgent.agentId, records: [{ sessionId: control }] }])
  const original = historySnapshot(server)
  const restoreWrites = blockHistoryWrites(server)
  try {
    await report('launch_ready')
    await report.expectHistoryWriteFailure()
    await expect(dialog.getByTestId('agent-launch-success')).toHaveCount(0)
    expect(historySnapshot(server)).toEqual(original)
  } finally { restoreWrites() }
  const calls = server.herdrCalls().filter(c => c.kind === 'agent_get').length
  await page.waitForTimeout(800)
  expect(server.herdrCalls().filter(c => c.kind === 'agent_get')).toHaveLength(calls)
  expect(await readLaunch(server, launchId)).toMatchObject({ stage: 'failed', failure: { code: 'history-save-failed' }, inputSubmitted: false })
  expect(server.herdrCalls().filter(c => c.kind === 'connect_input')).toHaveLength(0)
  expect(await history()).toEqual(saved)
  const after = await currentSnapshot(server)
  expect(after.sessions).toEqual(before.sessions)
  expect(after.shutdown).toMatchObject({ phase: 'none', monitoredAgentIds: [controlAgent.agentId] })
  await dialog.getByTestId('agent-launch-close').click()
  await page.getByRole('tab', { name: 'agent', exact: true }).click()
  await expect(page.getByTestId('session-board')).toContainText('Current stays')
})
