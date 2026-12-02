import { expect, request, test, type Page, type TestInfo } from '@playwright/test'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fixtureChatId, postChatAgent, registerChat, startServer, type E2EServer } from '../../support/support'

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
        promptReached: server!.herdrCalls().some(c => c.kind === 'agent_prompt' && c.target === creation.agentName),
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
test('independent concurrent registrations keep distinct Chats across restart even when native IDs match', async ({ page }, info) => {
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
        data: { kind: 'register', sessionId, data: { cwd: 'C:/same', agentType, sessionName } },
      })
      expect(response.status()).toBe(200)
      const { chatId, historySaved } = await response.json()
      expect(historySaved, server!.diagnostics()).toBe(true)
      return { chatId, sessionName, agentType, cwd: 'C:/same', records: [expect.objectContaining({ sessionId, agentType, firstRecordedAt: expect.any(Number) })] }
    })
    barrier.resolve()
    const expected = await Promise.all(pending)
    expect(new Set(expected.map(entry => entry.chatId)).size).toBe(8)
    const saved = await history()
    expect(saved.total).toBe(8)
    expect(saved.sessions).toEqual(expect.arrayContaining(expected.map(entry => expect.objectContaining(entry))))
    await server.restart()
    expect(await history()).toEqual(saved)
    await displayedNames(page, work.map(([, , name]) => name))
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

