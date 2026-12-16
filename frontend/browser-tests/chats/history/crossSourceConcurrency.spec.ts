import { expect, request, test, type Page, type TestInfo } from '@playwright/test'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fixtureChatConnection, postChatAgent, registerChat, retireChat, startServer, type E2EServer } from '../../support/support'
import { launchReporter } from './zoneHistoryLaunch'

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
  const response = await fetch(`${server!.baseURL}/api/chats/history`)
  expect(response.status).toBe(200)
  return response.json()
}
async function task(agent: string, name: string) {
  const saved = await post('/api/tasks', { name, chatName: name, agent, model: 'default', thinking: 'default', skill: null, prompt: '' })
  return saved.tasks.find((item: { name: string }) => item.name === name).id as string
}
async function startCreation(zone: string, taskId: string): Promise<string> {
  const preview = await post('/api/chats/preview', { zone, taskId })
  const accepted = await post('/api/chats', { zone, taskId, chatNo: preview.chatNo, input: '/settings' })
  return accepted.id
}
async function waitForCreation(id: string, stage: 'submitting' | 'succeeded') {
  const started = Date.now()
  let lastCreation: unknown
  try {
    await expect.poll(async () => {
      const response = await fetch(`${server!.baseURL}/api/chats/${id}`)
      expect(response.status).toBe(200)
      const creation = await response.json()
      lastCreation = creation
      return {
        stage: creation.stage,
        inputSubmitted: creation.inputSubmitted,
        promptReached: server!.herdrCalls().some(c => c.kind === 'connect_input' && c.chatId === creation.chatId),
      }
    }).toEqual({ stage, inputSubmitted: stage === 'succeeded', promptReached: true })
  } catch (error) {
    await evidence(test.info(), `chat-creation-${id}-${stage}`, {
      elapsedMs: Date.now() - started, creation: lastCreation,
      calls: server!.herdrCalls(), diagnostics: server!.diagnostics(),
    })
    throw error
  }
}
test('concurrent registrations allow one connection per native identity and retain distinct Chats across restart', async ({ page }, info) => {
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
    const pending = work.map(async ([sessionId, agentType, sessionName], i) => {
      await barrier.promise
      const response = await clients[i].post(`${server!.baseURL}/api/sessions/events`, {
        data: { kind: 'register', sessionId, data: { cwd: 'C:/same', agentType, sessionName, forkSources: [{ kind: 'root', sessionId }] } },
      })
      const body = await response.json()
      if (sessionId === 'shared-native-0001' && response.status() === 409) {
        expect(body.code).toBe('session-occupied')
        return null
      }
      expect(response.status()).toBe(200)
      expect(body.historySaved).toBe(true)
      return { chatId: body.chatId, sessionName, records: [expect.objectContaining({ sessionId, agentType, cwd: 'C:/same', firstRecordedAt: expect.any(Number) })] }
    })
    barrier.resolve()
    const expected = (await Promise.all(pending)).filter(entry => entry !== null)
    expect(new Set(expected.map(entry => entry.chatId)).size).toBe(7)
    const saved = await history()
    expect(saved.total).toBe(7)
    for (const { chatId, records } of expected) {
      expect(saved.sessions.find((row: { chatId: string }) => row.chatId === chatId)?.records).toEqual(records)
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
for (const agent of ['pi', 'omp'] as const) {
  for (const order of ['connect-zone', 'zone-connect'] as const) {
    for (const intent of ['monitoring', 'countdown'] as const) {
      test(`${agent} ${order} ${intent}: real dual-source write failures preserve current state and durable zone name`, async ({ page }, info) => {
        const id = `${agent}-write-failure`
        const behavior = { native_session: { source: `herdr:${agent}`, agent, kind: 'id', value: id } }
        server = await startServer({ safeShutdown: true, herdr: { behavior } })
        fs.appendFileSync(server.configPath, '\n[shutdown]\ncountdown_seconds = 3600\n')
        await server.restart()
        const zone = (await post('/api/zones', { id: 'test/zone', path: root })).zones[0]
        const taskId = await task(agent, 'Durable zone before failure')
        await waitForCreation(await startCreation(zone.id, taskId), 'succeeded')
        const original = fixtureChatConnection(server, { sessionId: id })
        await retireChat(server, original)
        const control = await registerChat(server, 'monitor-control', { cwd: root, agentType: agent, sessionName: 'Current original literal' })
        expect((await postChatAgent(server, '/api/sessions/events', control, { kind: 'state', data: { value: 'working' } })).status).toBe(200)
        await post('/api/shutdown/monitor', { chatId: control.chatId, selected: true })
        if (intent === 'countdown') await post('/api/shutdown/start', undefined)
        const before = await currentSnapshot()
        expect(before.shutdown.phase).toBe(intent === 'monitoring' ? 'none' : 'counting-down')
        expect(before.shutdown.monitoredChatIds).toEqual(intent === 'monitoring' ? [control.chatId] : [])
        const rejected = `${agent}-rejected-write`
        server.setHerdrBehavior({ manual_launch_events: true, native_session: { ...behavior.native_session, value: rejected } })
        const creation = await startCreation(zone.id, taskId)
        await expect.poll(async () => (await (await fetch(`${server!.baseURL}/api/chats/${creation}`)).json()).stage).toBe('initializing')
        const reporter = launchReporter(server, agent, zone.path, rejected)
        const saved = await history()
        const historyFile = path.join(path.dirname(server.configPath), 'session-history.json')
        const bytes = fs.readFileSync(historyFile)
        const protectedPath = process.platform === 'win32' ? historyFile : path.dirname(historyFile)
        const mode = fs.statSync(protectedPath).mode
        const failedConnect = async () => {
          const response = await fetch(`${server!.baseURL}/api/sessions/events`, {
            method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({
              sessionId: id, kind: 'register', data: { cwd: 'C:/not-saved', agentType: agent, sessionName: 'Not saved' },
            }),
          })
          expect(response.status).toBe(500)
          const body = await response.json()
          expect(body.code).toBe('history-save-failed')
          expect(body).not.toHaveProperty('token')
        }
        fs.chmodSync(protectedPath, process.platform === 'win32' ? 0o444 : 0o555)
        try {
          if (order === 'connect-zone') await failedConnect()
          await reporter('launch_identity')
          await reporter('launch_ready')
          await reporter.expectHistoryWriteFailure()
          if (order === 'zone-connect') await failedConnect()
          expect(fs.readFileSync(historyFile)).toEqual(bytes)
          expect(await history()).toEqual(saved)
        } finally { fs.chmodSync(protectedPath, mode) }
        expect(server.herdrCalls().filter(call => call.kind === 'connect_input')).toHaveLength(1)
        const current = await currentSnapshot()
        expect(current.sessions).toEqual(before.sessions)
        for (const name of ['phase', 'monitoredChatIds', 'arrangementId', 'deadline']) {
          expect(current.shutdown[name]).toEqual(before.shutdown[name])
        }
        await server.restart()
        expect(await history()).toEqual(saved)
        expect((await currentSnapshot()).sessions).toEqual([])
        await displayedNames(page, ['Durable zone before failure', 'Current original literal'])
        await evidence(info, 'combined-failure-history', saved)
      })
    }
  }
}

async function displayedNames(page: Page, names: string[]) {
  await page.goto(server!.baseURL)
  await page.getByRole('tab', { name: 'chat', exact: true }).click()
  await page.getByRole('button', { name: '查看历史会话' }).click()
  const rows = page.locator('.history-table tbody tr td:first-child')
  await expect(rows).toHaveCount(names.length)
  expect((await rows.allTextContents()).sort()).toEqual([...names].sort())
}

// Managed launch and manual reconnect use one persistent identity, never two simultaneous admissions.
for (const agent of ['pi', 'omp'] as const) {
  for (const order of ['connect-zone', 'zone-connect', 'simultaneous'] as const) {
    test(`${agent} ${order}: managed launch and manual registration share one stable Chat`, async ({ page }, info) => {
      const id = `${agent}-shared-native`
      const gate = path.join(root, 'prompt-accepted')
      const behavior = { native_session: { source: `herdr:${agent}`, agent, kind: 'id', value: id } }
      server = await startServer({ herdr: { behavior: { ...behavior, prompt_gate: { wait_for_file: gate, timeout_ms: 40000 } } } })
      const zone = (await post('/api/zones', { id: 'test/zone', path: root })).zones[0].id as string
      const taskId = await task(agent, 'Zone original literal')
      const connectData = { cwd: root, sessionName: 'Native title', agentType: agent }
      const first = order === 'connect-zone' ? await registerChat(server, id, connectData) : undefined
      if (first) await retireChat(server, first)
      const creation = await startCreation(zone, taskId)
      await waitForCreation(creation, 'submitting')
      const managed = fixtureChatConnection(server, { sessionId: id })
      if (first) expect(managed.chatId).toBe(first.chatId)
      if (order === 'simultaneous') {
        const duplicate = await fetch(`${server.baseURL}/api/sessions/events`, {
          method: 'POST', headers: { 'content-type': 'application/json' },
          body: JSON.stringify({ kind: 'register', sessionId: id, data: connectData }),
        })
        expect(duplicate.status).toBe(409)
        expect((await duplicate.json()).code).toBe('session-occupied')
      }
      fs.writeFileSync(gate, 'ready')
      await waitForCreation(creation, 'succeeded')
      await retireChat(server, managed)
      const manual = await registerChat(server, id, connectData)
      expect(manual.chatId).toBe(managed.chatId)
      const otherAgent = agent === 'pi' ? 'omp' : 'pi'
      const otherHost = await registerChat(server, id, { ...connectData, agentType: otherAgent, sessionName: 'Other host title' })
      expect(otherHost.chatId).not.toBe(manual.chatId)
      const saved = await history()
      expect(saved.total).toBe(2)
      const byId = (chatId: string) => saved.sessions.find((row: { chatId: string }) => row.chatId === chatId)
      expect(byId(managed.chatId).records).toMatchObject([{ sessionId: id, agentType: agent, sessionName: 'Native title', launchTitle: 'Zone original literal', sourceTaskId: taskId }])
      expect(byId(otherHost.chatId).records).toMatchObject([{ sessionId: id, agentType: otherAgent, sessionName: 'Other host title' }])
      await server.restart()
      expect(await history()).toEqual(saved)
      await displayedNames(page, ['Zone original literal', 'Other host title'])
      await evidence(info, 'durable-history', saved)
    })
  }
}
