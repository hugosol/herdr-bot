import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, test } from '@playwright/test'
import { startLoopbackHttpServer, startServer } from '../support/support'

// Real CLI, SQLite, native workflow and provider transport; no user credentials.
test('pi-durable Trigger starts chief and Map manager and delivers chief messages once @time-contract', async ({ page }, info) => {
  const module = process.env.NATIVE_WORKFLOW_MODULE
  if (!module || !path.isAbsolute(module) || !fs.existsSync(module)) throw new Error('Set NATIVE_WORKFLOW_MODULE to the candidate bundle')
  const received: string[] = []
  const provider = await startLoopbackHttpServer(async (request, response) => {
    if (request.method !== 'POST' || request.url !== '/v1/chat/completions' || request.headers.authorization !== 'Bearer owned-native-trigger') {
      response.writeHead(400).end()
      return
    }
    const chunks: Buffer[] = []
    for await (const chunk of request) chunks.push(chunk)
    const body = JSON.parse(Buffer.concat(chunks).toString())
    const users = body.messages.filter((message: { role: string }) => message.role === 'user')
      .map((message: { content: string | { text?: string }[] }) => typeof message.content === 'string'
        ? message.content : message.content.map(part => part.text ?? '').join(''))
    received.push(...users)
    const frame = (delta: object, finish_reason: string | null) => 'data: ' + JSON.stringify({ id: 'native-trigger', object: 'chat.completion.chunk',
      created: 1, model: 'mechanical', choices: [{ index: 0, delta, finish_reason }] }) + '\n\n'
    response.writeHead(200, { 'content-type': 'text/event-stream' })
    response.end(frame({ role: 'assistant', content: 'TRIGGER-NATIVE-RECEIVED' }, null) + frame({}, 'stop') + 'data: [DONE]\n\n')
  })
  const server = await startServer({ herdr: {} })
  try {
    const directory = path.dirname(server.configPath)
    const dock = path.join(directory, 'native-trigger-dock')
    fs.mkdirSync(dock)
    const brief = path.join(dock, 'brief.txt')
    fs.writeFileSync(brief, 'owned trigger material\n')
    fs.writeFileSync(path.join(directory, 'auth.json'), JSON.stringify({ fixture: { type: 'api_key', key: 'owned-native-trigger' } }))
    fs.writeFileSync(path.join(directory, 'models.json'), JSON.stringify({ providers: { fixture: {
      baseUrl: provider.baseURL + '/v1', api: 'openai-completions', models: [{ id: 'mechanical' }],
    } } }))
    fs.appendFileSync(server.metadataFile, '\n[[models]]\nid = "native-model"\nlabel = "Native trigger"\nprovider_model = "fixture/mechanical"\nthinking = { pi-durable = ["off"] }\n')
    fs.appendFileSync(server.localConfigPath, '\nproject = ' + JSON.stringify(fileURLToPath(new URL('../../../', import.meta.url))) +
      '\n[core.agent.pi-durable]\nauth_file = "auth.json"\n[core.agent.pi-durable.native_workflow]\nmodule = ' + JSON.stringify(module) + '\n')
    await server.restart()
    const registered = await page.request.post(server.baseURL + '/api/docks', { data: { id: 'native-trigger', path: dock } })
    expect(registered.ok(), await registered.text()).toBe(true)
    async function task(name: string, taskType: 'chief' | 'manager' | 'normal', prompt: string) {
      const response = await page.request.post(server.baseURL + '/api/tasks', { data: {
        name, taskType, harness: taskType === 'normal' ? 'pi' : 'pi-durable',
        model: taskType === 'normal' ? 'default' : 'native-model', thinking: taskType === 'normal' ? 'default' : 'off', skill: null, prompt,
      } })
      expect(response.ok(), await response.text()).toBe(true)
      return (await response.json()).tasks.find((item: { name: string }) => item.name === name).id as string
    }
    const chiefTask = await task('Trigger native chief', 'chief', 'CHIEF-FIXED-INSTRUCTIONS')
    const managerTask = await task('Trigger native manager', 'manager', 'MANAGER-FIXED-INSTRUCTIONS')
    const workerTask = await task('Trigger deferred worker', 'normal', '')
    const metadata = path.join(server.cwd, 'meta-data')
    const bots = path.join(metadata, 'bots')
    const maps = path.join(metadata, 'workflow-maps')
    fs.mkdirSync(bots, { recursive: true })
    fs.mkdirSync(maps, { recursive: true })
    const bot = (id: string, target: object) => fs.writeFileSync(path.join(bots, id + '.json'), JSON.stringify({
      id, name: id, when: '', description: '', input_rule: '', output_rule: '', ...target,
    }))
    bot('trigger-chief', { task_id: chiefTask })
    bot('trigger-map', { map_file: 'trigger-native.json' })
    bot('trigger-worker', { task_id: workerTask })
    fs.writeFileSync(path.join(maps, 'trigger-native.json'), JSON.stringify({
      title: 'Trigger native Map', description: '', variables: [{ id: 'document' }, { id: 'context' }],
      inputs: { brief: { variable: 'document', mode: 'file', required: true }, notes: { variable: 'context', mode: 'text', required: false } },
      nodes: { work: { title: 'Deferred work', bot_id: 'trigger-worker', dock: 'native-trigger',
        input_message: 'Do not dispatch until requested.', blocked_by: [], inputs: { source: 'document', focus: 'context' } } },
    }))
    const files = [{ id: 'brief', dock_id: 'native-trigger', path: 'brief.txt' }]
    const chiefAction = { type: 'call_bot', bot_id: 'trigger-chief', dock_id: 'native-trigger', input: 'CHIEF-TRIGGER-INPUT', file_inputs: files }
    const triggerFile = path.join(directory, 'meta-data', 'triggers.json')
    fs.mkdirSync(path.dirname(triggerFile), { recursive: true })
    fs.writeFileSync(triggerFile, JSON.stringify([
      { id: 'native-chief', enabled: true, condition: { type: 'startup' }, action: chiefAction, fallbacks: [] },
      { id: 'native-manager', enabled: true, condition: { type: 'startup' }, action: {
        type: 'call_bot', bot_id: 'trigger-map', manager_task_id: managerTask, dock_id: 'native-trigger',
        input: 'MAP-TRIGGER-INPUT', file_inputs: files, parameters: { notes: ' 中文\n原文 ' },
      }, fallbacks: [] },
    ]))
    await server.restart()
    type Agent = { agentId: string; runId: string; name: string }
    async function agents(): Promise<Agent[]> {
      const response = await page.request.get(server.baseURL + '/api/agents/console')
      expect(response.ok(), await response.text()).toBe(true)
      return (await response.json()).agents
    }
    const chiefName = /^Chief · [0-9a-f]{6}$/
    const managerName = /^Trigger native Map · [0-9a-f]{6}$/
    await expect.poll(async () => (await agents()).map(agent => agent.name).sort()).toEqual([
      expect.stringMatching(chiefName), expect.stringMatching(managerName),
    ])
    await expect.poll(() => received.some(text => text.includes('CHIEF-FIXED-INSTRUCTIONS') && text.includes('CHIEF-TRIGGER-INPUT') && text.includes(brief))).toBe(true)
    await expect.poll(() => received.filter(text => text.startsWith('Workflow work input:\n')).map(text => JSON.parse(text.slice(text.indexOf('\n') + 1)))
      .find(work => work.request === 'MAP-TRIGGER-INPUT')?.files).toContainEqual(expect.objectContaining({ id: 'brief', path: brief }))
    const initialAgents = await agents()
    const manager = initialAgents.find(agent => managerName.test(agent.name))!
    await expect.poll(async () => {
      const snapshot = await (await page.request.get(server.baseURL + '/api/agents/console/' + manager.agentId)).json()
      return snapshot.workflow.calls[0]?.bindings.map(({ id, path }: { id: string; path: string }) =>
        id === 'context' ? { id, text: fs.readFileSync(path, 'utf8') } : { id, path })
    }).toEqual(expect.arrayContaining([{ id: 'document', path: brief }, { id: 'context', text: ' 中文\n原文 ' }]))
    const chief = initialAgents.find(agent => chiefName.test(agent.name))!
    async function messages() {
      const response = await page.request.get(server.baseURL + '/api/agents/console/history/' + chief.agentId)
      expect(response.ok(), await response.text()).toBe(true)
      const transcript = await response.json()
      return transcript.messages.filter((message: { role: string }) => message.role === 'user').map((message: { text: string }) => message.text) as string[]
    }
    const message = '  CURRENT-CHIEF-TRIGGER\r\n\tkeep whitespace  '
    const fixed = 'EXPLICIT-CHIEF-TRIGGER'
    const fallback = 'CHIEF-ALREADY-EXISTS-FALLBACK'
    const at = new Date(Date.now() + 1500).toISOString()
    fs.writeFileSync(triggerFile, JSON.stringify([
      { id: 'message-current', enabled: true, condition: { type: 'once', at }, action: {
        type: 'send_message', target: { type: 'current_chief' }, input: message,
      }, fallbacks: [] },
      { id: 'message-fixed', enabled: true, condition: { type: 'once', at }, action: {
        type: 'send_message', target: { type: 'agent', agent_id: chief.agentId }, input: fixed,
      }, fallbacks: [] },
      { id: 'chief-occupied', enabled: true, condition: { type: 'once', at }, action: {
        ...chiefAction, input: 'MUST-NOT-START-ANOTHER-CHIEF',
      }, fallbacks: [{ on: { domain: 'agent', error: 'ChiefAlreadyExists' }, action: {
        type: 'send_message', target: { type: 'current_chief' }, input: fallback,
      } }] },
    ]))
    const reloaded = await page.request.post(server.baseURL + '/api/triggers/reload', { data: {} })
    expect(reloaded.ok(), await reloaded.text()).toBe(true)
    await expect.poll(async () => (await messages()).filter(text => [message, fixed, fallback].includes(text)).sort()).toEqual([message, fixed, fallback].sort())
    const transcript = await messages()
    expect(transcript.filter(text => text.includes('CHIEF-TRIGGER-INPUT'))).toHaveLength(1)
    expect(transcript.some(text => text.includes('MUST-NOT-START-ANOTHER-CHIEF'))).toBe(false)
    expect((await agents()).map(agent => agent.agentId).sort()).toEqual(initialAgents.map(agent => agent.agentId).sort())
    expect(server.herdrCalls()).toEqual([])
    await page.goto(server.baseURL)
    await page.getByRole('tab', { name: 'console', exact: true }).click()
    for (const { name } of initialAgents) {
      await page.getByRole('tab', { name, exact: true }).click()
      const panel = page.getByRole('tabpanel', { name, exact: true })
      const body = panel.getByRole('list', { name: '对话正文', exact: true })
      await expect(body).toContainText(name === chief.name ? fallback : 'MAP-TRIGGER-INPUT')
      await expect(body).toContainText('TRIGGER-NATIVE-RECEIVED')
      await expect(panel.getByRole('button', { name: /^(显示|隐藏)工具详情$/ })).toHaveCount(0)
    }
    await page.getByRole('tab', { name: 'trigger', exact: true }).click()
    await expect(page.getByRole('button', { name: 'chief-occupied', exact: true })).toContainText('调用 Bot')
    await page.getByRole('button', { name: 'chief-occupied', exact: true }).click()
    await expect(page.getByRole('list', { name: '有序降级' })).toContainText('ChiefAlreadyExists')
    await page.screenshot({ path: info.outputPath('native-trigger-chief-fallback.png'), fullPage: true })
  } finally {
    try {
      const log = info.outputPath('native-trigger-backend.log')
      fs.writeFileSync(log, server.diagnostics())
      await info.attach('native-trigger-backend.log', { path: log, contentType: 'text/plain' })
    } finally {
      try { await server.cleanup() } finally { await provider.close() }
    }
  }
})