// P26 combined zone-write/connect-write fault partition. A real destination
// publication denial leaves the public register accepted. A failed zone rename must neither
// replace durable metadata nor mutate current registration. Captured production
// diagnostics prove the independent zone attempt actually reached its failure.
for (const agent of ['pi', 'omp'] as const) {
  for (const order of ['connect-zone', 'zone-connect'] as const) {
    for (const intent of ['monitoring', 'countdown'] as const) {
    test(`${agent} ${order} ${intent}: real dual-source write failures preserve current state and durable zone name`, async ({ page }, info) => {
      const id = `${agent}-failure-89ba2000-8000-4000-8000-000000000001`
      const behavior = { native_session: { source: `herdr:${agent}`, agent, kind: 'id', value: id } }
      server = await startServer({ safeShutdown: true, herdr: { behavior } })
      fs.appendFileSync(server.configPath, '\n[shutdown]\ncountdown_seconds = 3600\n')
      await server.restart()
      const zones = await post('/api/zones', { id: 'test/zone', path: root })
      const zone = zones.zones[0].id as string
      const original = await task(agent, 'Durable zone before failure')
      const rejected = await task(agent, 'Zone name that never saved')
      await waitForCreation(await startCreation(zone, original), 'succeeded')
      await expect.poll(async () => (await history()).sessions[0]?.sessionName).toBe('Durable zone before failure')
      const control = await registerChat(server, id, { cwd: 'C:/current-original', agentType: agent, sessionName: 'Current original literal' })
      expect((await postChatAgent(server, '/api/sessions/events', control, { kind: 'state', data: { value: 'working' } })).status).toBe(200)
      await post('/api/shutdown/monitor', { chatId: control.chatId, selected: true })
      if (intent === 'countdown') await post('/api/shutdown/start', undefined)
      const before = await currentSnapshot()
      expect(before.shutdown.phase).toBe(intent === 'monitoring' ? 'none' : 'counting-down')
      expect(before.shutdown.monitoredChatIds).toEqual(intent === 'monitoring' ? [control.chatId] : [])
      const gate = path.join(root, 'failure-release')
      // Let native launch verification finish, but hold host acceptance of
      // the prompt so the independent zone write cannot run before the fault.
      server.setHerdrBehavior({ ...behavior, prompt_gate: { wait_for_file: gate, timeout_ms: 40000 } })
      const creationId = await startCreation(zone, rejected)
      await waitForCreation(creationId, 'submitting')
      const failedLaunchChatId = fixtureChatId(server, id)
      const saved = await history()
      expect(saved.sessions).toHaveLength(3)
      const historyFile = path.join(path.dirname(server.configPath), 'session-history.json')
      const historyBytes = fs.readFileSync(historyFile)
      // Keep prior history readable while denying publication at its destination.
      const protectedPath = process.platform === 'win32' ? historyFile : path.dirname(historyFile)
      const originalMode = fs.statSync(protectedPath).mode
      let warning = ''
      let current = before
      let failedRegistrationChatId = ''
      fs.chmodSync(protectedPath, process.platform === 'win32' ? 0o444 : 0o555)
      try {
        const failedConnect = async () => {
          const receipt = await post('/api/sessions/events', { sessionId: id, kind: 'register', data: { cwd: 'C:/current-after-failure', agentType: agent, sessionName: 'Current accepted despite history failure' } })
          expect(receipt.outcome).toBe('registered')
          expect(receipt.historySaved).toBe(false)
          expect(receipt.historyWarning.code).toBe('history-save-failed')
          failedRegistrationChatId = receipt.chatId
        }
        if (order === 'connect-zone') await failedConnect()
        fs.writeFileSync(gate, 'ready')
        await waitForCreation(creationId, 'succeeded')
        const failure = `creation=${creationId} kind=${agent} chat=${failedLaunchChatId} save-failed`
        await expect.poll(() => server!.diagnostics()).toContain(failure)
        warning = server.diagnostics().split('\n').find(line => line.includes(failure))!
        if (order === 'zone-connect') await failedConnect()
        current = await currentSnapshot()
        expect(current.sessions).toHaveLength(4)
        expect(current.sessions.find((entry: { chatId: string }) => entry.chatId === failedRegistrationChatId)).toMatchObject({ sessionId: id, sessionName: 'Current accepted despite history failure', cwd: 'C:/current-after-failure', online: true })
        expect(current.sessions.find((entry: { chatId: string }) => entry.chatId === control.chatId)).toMatchObject({ sessionId: id, state: 'working' })
        for (const field of ['phase', 'monitoredChatIds', 'arrangementId', 'deadline']) {
          expect(current.shutdown[field]).toEqual(before.shutdown[field])
        }
        expect(await history()).toEqual(saved)
        expect(fs.readFileSync(historyFile)).toEqual(historyBytes)
      } finally { fs.chmodSync(protectedPath, originalMode) }
      const retry = await registerChat(server, id, { cwd: 'C:/recovered-current', agentType: agent, sessionName: 'Independent recovered history' })
      const recovered = await history()
      expect(recovered.total).toBe(4)
      expect(recovered.sessions.filter((entry: { chatId: string }) => entry.chatId !== retry.chatId)).toEqual(saved.sessions)
      expect(recovered.sessions.find((entry: { chatId: string }) => entry.chatId === retry.chatId)).toMatchObject({ sessionName: 'Independent recovered history', cwd: 'C:/recovered-current', records: [{ sessionId: id, agentType }] })
      await evidence(info, 'actual-zone-write-warning', { warning })
      await evidence(info, 'combined-failure-history', recovered)
      const afterRecovery = await currentSnapshot()
      for (const field of ['phase', 'monitoredChatIds', 'arrangementId', 'deadline']) {
        expect(afterRecovery.shutdown[field]).toEqual(before.shutdown[field])
      }
      await server.restart()
      expect(await history()).toEqual(recovered)
      const restarted = await currentSnapshot()
      expect(restarted.sessions).toEqual([])
      expect(restarted.shutdown.phase).toBe('none')
      expect(restarted.shutdown.monitoredChatIds).toEqual([])
      await evidence(info, 'combined-current-and-shutdown-observations', { before, afterFailures: current, afterRecovery, afterRestart: restarted })
      // A live countdown intentionally owns a modal. Do not cancel it to reach
      // history: restart it while still active, prove intent is gone, then read.
      await displayedNames(page, recovered.sessions.map((entry: { chatId: string; sessionName: string | null }) => entry.sessionName ?? entry.chatId))
      await page.screenshot({ path: info.outputPath('combined-failure-final-name.png'), fullPage: true })
    })
    }
  }
}

async function displayedNames(page: Page, names: string[]) {
  await page.goto(server!.baseURL)
  await page.getByRole('button', { name: '查看历史会话' }).click()
  const rows = page.locator('.history-table tbody tr td:first-child')
  await expect(rows).toHaveCount(names.length)
  expect((await rows.allTextContents()).sort()).toEqual([...names].sort())
}

