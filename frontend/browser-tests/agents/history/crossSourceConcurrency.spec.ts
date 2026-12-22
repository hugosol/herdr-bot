import { expect, request, test, type Page, type TestInfo } from '@playwright/test'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fixtureAgentConnection, postAsAgent, registerAgent, retireAgent, startServer, type E2EServer } from '../../support/support'
import { blockHistoryWrites, historySnapshot } from '../../support/history'
import { launchReporter } from './dockHistoryLaunch'

// Approved seams S1/S2: delivered browser, independent HTTP clients and an
// isolated backend process restart. Only external Herdr identity is controlled;
// tickets 05/06 own the real S4 identity chain. Never invoke shutdown here.
let server: E2EServer | null = null
let root: string

test.beforeEach(() => { root = fs.mkdtempSync(path.join(os.tmpdir(), 'cross-source-history-')) })
test.afterEach(async () => {
  try { await server?.cleanup() }
  finally {
    server = null
    fs.rmSync(root, { recursive: true, force: true })
  }
})
async function post(endpoint: string, body: unknown) {
  const response = await fetch(`${server!.baseURL}${endpoint}`, {
    method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body),
  })
  expect(response.ok, await response.clone().text()).toBe(true)
  return response.json()
}
async function evidence(info: TestInfo, name: string, value: unknown) {
  const file = info.outputPath(`${name}.json`)
  fs.writeFileSync(file, JSON.stringify(value, null, 2))
  await info.attach(name, { path: file, contentType: 'application/json' })
}
async function history() {
  const response = await fetch(`${server!.baseURL}/api/agents/history`)
  expect(response.status).toBe(200)
  return response.json()
}
async function task(harness: string, name: string) {
  const saved = await post('/api/tasks', { name, harness, model: 'default', thinking: 'default', skill: null, prompt: '' })
  return saved.tasks.find((item: { name: string }) => item.name === name).id as string
}
async function startLaunch(dock: string, taskId: string): Promise<{ launchId: string; name: string }> {
  const preview = await post('/api/agents/preview', { dock, taskId })
  const accepted = await post('/api/agents', { dock, taskId, agentNo: preview.agentNo, input: '/settings' })
  return { launchId: accepted.launchId, name: preview.name }
}
async function waitForLaunch(launchId: string, stage: 'submitting' | 'succeeded') {
  const started = Date.now()
  let lastLaunch: unknown
  try {
    await expect.poll(async () => {
      const response = await fetch(`${server!.baseURL}/api/agents/${launchId}`)
      expect(response.status).toBe(200)
      const launch = await response.json()
      lastLaunch = launch
      return {
        stage: launch.stage,
        inputSubmitted: launch.inputSubmitted,
        promptReached: server!.herdrCalls().some(c => c.kind === 'connect_input' && c.agentId === launch.agentId),
      }
    }).toEqual({ stage, inputSubmitted: stage === 'succeeded', promptReached: true })
  } catch (error) {
    await evidence(test.info(), `agent-launch-${launchId}-${stage}`, {
      elapsedMs: Date.now() - started, launch: lastLaunch,
      calls: server!.herdrCalls(), diagnostics: server!.diagnostics(),
    })
    throw error
  }
}
test('concurrent registrations allow one connection per native identity and retain distinct Agents across restart', async ({ page }, info) => {
  server = await startServer()
  const clients = await Promise.all(Array.from({ length: 8 }, () => request.newContext()))
  try {
    const barrier = Promise.withResolvers<void>()
    const work = [
      ['parallel-0001', 'pi', 'Parallel identical'],
      ['parallel-0002', 'pi', 'Parallel identical'],
      ['parallel-0003', 'omp', 'Parallel identical'],
      ['parallel-0004', 'omp', 'Parallel identical'],
      ['parallel-0005', 'pi', 'Parallel identical'],
      ['parallel-0006', 'omp', 'Parallel identical'],
      ['shared-native-0001', 'omp', 'Shared first literal'],
      ['shared-native-0001', 'omp', 'Shared second literal'],
    ] as const
    const pending = work.map(async ([sessionId, harness, sessionName], i) => {
      await barrier.promise
      const response = await clients[i].post(`${server!.baseURL}/api/sessions/events`, {
        data: { kind: 'register', sessionId, data: { cwd: 'C:/same', harness, sessionName, forkSources: [{ kind: 'root', sessionId }] } },
      })
      const body = await response.json()
      if (sessionId === 'shared-native-0001' && response.status() === 409) {
        expect(body.code).toBe('session-occupied')
        return null
      }
      expect(response.status()).toBe(200)
      expect(body.historySaved).toBe(true)
      return { agentId: body.agentId, sessionName, records: [expect.objectContaining({ sessionId, harness, cwd: 'C:/same', firstRecordedAt: expect.any(Number) })] }
    })
    barrier.resolve()
    const expected = (await Promise.all(pending)).filter(entry => entry !== null)
    expect(new Set(expected.map(entry => entry.agentId)).size).toBe(7)
    const saved = await history()
    expect(saved.total).toBe(7)
    for (const { agentId, records } of expected) {
      expect(saved.sessions.find((row: { agentId: string }) => row.agentId === agentId)?.records).toEqual(records)
    }
    await server.restart()
    expect(await history()).toEqual(saved)
    const shared = saved.sessions.find((row: { records: { sessionId: string }[] }) => row.records.some(record => record.sessionId === 'shared-native-0001'))
    expect(['Shared first literal', 'Shared second literal']).toContain(shared.records[0].sessionName)
    await displayedNames(page, [...work.slice(0, 6).map(([, , name]) => name), shared.records[0].sessionName])
    await page.screenshot({ path: info.outputPath('concurrent-history-after-restart.png'), fullPage: true })
    await evidence(info, 'concurrent-durable-history', saved)
  } finally { await Promise.all(clients.map(client => client.dispose())) }
})

