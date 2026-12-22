import { expect, test } from '@playwright/test'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { postAsAgent, registerAgent, retireAgent, startServer, type E2EServer } from '../../support/support'
import { blockHistoryWrites, historySnapshot } from '../../support/history'
import { beginDockAgent, currentSnapshot, keepControlSessionOnline, launchReporter, readLaunch } from './dockHistoryLaunch'

// Parallel cases run in separate worker processes; each keeps its own server and cleanup hooks.
test.describe.configure({ mode: 'parallel' })

let server: E2EServer | null = null
let root: string | null = null
test.afterEach(async () => {
  try { await server?.cleanup() }
  finally {
    server = null
    if (root) fs.rmSync(root, { recursive: true, force: true })
    root = null
  }
})
async function post(endpoint: string, body: unknown) {
  const response = await fetch(`${server!.baseURL}${endpoint}`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) })
  expect(response.ok, await response.clone().text()).toBe(true)
  return response.json()
}
async function history() { return fetch(`${server!.baseURL}/api/agents/history`).then(r => r.json()) }
async function prepare(behavior: Record<string, unknown>, monitor = false) {
  root = fs.mkdtempSync(path.join(os.tmpdir(), 'pi-dock-history-'))
  server = await startServer({ safeShutdown: monitor, herdr: { behavior: { ...behavior, manual_launch_events: true } } })
  if (monitor) await keepControlSessionOnline(server)
  const docks = await post('/api/docks', { id: 'test/dock', path: root })
  await post('/api/tasks', { name: 'Pi history browser', harness: 'pi', model: 'default', thinking: 'default', skill: null, prompt: '' })
  return docks.docks[0] as { id: string; path: string }
}
function nativeId(value: string) { return { source: 'herdr:pi', agent: 'pi', kind: 'id', value } }

// S1/S2/S4, P01/P05/P17/P26: the page closes while the launch still lacks
// its exact identity and ready. Completion and history remain backend-owned.
test('Pi managed startup survives page close and retains history after retirement', async ({ page, browser }, testInfo) => {
  const sessionId = 'pi-browser-exact-id'
  const dock = await prepare({ native_session: nativeId(sessionId) })
  const historyRequests: string[] = []
  page.on('request', r => { if (r.url().includes('/api/agents/history')) historyRequests.push(r.url()) })
  const { dialog, launchId, name } = await beginDockAgent(page, server!, dock.id)
  const report = launchReporter(server!, 'pi', dock.path, sessionId)
  await expect(dialog).not.toContainText(/历史|收录/)
  expect(historyRequests).toEqual([])
  expect((await history()).sessions).toEqual([])
  await page.close()
  await report('launch_identity')
  expect(await readLaunch(server!, launchId)).toMatchObject({ stage: 'initializing', inputSubmitted: false })
  expect(server!.herdrCalls().filter(c => c.kind === 'connect_input')).toHaveLength(0)
  await report('launch_ready')
  expect(await readLaunch(server!, launchId)).toMatchObject({ stage: 'initializing', inputSubmitted: false })
  const connection = await report.register({ sessionName: 'Connect display name' })
  await expect.poll(() => readLaunch(server!, launchId)).toMatchObject({ agentId: connection.agentId, stage: 'succeeded', inputSubmitted: true })
  expect(name).toMatch(/^\[Pi history browser\] dock · [0-9a-f]{6}$/)
  await expect.poll(async () => (await history()).sessions).toMatchObject([{ agentId: connection.agentId, title: name, records: [{ sessionId, cwd: dock.path, displayName: 'Connect display name', sessionName: 'Connect display name', launchTitle: name }] }])
  expect((await currentSnapshot(server!)).sessions).toMatchObject([{ agentId: connection.agentId, sessionId }])
  const reopened = await browser.newPage()
  try {
    await reopened.goto(server!.baseURL)
    await reopened.getByRole('tab', { name: 'agent', exact: true }).click()
    await expect(reopened.getByTestId('session-board')).toContainText('Connect display name')
    await reopened.getByRole('button', { name: '查看 Agent 历史' }).click()
    await expect(reopened.getByRole('row').filter({ hasText: 'Connect display name' })).toBeVisible()
    await expect(reopened.getByRole('button', { name: 'Resume' })).toBeDisabled()
    await reopened.screenshot({ path: testInfo.outputPath('pi-history-managed.png'), fullPage: true })
    await retireAgent(server!, connection)
    await reopened.getByRole('button', { name: '查看当前会话' }).click()
    await expect(reopened.getByTestId('session-board')).not.toContainText('Connect display name')
    await reopened.getByRole('button', { name: '查看 Agent 历史' }).click()
    await expect(reopened.getByRole('row').filter({ hasText: 'Connect display name' })).toBeVisible()
    expect(server!.herdrCalls().filter(c => c.kind === 'connect_input')).toHaveLength(1)
  } finally { await reopened.close() }
})