// Independent registration and managed startup can report the same native ID.
// Preserve all Chat identities and their own names regardless of write order.
for (const agent of ['pi', 'omp'] as const) {
  for (const order of ['connect-zone', 'zone-connect', 'simultaneous'] as const) {
    test(`${agent} ${order}: managed launch and independent registration sharing a native ID stay distinct after restart`, async ({ page }, info) => {
      const id = `${agent}-a4878910-1be8-4d12-bccc-000000000001`
      const other = `${agent}-a4878910-1be8-4d12-bccc-000000000002`
      const crossAgent = `other-a4878910-1be8-4d12-bccc-000000000003`
      const gate = path.join(root, 'prompt-accepted')
      const behavior = { native_session: { source: `herdr:${agent}`, agent, kind: 'id', value: id } }
      server = await startServer({ herdr: { behavior: { ...behavior, prompt_gate: { wait_for_file: gate, timeout_ms: 40000 } } } })
      const zones = await post('/api/zones', { id: 'test/zone', path: root })
      const zone = zones.zones[0].id as string
      const first = await task(agent, 'Zone original literal')
      const renamed = await task(agent, 'Zone renamed literal')
      const connect = () => registerChat(server!, id, { cwd: root, sessionName: 'Connect original literal', agentType: agent })
      if (order === 'connect-zone') await connect()
      const creationId = await startCreation(zone, first)
      await waitForCreation(creationId, 'submitting')
      const firstChatId = fixtureChatId(server, id)
      expect((await history()).total).toBe(order === 'connect-zone' ? 2 : 1)
      if (order === 'simultaneous') {
        // Start the independent connect request before releasing prompt
        // acceptance, which lets the backend's zone-history producer proceed.
        const arrival = connect()
        fs.writeFileSync(gate, 'ready')
        await arrival
      } else {
        fs.writeFileSync(gate, 'ready')
      }
      await waitForCreation(creationId, 'succeeded')
      if (order === 'zone-connect') await connect()
      const historyAfterFirst = await history()
      expect(historyAfterFirst.sessions.find((entry: { chatId: string }) => entry.chatId === firstChatId)).toMatchObject({ sessionName: 'Zone original literal', records: [{ sessionId: id, agentType: agent }] })
      const firstEntry = historyAfterFirst.sessions.find((entry: { chatId: string }) => entry.chatId === firstChatId)
      const decoy = await registerChat(server, other, { cwd: root, sessionName: 'Connect decoy literal', agentType: agent })
      const otherAgent = agent === 'pi' ? 'omp' : 'pi'
      const decoyOtherAgent = await registerChat(server, crossAgent, { cwd: root, sessionName: 'Connect other agent', agentType: otherAgent })
      server.setHerdrBehavior(behavior)
      await waitForCreation(await startCreation(zone, renamed), 'succeeded')
      const renamedChatId = fixtureChatId(server, id)
      expect(renamedChatId).not.toBe(firstChatId)
      const saved = await history()
      expect(saved.total).toBe(5)
      const byChat = (chatId: string) => saved.sessions.find((entry: { chatId: string }) => entry.chatId === chatId)
      expect(byChat(renamedChatId)).toMatchObject({ sessionName: 'Zone renamed literal', records: [{ sessionId: id, agentType: agent }], originalWorkspaceId: 'w-target' })
      expect(byChat(firstChatId)).toEqual(firstEntry)
      expect(byChat(decoy.chatId)).toMatchObject({ sessionName: 'Connect decoy literal', records: [{ sessionId: other, agentType: agent }] })
      expect(byChat(decoyOtherAgent.chatId)).toMatchObject({ sessionName: 'Connect other agent', records: [{ sessionId: crossAgent, agentType: otherAgent }] })
      const names = ['Zone original literal', 'Zone renamed literal', 'Connect original literal', 'Connect decoy literal', 'Connect other agent']
      await displayedNames(page, names)
      await page.screenshot({ path: info.outputPath('cross-source-final-names.png'), fullPage: true })
      await server.restart()
      expect(await history()).toEqual(saved)
      await displayedNames(page, names)
      await evidence(info, 'durable-history', saved)
    })
  }
}
