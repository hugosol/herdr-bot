import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, test } from '@playwright/test'
import { startLoopbackHttpServer, startServer } from '../../support/support'
import { expectDialogInsideViewport, selectAgentOption } from '../../support/ui'
import { registerMapWorker } from './nativeMapWorker'

const agentsPath = '/api/agents/console'

// Real browser, backend, native runtime and SQLite. Only model decisions are controlled.
test('native chief Map approval edits parameters and sends reject feedback through the form', async ({ page }) => {
  test.setTimeout(60_000)
  const module = process.env.NATIVE_WORKFLOW_MODULE
  if (!module || !path.isAbsolute(module) || !fs.existsSync(module)) throw new Error('Set NATIVE_WORKFLOW_MODULE to the candidate build:native-workflow bundle')
  let managerTaskId = ''
  const captured: unknown[] = []
  const provider = await startLoopbackHttpServer(async (request, response) => {
    if (request.method !== 'POST' || request.url !== '/v1/chat/completions' || request.headers.authorization !== 'Bearer owned-native-form') {
      response.writeHead(400).end()
      return
    }
    const chunks: Buffer[] = []
    for await (const chunk of request) chunks.push(chunk)
    const body = JSON.parse(Buffer.concat(chunks).toString())
    captured.push(body)
    const messages = body.messages as { role: string; content: unknown }[]
    const lastUser = messages.findLastIndex(message => message.role === 'user' && JSON.stringify(message.content).includes('NATIVE-FORM-CHIEF'))
    const delegate = lastUser !== -1 && !messages.slice(lastUser + 1).some(message => message.role === 'tool')
    const delta = delegate ? { role: 'assistant', tool_calls: [{ index: 0, id: 'delegate-' + captured.length, type: 'function',
      function: { name: 'chief_delegate', arguments: JSON.stringify({ botId: 'form-map', dockId: 'form-dock',
        input: 'Owned form acceptance.\nReview scope\nSource material\nDeliverables\nFinal checks', materials: [], managerTaskId, parameters: { request: 'original' } }) } }] }
      : { role: 'assistant', content: '已处理本次请求。' }
    const frame = (value: object, reason: string | null) => 'data: ' + JSON.stringify({ id: 'native-form', object: 'chat.completion.chunk',
      created: 1, model: 'mechanical', choices: [{ index: 0, delta: value, finish_reason: reason }] }) + '\n\n'
    response.writeHead(200, { 'content-type': 'text/event-stream' })
    response.end(frame(delta, null) + frame({}, delegate ? 'tool_calls' : 'stop') + 'data: [DONE]\n\n')
  })
  const server = await startServer()
  try {
    const directory = path.dirname(server.localConfigPath)
    const dock = path.join(directory, 'form-dock')
    fs.mkdirSync(dock)
    fs.writeFileSync(path.join(directory, 'auth.json'), JSON.stringify({ fixture: { type: 'api_key', key: 'owned-native-form' } }))
    fs.writeFileSync(path.join(directory, 'models.json'), JSON.stringify({ providers: { fixture: {
      baseUrl: provider.baseURL + '/v1', api: 'openai-completions', models: [{ id: 'mechanical' }],
    } } }))
    const maps = path.join(server.cwd, 'meta-data/workflow-maps')
    fs.mkdirSync(maps, { recursive: true })
    const bots = path.join(server.cwd, 'meta-data/bots')
    fs.mkdirSync(bots, { recursive: true })
    fs.writeFileSync(path.join(bots, 'form-map.json'), JSON.stringify({ id: 'form-map', name: 'Form Map', visible: true,
      when: '', description: '', input_rule: '', output_rule: '', map_file: 'form-map.json' }))
    fs.writeFileSync(path.join(maps, 'form-map.json'), JSON.stringify({
      title: 'Form fixture', description: '', variables: [{ id: 'brief' }],
      inputs: { request: { variable: 'brief', mode: 'text', required: true } },
      nodes: { worker: {
        title: 'Unused worker', bot_id: 'native-fixture', input_message: '', inputs: { source: 'brief' }, dock: 'form-dock', blocked_by: [], auto_approved: false,
      } },
    }))
    fs.appendFileSync(server.metadataFile, '\n[[models]]\nid = "native-model"\nlabel = "Native tracer"\nprovider_model = "fixture/mechanical"\nthinking = { pi-durable = ["off"] }\n')
    const project = fileURLToPath(new URL('../../../../', import.meta.url))
    fs.appendFileSync(server.localConfigPath, '\nproject = ' + JSON.stringify(project) + '\n[core.agent.pi-durable]\nauth_file = "auth.json"\n[core.agent.pi-durable.native_workflow]\nmodule = ' +
      JSON.stringify(module) + '\n')
    await server.restart()
    const dockReply = await page.request.post(server.baseURL + '/api/docks', { data: { id: 'form-dock', path: dock } })
    expect(dockReply.ok(), await dockReply.text()).toBe(true)
    await registerMapWorker(page.request, server.baseURL, bots)
    const managerReply = await page.request.post(server.baseURL + '/api/tasks', { data: {
      name: 'Native form manager', taskType: 'manager', harness: 'pi-durable',
      model: 'native-model', thinking: 'off', skill: null, prompt: '',
    } })
    expect(managerReply.ok(), await managerReply.text()).toBe(true)
    managerTaskId = (await managerReply.json()).tasks.find((task: { name: string }) => task.name === 'Native form manager').id
    const taskReply = await page.request.post(server.baseURL + '/api/tasks', { data: {
      name: 'Native form chief', taskType: 'chief', harness: 'pi-durable', defaultDock: 'form-dock',
      model: 'native-model', thinking: 'off', skill: null, prompt: '',
    } })
    expect(taskReply.ok(), await taskReply.text()).toBe(true)
    await page.goto(server.baseURL)
    await page.getByRole('button', { name: 'chief bot', exact: true }).click()
    const chiefTask = (await taskReply.json()).tasks.find((item: { name: string }) => item.name === 'Native form chief')
    await selectAgentOption(page.getByTestId('task'), chiefTask.id)
    await selectAgentOption(page.getByTestId('agent-dock'), 'form-dock')
    await page.getByTestId('agent-input').fill('NATIVE-FORM-CHIEF')
    const launchResponse = page.waitForResponse(response => response.url() === server.baseURL + agentsPath && response.request().method() === 'POST')
    await page.getByTestId('agent-launch-submit').click()
    const launch = await launchResponse
    expect(launch.status(), await launch.text()).toBe(201)
    const identity = await launch.json() as { agentId: string; runId: string }
    const agentUrl = server.baseURL + agentsPath + '/' + identity.agentId
    const approval = page.getByRole('dialog', { name: /^发起 Map/ })
    const reject = approval.getByRole('button', { name: '拒绝委派', exact: true })
    const reason = approval.getByRole('textbox', { name: /拒绝原因/ })
    await reject.click()
    await expect(reason).toBeVisible()
    await approval.getByRole('button', { name: '返回', exact: true }).click()
    await expect(reason).toBeHidden()
    await reject.click()
    await reason.fill('Please adjust the request.')
    await page.keyboard.press('Escape')
    await expect(approval).toBeHidden()
    await page.getByRole('button', { name: /查看待审核操作/ }).click()
    await expect(reason).toHaveValue('Please adjust the request.')
    const rejecting = page.waitForRequest('**/api/workflow/launches/*/commit')
    await approval.getByRole('button', { name: '确认拒绝', exact: true }).click()
    await expect(approval).toBeHidden()
    expect((await rejecting).postDataJSON()).toMatchObject({ approved: false, feedback: 'Please adjust the request.' })
    await expect.poll(async () => (await (await page.request.get(agentUrl)).json()).confirmations).toEqual([])
    await expect.poll(() => captured.some(body => JSON.stringify(body).includes('Please adjust the request.'))).toBe(true)

    await page.getByRole('textbox', { name: '消息', exact: true }).fill('NATIVE-FORM-CHIEF-2')
    await page.getByRole('button', { name: '发送', exact: true }).click()
    await expect(approval.getByText(/Form Map/).first()).toBeVisible()
    const request = approval.getByRole('textbox', { name: /文本输入 request/ })
    await expect(request).toHaveValue('original')
    await page.setViewportSize({ width: 390, height: 680 })
    await expectDialogInsideViewport(approval)
    await request.fill('edited')
    await page.setViewportSize({ width: 390, height: 340 })
    await expectDialogInsideViewport(approval)
    const confirm = approval.getByRole('button', { name: '确认发起', exact: true })
    await expect(confirm).toBeInViewport()
    await page.keyboard.press('Escape')
    await expect(approval).toBeHidden()
    await page.getByRole('button', { name: /查看待审核操作/ }).click()
    await expect(request).toHaveValue('edited')
    await expect(confirm).toBeEnabled()
    const mapPath = path.join(maps, 'form-map.json')
    const updatedMap = JSON.parse(fs.readFileSync(mapPath, 'utf8'))
    updatedMap.description = 'Updated while the review was open'
    fs.writeFileSync(mapPath, JSON.stringify(updatedMap))
    await confirm.click()
    await expect(approval.getByText('Updated while the review was open', { exact: true })).toBeVisible()
    await expect(request).toHaveValue('edited')
    expect((await (await page.request.get(agentUrl)).json()).workflow.calls).toEqual([])
    const decisions: string[] = []
    await page.route('**/api/workflow/launches/*/commit', async route => {
      decisions.push(route.request().url())
      expect(route.request().postDataJSON()).toMatchObject({ approved: true, selection: { parameters: { request: 'edited' } } })
      expect((await route.fetch()).ok()).toBe(true)
      await route.abort('connectionreset')
    })
    await confirm.click()
    const lookup = page.getByRole('button', { name: '核实委派结果' })
    await expect(lookup).toBeEnabled()
    await lookup.click()
    await expect(lookup).toHaveCount(0)
    expect(decisions).toHaveLength(1)
    await expect.poll(async () => (await (await page.request.get(agentUrl)).json()).confirmations).toEqual([])
    await expect.poll(async () => {
      const state = await (await page.request.get(agentUrl)).json()
      const file = state.workflow.calls[0]?.bindings.find((binding: { id: string }) => binding.id === 'brief')
      return file && fs.readFileSync(file.path, 'utf8')
    }).toBe('edited')
  } finally {
    await server.cleanup()
    await provider.close()
  }
})