// P19/P22/P30: startup failures belong to the accepted launch, not history.
for (const failure of ['missing-identity', 'unreadable-header'] as const) {
  test(`Pi ${failure} fails initialization without prompt, late retry or shutdown changes`, { tag: '@time-contract' }, async ({ page }, info) => {
    const sessionId = 'pi-exact-but-too-late'
    const missing = failure === 'missing-identity'
    const dock = await prepare({ native_session: nativeId(sessionId) }, true)
    const file = path.join(root!, 'unavailable-native.jsonl')
    const control = 'pi-control'
    const { launchId, dialog } = await beginDockAgent(page, server!, dock.id)
    const report = launchReporter(server!, 'pi', dock.path, sessionId, missing ? undefined : file)
    const controlAgent = await registerAgent(server!, control, { cwd: dock.path, harness: 'pi' })
    expect((await postAsAgent(server!, '/api/sessions/events', controlAgent, { kind: 'state', data: { value: 'working' } })).status).toBe(200)
    await post('/api/shutdown/monitor', { agentId: controlAgent.agentId, selected: true })
    const before = await currentSnapshot(server!)
    expect(before.shutdown).toMatchObject({ phase: 'none', monitoredAgentIds: [controlAgent.agentId] })
    const saved = await history()
    expect(saved.sessions).toMatchObject([{ agentId: controlAgent.agentId, records: [{ sessionId: control }] }])

    if (missing) {
      // An out-of-order ready report cannot authorize input without identity.
      await report('launch_ready')
      const progress = dialog.getByLabel('发起进度')
      await expect(progress).toContainText('输入就绪已就绪')
      await expect(progress).toContainText('正在等待 Pi 初始化')
      await expect(progress).toContainText('原生会话身份等待确认')
      await expect(progress).toContainText('提交初始指示待提交')
    } else {
      // Missing paths are allowed before first persistence; an incomplete header is not.
      fs.writeFileSync(file, '{"type":')
      await report('launch_identity', 409)
    }
    const failed = dialog.getByTestId('agent-launch-failure')
    // Rejected reports cannot end a launch or substitute for valid admission.
    await expect(failed).toContainText('Agent 接入超时', { timeout: 35_000 })
    await expect(failed).toContainText('初始指示尚未提交；不会自动重发')
    await expect(dialog.getByLabel('发起进度')).toContainText('初始化 Harness未确认')
    await expect(dialog.getByTestId('agent-launch-success')).toHaveCount(0)
    await expect(dialog).not.toContainText(/历史|收录|保存失败/)
    const terminal = await readLaunch(server!, launchId)
    expect(terminal).toMatchObject({ launchId, stage: 'failed', inputSubmitted: false, failure: {
      stage: 'start',
      code: 'herdr-timeout',
      message: expect.stringContaining('native launch and Agent registration'),
    } })

    const reads = server!.herdrCalls().filter(c => c.kind === 'agent_get').length
    if (!missing) fs.writeFileSync(file, JSON.stringify({ type: 'session', id: sessionId, cwd: dock.path }) + '\n')
    await report('launch_identity', 409)
    await report('launch_ready', 409)
    await page.waitForTimeout(600)
    expect(server!.herdrCalls().filter(c => c.kind === 'agent_get')).toHaveLength(reads)
    expect(server!.herdrCalls().filter(c => c.kind === 'connect_input' || c.kind === 'tab_close')).toHaveLength(0)
    expect(await readLaunch(server!, launchId)).toEqual(terminal)
    expect(await history()).toEqual(saved)
    const after = await currentSnapshot(server!)
    expect(after.sessions).toEqual(before.sessions)
    expect(after.shutdown).toMatchObject({ phase: 'none', monitoredAgentIds: [controlAgent.agentId] })
    await info.attach('terminal-launch', { body: JSON.stringify(terminal), contentType: 'application/json' })
    await info.attach('delivered-server-diagnostics', { body: server!.diagnostics(), contentType: 'text/plain' })
  })
}

// Reject persistence at admission, before any initial input is submitted.
test('Pi history save failure does not admit the launch or trigger a write retry', { tag: '@time-contract' }, async ({ page }, info) => {
  const sessionId = 'pi-browser-save-failure'
  const dock = await prepare({ native_session: nativeId(sessionId) })
  const { launchId, dialog } = await beginDockAgent(page, server!, dock.id)
  const report = launchReporter(server!, 'pi', dock.path, sessionId)
  await report('launch_identity')
  const before = await currentSnapshot(server!)
  const restoreWrites = blockHistoryWrites(server!)
  try {
    await report('launch_ready')
    await report.expectHistoryWriteFailure()
    await expect(dialog.getByTestId('agent-launch-success')).toHaveCount(0)
    const response = await fetch(`${server!.baseURL}/api/agents/history`)
    expect(response.status).toBe(200)
    expect((await response.json()).sessions).toEqual([])
    expect(historySnapshot(server!)).toEqual({ agents: [], sessions: [] })
  } finally { restoreWrites() }
  const reads = server!.herdrCalls().filter(c => c.kind === 'agent_get').length
  await page.waitForTimeout(600)
  expect((await history()).sessions).toEqual([])
  expect(historySnapshot(server!)).toEqual({ agents: [], sessions: [] })
  expect(server!.herdrCalls().filter(c => c.kind === 'agent_get')).toHaveLength(reads)
  expect(await readLaunch(server!, launchId)).toMatchObject({ stage: 'failed', failure: { code: 'history-save-failed' }, inputSubmitted: false })
  expect(server!.herdrCalls().filter(c => c.kind === 'connect_input')).toHaveLength(0)
  const after = await currentSnapshot(server!)
  expect(after.sessions).toEqual(before.sessions)
  expect(after.shutdown).toMatchObject({ phase: 'none', monitoredAgentIds: [] })
  await info.attach('delivered-server-diagnostics', { body: server!.diagnostics(), contentType: 'text/plain' })
})
