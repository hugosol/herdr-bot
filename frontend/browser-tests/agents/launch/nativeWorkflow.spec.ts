import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, test } from '@playwright/test'
import { startLoopbackHttpServer, startServer } from '../../support/support'
import { registerMapWorker } from './nativeMapWorker'
import { selectAgentOption } from '../../support/ui'

const agentsPath = '/api/agents/console'

// Only model decisions are controlled. The page, transport, SDK and SQLite are real.
test('native candidate approval survives page and execution reopen without a second delegation', async ({ page }, info) => {
  const module = process.env.NATIVE_WORKFLOW_MODULE
  if (!module || !path.isAbsolute(module) || !fs.existsSync(module)) throw new Error('Set NATIVE_WORKFLOW_MODULE to the candidate build:native-workflow bundle')
  let managerTaskId = ''
  const captured: unknown[] = []
  const provider = await startLoopbackHttpServer(async (request, response) => {
    if (request.method !== 'POST' || request.url !== '/v1/chat/completions' || request.headers.authorization !== 'Bearer owned-native-approval') {
      response.writeHead(400).end()
      return
    }
    const chunks: Buffer[] = []
    for await (const chunk of request) chunks.push(chunk)
    const body = JSON.parse(Buffer.concat(chunks).toString())
    captured.push(body)
    const messages = body.messages as { role: string; content: unknown }[]
    const lastUser = messages.findLastIndex(message => message.role === 'user' && JSON.stringify(message.content).includes('NATIVE-DELEGATE-'))
    const delegate = lastUser !== -1 && !messages.slice(lastUser + 1).some(message => message.role === 'tool')
    const delta = delegate ? { role: 'assistant', tool_calls: [{ index: 0, id: 'delegate-' + captured.length, type: 'function',
      function: { name: 'chief_delegate', arguments: JSON.stringify({ botId: 'approval-map', dockId: 'native-dock', input: 'Owned approval recovery acceptance.', materials: [], managerTaskId }) } }] }
      : { role: 'assistant', content: '已处理本次请求。' }
    const frame = (delta: object, finish_reason: string | null) => 'data: ' + JSON.stringify({ id: 'native-approval', object: 'chat.completion.chunk',
      created: 1, model: 'mechanical', choices: [{ index: 0, delta, finish_reason }] }) + '\n\n'
    response.writeHead(200, { 'content-type': 'text/event-stream' })
    response.end(frame(delta, null) + frame({}, delegate ? 'tool_calls' : 'stop') + 'data: [DONE]\n\n')
  })
  const server = await startServer()
  const streams = new Set<() => void>()
  const relay = await startLoopbackHttpServer(async (request, response) => {
    const controller = new AbortController()
    const disconnect = () => response.destroy()
    response.once('close', () => { controller.abort(); streams.delete(disconnect) })
    if (request.url?.startsWith(agentsPath + '/events?')) streams.add(disconnect)
    try {
      const headers = new Headers()
      if (request.headers['content-type']) headers.set('content-type', request.headers['content-type'])
      const chunks: Buffer[] = []
      if (request.method === 'POST') for await (const chunk of request) chunks.push(chunk)
      const upstream = await fetch(server.baseURL + request.url, { method: request.method, headers,
        body: chunks.length ? Buffer.concat(chunks) : undefined, signal: controller.signal })
      response.writeHead(upstream.status, { 'content-type': upstream.headers.get('content-type') ?? 'application/octet-stream' })
      if (upstream.body) for await (const chunk of upstream.body) response.write(chunk)
      response.end()
    } catch (error) {
      if (!controller.signal.aborted) response.destroy(error instanceof Error ? error : undefined)
    }
  })
  try {
    const directory = path.dirname(server.localConfigPath)
    const dock = path.join(directory, 'native-dock')
    fs.mkdirSync(dock)
    fs.writeFileSync(path.join(directory, 'auth.json'), JSON.stringify({ fixture: { type: 'api_key', key: 'owned-native-approval' } }))
    fs.writeFileSync(path.join(directory, 'models.json'), JSON.stringify({ providers: { fixture: {
      baseUrl: provider.baseURL + '/v1', api: 'openai-completions', models: [{ id: 'mechanical' }],
    } } }))
    const maps = path.join(server.cwd, 'meta-data/workflow-maps')
    fs.mkdirSync(maps, { recursive: true })
    const bots = path.join(server.cwd, 'meta-data/bots')
    fs.mkdirSync(bots, { recursive: true })
    fs.writeFileSync(path.join(bots, 'approval-map.json'), JSON.stringify({ id: 'approval-map', name: 'Approval Map', visible: true,
      when: '', description: '', input_rule: '', output_rule: '', map_file: 'approval.json' }))
    fs.writeFileSync(path.join(maps, 'approval.json'), JSON.stringify({
      title: 'Approval fixture', description: '', variables: [], nodes: { worker: {
        title: 'Unused worker', bot_id: 'native-fixture', input_message: '', dock: 'native-dock', blocked_by: [], auto_approved: false,
      } },
    }))
    fs.appendFileSync(server.metadataFile, '\n[[models]]\nid = "native-model"\nlabel = "Native tracer"\nprovider_model = "fixture/mechanical"\nthinking = { pi-durable = ["off"] }\n')
    const project = fileURLToPath(new URL('../../../../', import.meta.url))
    fs.appendFileSync(server.localConfigPath, '\nproject = ' + JSON.stringify(project) + '\n[core.agent.pi-durable]\nauth_file = "auth.json"\n[core.agent.pi-durable.native_workflow]\nmodule = ' +
      JSON.stringify(module) + '\n')
    await server.restart()
    const dockReply = await page.request.post(relay.baseURL + '/api/docks', { data: { id: 'native-dock', path: dock } })
    expect(dockReply.ok(), await dockReply.text()).toBe(true)
    await registerMapWorker(page.request, relay.baseURL, bots)
    const managerReply = await page.request.post(relay.baseURL + '/api/tasks', { data: {
      name: 'Native approval manager', taskType: 'manager', harness: 'pi-durable',
      model: 'native-model', thinking: 'off', skill: null, prompt: '',
    } })
    expect(managerReply.ok(), await managerReply.text()).toBe(true)
    managerTaskId = (await managerReply.json()).tasks.find((task: { name: string }) => task.name === 'Native approval manager').id
    const taskReply = await page.request.post(relay.baseURL + '/api/tasks', { data: {
      name: 'Native chief', taskType: 'chief', harness: 'pi-durable', defaultDock: 'native-dock',
      model: 'native-model', thinking: 'off', skill: null, prompt: '',
    } })
    expect(taskReply.ok(), await taskReply.text()).toBe(true)
    await page.goto(relay.baseURL)
    await page.getByRole('button', { name: 'chief bot', exact: true }).click()
    const chiefTask = (await taskReply.json()).tasks.find((item: { name: string }) => item.name === 'Native chief')
    await selectAgentOption(page.getByTestId('task'), chiefTask.id)
    await selectAgentOption(page.getByTestId('agent-dock'), 'native-dock')
    await page.getByTestId('agent-input').fill('NATIVE-DELEGATE-1')
    const launchResponse = page.waitForResponse(response => response.url() === relay.baseURL + agentsPath && response.request().method() === 'POST')
    await page.getByTestId('agent-launch-submit').click()
    const launch = await launchResponse
    expect(launch.status(), await launch.text()).toBe(201)
    let identity = await launch.json() as { name: string; agentId: string; runId: string; conversationId: number }
    const agentUrl = relay.baseURL + agentsPath + '/' + identity.agentId
    const operations: { operation: string; runId: string; approved?: boolean }[] = []
    page.on('request', request => {
      if (request.method() !== 'POST') return
      const operation = request.url().startsWith(relay.baseURL + '/api/workflow/launches/') && request.url().endsWith('/commit')
        ? 'confirm' : request.url().startsWith(agentUrl + '/') ? request.url().slice(agentUrl.length + 1) : ''
      if (!['abort', 'confirm', 'release'].includes(operation)) return
      const { runId, approved } = request.postDataJSON()
      operations.push({ operation, runId, approved })
    })
    const current = async () => {
      const response = await page.request.get(agentUrl)
      expect(response.ok(), await response.text()).toBe(true)
      return response.json()
    }
    await expect(page.getByRole('button', { name: '拒绝委派', exact: true })).toBeVisible()
    const cancelled = (await current()).confirmations[0].confirmationId
    await page.screenshot({ path: info.outputPath('07-pending.png') })
    await page.getByRole('button', { name: '关闭', exact: true }).click()
    await page.getByRole('button', { name: '中止', exact: true }).click()
    await expect.poll(async () => (await current()).confirmations).toEqual([])
    await expect(page.getByRole('button', { name: '查看待审核操作' })).toBeHidden()
    await expect(page.getByRole('textbox', { name: '消息', exact: true })).toBeEditable()
    await page.screenshot({ path: info.outputPath('07-aborted.png') })
    const stale = await page.request.post(agentUrl + '/confirm', { data: { runId: identity.runId, confirmationId: cancelled, approved: true } })
    expect(stale.status()).toBe(409)
    expect((await current()).workflow.calls).toEqual([])
    await page.getByRole('textbox', { name: '消息', exact: true }).fill('NATIVE-DELEGATE-REFUSE')
    await page.getByRole('button', { name: '发送', exact: true }).click()
    await expect(page.getByRole('button', { name: '拒绝委派', exact: true })).toBeVisible()
    const refused = (await current()).confirmations[0].confirmationId
    await page.getByRole('button', { name: '拒绝委派', exact: true }).click()
    await expect(page.getByRole('textbox', { name: '拒绝原因' })).toBeVisible()
    expect((await current()).confirmations[0].confirmationId).toBe(refused)
    const refusal = page.waitForRequest('**/api/workflow/launches/*/commit')
    await page.getByRole('button', { name: '确认拒绝', exact: true }).click()
    await expect(page.getByRole('dialog')).toBeHidden()
    await expect.poll(async () => (await current()).confirmations).toEqual([])
    expect((await current()).workflow.calls).toEqual([])
    const repeatRefusal = await page.request.post((await refusal).url(), { data: (await refusal).postDataJSON() })
    expect(repeatRefusal.ok(), await repeatRefusal.text()).toBe(true)

    await page.getByRole('textbox', { name: '消息', exact: true }).fill('NATIVE-DELEGATE-2')
    await page.getByRole('button', { name: '发送', exact: true }).click()
    await expect(page.getByRole('button', { name: '确认发起', exact: true })).toBeVisible()
    const pending = (await current()).confirmations[0]
    expect(pending).toMatchObject({ expiresAt: null, replaySafe: true })
    const parkedRequests = captured.length
    await expect.poll(() => streams.size).toBe(1)
    const reconnected = page.waitForResponse(response => response.url().includes(agentsPath + '/events?') && response.status() === 200)
    for (const disconnect of streams) disconnect()
    await reconnected
    expect((await current()).confirmations[0].confirmationId).toBe(pending.confirmationId)
    expect(captured).toHaveLength(parkedRequests)
    await page.reload()
    await page.getByRole('tab', { name: 'console', exact: true }).click()
    await expect(page.getByRole('button', { name: '确认发起', exact: true })).toBeVisible()
    expect((await current()).confirmations[0].confirmationId).toBe(pending.confirmationId)
    expect(captured).toHaveLength(parkedRequests)
    await page.screenshot({ path: info.outputPath('native-pending-after-reload.png'), fullPage: true })
    await page.getByRole('button', { name: '关闭', exact: true }).click()
    expect((await current()).confirmations[0].confirmationId).toBe(pending.confirmationId)
    await page.getByRole('button', { name: '释放会话', exact: true }).click()
    await expect(page.getByText('尚无打开的 Console Agent。', { exact: true })).toBeVisible()
    await page.getByRole('tab', { name: '历史', exact: true }).click()
    const history = page.getByRole('region', { name: 'Console 历史' })
    await history.locator('summary').click()
    const resumeResponse = page.waitForResponse(response => response.url() === agentUrl + '/resume')
    await history.getByRole('button', { name: `Resume ${identity.name}`, exact: true }).click()
    const resumed = await resumeResponse
    expect(resumed.ok(), await resumed.text()).toBe(true)
    const oldRun = identity.runId
    const restored = await resumed.json()
    expect(restored.agentId).toBe(identity.agentId)
    expect(restored.conversationId).toBe(identity.conversationId)
    expect(restored.runId).not.toBe(oldRun)
    identity = restored
    await expect(page.getByRole('button', { name: '确认发起', exact: true })).toBeVisible()
    expect((await current()).confirmations[0].confirmationId).toBe(pending.confirmationId)
    expect(captured).toHaveLength(parkedRequests)
    const wrongRun = await page.request.post(agentUrl + '/confirm', { data: { runId: oldRun, confirmationId: pending.confirmationId, approved: true } })
    expect(wrongRun.status()).toBe(409)
    expect((await current()).workflow.calls).toEqual([])
    const committed = page.waitForRequest('**/api/workflow/launches/*/commit')
    await page.getByRole('button', { name: '确认发起', exact: true }).click()
    await expect.poll(async () => (await current()).workflow.calls.length).toBe(1)
    const accepted = (await committed).postDataJSON()
    expect(accepted).toMatchObject({ runId: identity.runId, confirmationId: pending.confirmationId, approved: true })
    const duplicate = await page.request.post((await committed).url(), { data: accepted })
    expect(duplicate.ok(), await duplicate.text()).toBe(true)
    const opposite = await page.request.post((await committed).url(), { data: { agentId: identity.agentId, runId: identity.runId, confirmationId: pending.confirmationId, approved: false } })
    expect(opposite.status()).toBe(409)
    expect((await current()).workflow.calls).toHaveLength(1)
    await page.screenshot({ path: info.outputPath('native-single-delegation.png'), fullPage: true })
    await page.getByRole('button', { name: '释放会话', exact: true }).click()
    await expect(page.getByText('尚无打开的 Console Agent。', { exact: true })).toBeVisible()
    await page.screenshot({ path: info.outputPath('07-released.png') })
    expect(operations).toEqual([
      { operation: 'abort', runId: oldRun },
      { operation: 'confirm', runId: oldRun, approved: false },
      { operation: 'release', runId: oldRun },
      { operation: 'confirm', runId: identity.runId, approved: true },
      { operation: 'release', runId: identity.runId },
    ])
    await info.attach('operation-ownership', { body: JSON.stringify(operations), contentType: 'application/json' })
  } finally {
    await info.attach('provider-requests', { body: JSON.stringify(captured, null, 2), contentType: 'application/json' })
    await info.attach('backend-log', { body: server.diagnostics(), contentType: 'text/plain' })
    await relay.close()
    await server.cleanup()
    await provider.close()
  }
})