async function currentSnapshot() {
  const response = await fetch(`${server!.baseURL}/api/sessions/events`)
  expect(response.status).toBe(200)
  const reader = response.body!.getReader()
  const decoder = new TextDecoder()
  let text = ''
  try {
    while (!text.includes('\n\n')) {
      const chunk = await reader.read()
      expect(chunk.done).toBe(false)
      text += decoder.decode(chunk.value, { stream: true }).replace(/\r/g, '')
    }
    return JSON.parse(text.split('\n').find(line => line.startsWith('data:'))!.slice(5))
  } finally { await reader.cancel() }
}

// A failed managed or manual history write must deny admission without affecting an existing monitor or countdown.
for (const harness of ['pi', 'omp'] as const) {
  for (const order of ['connect-dock', 'dock-connect'] as const) {
    for (const intent of ['monitoring', 'countdown'] as const) {
      test(`${harness} ${order} ${intent}: real dual-source write failures preserve current state and durable dock name`, async ({ page }, info) => {
        const id = `${harness}-write-failure`
        const behavior = { native_session: { source: `herdr:${harness}`, agent: harness, kind: 'id', value: id } }
        server = await startServer({ safeShutdown: true, herdr: { behavior } })
        fs.appendFileSync(server.configPath, '\n[shutdown]\ncountdown_seconds = 3600\n')
        await server.restart()
        const dock = (await post('/api/docks', { id: 'test/dock', path: root })).docks[0]
        const taskId = await task(harness, 'Durable dock before failure')
        const originalLaunch = await startLaunch(dock.id, taskId)
        await waitForLaunch(originalLaunch.launchId, 'succeeded')
        const original = fixtureAgentConnection(server, { sessionId: id })
        await retireAgent(server, original)
        const control = await registerAgent(server, 'monitor-control', { cwd: root, harness, sessionName: 'Current original literal' })
        expect((await postAsAgent(server, '/api/sessions/events', control, { kind: 'state', data: { value: 'working' } })).status).toBe(200)
        await post('/api/shutdown/monitor', { agentId: control.agentId, selected: true })
        if (intent === 'countdown') await post('/api/shutdown/start', undefined)
        const before = await currentSnapshot()
        expect(before.shutdown.phase).toBe(intent === 'monitoring' ? 'none' : 'counting-down')
        expect(before.shutdown.monitoredAgentIds).toEqual(intent === 'monitoring' ? [control.agentId] : [])
        const rejected = `${harness}-rejected-write`
        server.setHerdrBehavior({ manual_launch_events: true, native_session: { ...behavior.native_session, value: rejected } })
        const { launchId } = await startLaunch(dock.id, taskId)
        await expect.poll(async () => (await (await fetch(`${server!.baseURL}/api/agents/${launchId}`)).json()).stage).toBe('initializing')
        const reporter = launchReporter(server, harness, dock.path, rejected)
        const saved = await history()
        const stored = historySnapshot(server)
        const failedConnect = async () => {
          const response = await fetch(`${server!.baseURL}/api/sessions/events`, {
            method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({
              sessionId: id, kind: 'register', data: { cwd: 'C:/not-saved', harness, sessionName: 'Not saved' },
            }),
          })
          expect(response.status).toBe(500)
          const body = await response.json()
          expect(body.code).toBe('history-save-failed')
          expect(body).not.toHaveProperty('token')
        }
        const restoreWrites = blockHistoryWrites(server)
        try {
          if (order === 'connect-dock') await failedConnect()
          await reporter('launch_identity')
          await reporter('launch_ready')
          await reporter.expectHistoryWriteFailure()
          if (order === 'dock-connect') await failedConnect()
          expect(historySnapshot(server)).toEqual(stored)
          expect(await history()).toEqual(saved)
        } finally { restoreWrites() }
        expect(server.herdrCalls().filter(call => call.kind === 'connect_input')).toHaveLength(1)
        const current = await currentSnapshot()
        expect(current.sessions).toEqual(before.sessions)
        for (const name of ['phase', 'monitoredAgentIds', 'arrangementId', 'deadline']) {
          expect(current.shutdown[name]).toEqual(before.shutdown[name])
        }
        await server.restart()
        expect(await history()).toEqual(saved)
        expect((await currentSnapshot()).sessions).toEqual([])
        await displayedNames(page, [originalLaunch.name, 'Current original literal'])
        await evidence(info, 'combined-failure-history', saved)
      })
    }
  }
}

async function displayedNames(page: Page, names: string[]) {
  await page.goto(server!.baseURL)
  await page.getByRole('tab', { name: 'agent', exact: true }).click()
  await page.getByRole('button', { name: '查看 Agent 历史' }).click()
  const rows = page.locator('.history-table tbody tr td:first-child')
  await expect(rows).toHaveCount(names.length)
  expect((await rows.allTextContents()).sort()).toEqual([...names].sort())
}

// Managed launch and manual reconnect use one persistent identity, never two simultaneous admissions.
for (const harness of ['pi', 'omp'] as const) {
  for (const order of ['connect-dock', 'dock-connect', 'simultaneous'] as const) {
    test(`${harness} ${order}: managed launch and manual registration share one stable Agent`, async ({ page }, info) => {
      const id = `${harness}-shared-native`
      const gate = path.join(root, 'prompt-accepted')
      const behavior = { native_session: { source: `herdr:${harness}`, agent: harness, kind: 'id', value: id } }
      server = await startServer({ herdr: { behavior: { ...behavior, prompt_gate: { wait_for_file: gate, timeout_ms: 40000 } } } })
      const dock = (await post('/api/docks', { id: 'test/dock', path: root })).docks[0].id as string
      const taskId = await task(harness, 'Dock original literal')
      const connectData = { cwd: root, sessionName: 'Native title', harness }
      const first = order === 'connect-dock' ? await registerAgent(server, id, connectData) : undefined
      if (first) await retireAgent(server, first)
      const { launchId, name: launchTitle } = await startLaunch(dock, taskId)
      expect(launchTitle).toMatch(/^\[Dock original literal\] dock · [0-9a-f]{6}$/)
      await waitForLaunch(launchId, 'submitting')
      const managed = fixtureAgentConnection(server, { sessionId: id })
      if (first) expect(managed.agentId).toBe(first.agentId)
      if (order === 'simultaneous') {
        const duplicate = await fetch(`${server.baseURL}/api/sessions/events`, {
          method: 'POST', headers: { 'content-type': 'application/json' },
          body: JSON.stringify({ kind: 'register', sessionId: id, data: connectData }),
        })
        expect(duplicate.status).toBe(409)
        expect((await duplicate.json()).code).toBe('session-occupied')
      }
      fs.writeFileSync(gate, 'ready')
      await waitForLaunch(launchId, 'succeeded')
      await retireAgent(server, managed)
      const manual = await registerAgent(server, id, connectData)
      expect(manual.agentId).toBe(managed.agentId)
      const otherHarness = harness === 'pi' ? 'omp' : 'pi'
      const otherHost = await registerAgent(server, id, { ...connectData, harness: otherHarness, sessionName: 'Other host title' })
      expect(otherHost.agentId).not.toBe(manual.agentId)
      const saved = await history()
      expect(saved.total).toBe(2)
      const byId = (agentId: string) => saved.sessions.find((row: { agentId: string }) => row.agentId === agentId)
      expect(byId(managed.agentId).records).toMatchObject([{ sessionId: id, harness, sessionName: 'Native title', launchTitle, sourceTaskId: taskId }])
      expect(byId(otherHost.agentId).records).toMatchObject([{ sessionId: id, harness: otherHarness, sessionName: 'Other host title' }])
      await server.restart()
      expect(await history()).toEqual(saved)
      await displayedNames(page, [launchTitle, 'Other host title'])
      await evidence(info, 'durable-history', saved)
    })
  }
}
