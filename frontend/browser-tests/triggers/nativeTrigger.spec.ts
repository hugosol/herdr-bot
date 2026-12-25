import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, test } from '@playwright/test'
import { startLoopbackHttpServer, startServer, testWorkflowModule } from '../support/support'

// Real CLI, SQLite, native workflow and provider transport; no user credentials.
test('pi-durable Trigger starts a silent Agent, a chief and a Map manager without replacing the occupied chief @time-contract', async ({ page }, info) => {
  const module = testWorkflowModule()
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
    async function task(name: string, taskType: 'chief' | 'manager' | 'normal', prompt: string, harness: 'pi-durable' | 'pi' = 'pi-durable') {
      const response = await page.request.post(server.baseURL + '/api/tasks', { data: {
        name, taskType, harness, model: harness === 'pi' ? 'default' : 'native-model',
        thinking: harness === 'pi' ? 'default' : 'off', skill: null, prompt,
      } })
      expect(response.ok(), await response.text()).toBe(true)
      return (await response.json()).tasks.find((item: { name: string }) => item.name === name).id as string
    }
    const chiefTask = await task('Trigger native chief', 'chief', 'CHIEF-TASK-DEFAULT')
    const managerTask = await task('Trigger native manager', 'manager', 'MANAGER-FIXED-INSTRUCTIONS')
    const agentTask = await task('Trigger native Agent', 'normal', 'AGENT-FIXED-INSTRUCTIONS')
    const workerTask = await task('Trigger deferred worker', 'normal', '', 'pi')
    const metadata = path.join(server.cwd, 'meta-data')
    const bots = path.join(metadata, 'bots')
    const maps = path.join(metadata, 'workflow-maps')
    fs.mkdirSync(bots, { recursive: true })
    fs.mkdirSync(maps, { recursive: true })
    const bot = (id: string, target: object) => fs.writeFileSync(path.join(bots, id + '.json'), JSON.stringify({
      id, name: id, when: '', description: '', input_rule: '', output_rule: '', ...target,
    }))
    await page.goto(server.baseURL)
    await page.getByTestId('tab-bot').click()
    await page.getByRole('button', { name: '新增 Bot', exact: true }).click()
    await page.getByLabel('Bot ID', { exact: true }).fill('trigger-chief')
    await page.getByLabel('Bot 内容 JSON', { exact: true }).fill(JSON.stringify({
      name: 'Trigger chief Bot', when: '', description: '', input_rule: '', output_rule: '',
    }))
    const binding = page.getByRole('combobox', { name: 'Task', exact: true })
    await binding.selectOption(`task:${chiefTask}`)
    await expect(binding.getByRole('option', { name: /Trigger native manager/ })).toHaveCount(0)
    await page.getByRole('button', { name: '保存 Bot', exact: true }).click()
    await expect(page.getByRole('region', { name: 'Bot 预览', exact: true })).toContainText('Trigger native chief')
    bot('trigger-agent', { task_id: agentTask })
    bot('trigger-map', { map_file: 'trigger-native.json' })
    bot('trigger-worker', { task_id: workerTask })
    fs.writeFileSync(path.join(maps, 'trigger-native.json'), JSON.stringify({
      title: 'Trigger native Map', description: '', variables: [{ id: 'document' }, { id: 'context' }],
      inputs: { brief: { variable: 'document', mode: 'file', required: true }, notes: { variable: 'context', mode: 'text', required: false } },
      nodes: { work: { title: 'Deferred work', bot_id: 'trigger-worker', dock: 'native-trigger',
        input_message: 'Do not dispatch until requested.', blocked_by: [], inputs: { source: 'document', focus: 'context' } } },
    }))
    const files = [{ id: 'brief', dock_id: 'native-trigger', path: 'brief.txt' }]
    const chiefAction = { type: 'call_bot', bot_id: 'trigger-chief', snapshot: {
      type: 'task', task_id: chiefTask, dock_id: 'native-trigger', input: 'CHIEF-TRIGGER-INPUT', file_inputs: files,
      launch: { harness: 'pi-durable', model: 'native-model', thinking: 'off', prompt: 'CHIEF-FIXED-INSTRUCTIONS' },
    } }
    const triggerFile = path.join(directory, 'meta-data', 'triggers.json')
    await page.getByRole('tab', { name: 'trigger', exact: true }).click()
    const triggers = page.getByRole('tabpanel', { name: 'trigger', exact: true })
    await triggers.getByRole('button', { name: '新增 Trigger', exact: true }).click()
    await triggers.getByLabel('启用规则').check()
    await triggers.getByRole('button', { name: 'Task', exact: true }).click()
    const target = triggers.getByLabel('Bot', { exact: true })
    const advanced = triggers.locator('summary').filter({ hasText: '高级配置' })
    const prompt = triggers.getByLabel('Task 固定指示')
    await target.selectOption('trigger-chief')
    await advanced.click()
    await expect(prompt).toHaveValue('CHIEF-TASK-DEFAULT')
    page.once('dialog', dialog => dialog.accept())
    await target.selectOption('trigger-agent')
    if (!await prompt.isVisible()) await advanced.click()
    await expect(prompt).toHaveValue('AGENT-FIXED-INSTRUCTIONS')
    await triggers.getByLabel('Dock', { exact: true }).selectOption('native-trigger')
    await prompt.fill('AGENT-SAVED-PROMPT')
    await triggers.getByLabel('初始输入').fill('AGENT-UNSENT-INPUT')
    await triggers.getByRole('button', { name: '仅启动', exact: true }).click()
    await expect(prompt).toBeHidden()
    await expect(triggers.getByLabel('初始输入')).toBeHidden()
    await triggers.getByRole('button', { name: '保存规则' }).click()
    await expect(triggers.getByText('规则已保存并生效。')).toBeVisible()
    await expect(triggers.getByText('仅启动，不发送初始指示', { exact: true })).toBeVisible()
    const saved = JSON.parse(fs.readFileSync(triggerFile, 'utf8'))
    expect(saved).toEqual([{ id: expect.any(String), enabled: true, condition: { type: 'startup' }, action: {
      type: 'call_bot', bot_id: 'trigger-agent', snapshot: {
        type: 'task', task_id: agentTask, dock_id: 'native-trigger', input: 'AGENT-UNSENT-INPUT', file_inputs: [],
        launch: { harness: 'pi-durable', model: 'native-model', thinking: 'off', prompt: 'AGENT-SAVED-PROMPT', sendInitialMessage: false },
      },
    } }])
    await page.goto('about:blank')
    // A subsequent Bot rebind must not send the frozen Agent launch to the new worker.
    bot('trigger-agent', { task_id: workerTask })
    fs.writeFileSync(triggerFile, JSON.stringify([
      ...saved,
      { id: 'native-chief', enabled: true, condition: { type: 'startup' }, action: chiefAction },
      { id: 'native-manager', enabled: true, condition: { type: 'startup' }, action: {
        type: 'call_bot', bot_id: 'trigger-map', snapshot: {
          type: 'map', map_file: 'trigger-native.json', manager_task_id: managerTask, dock_id: 'native-trigger',
          input: 'MAP-TRIGGER-INPUT', file_inputs: files, parameters: { notes: ' 中文\n原文 ' },
        },
      } },
    ]))
    await server.restart()
    type Agent = { agentId: string; runId: string; name: string }
    async function agents(): Promise<Agent[]> {
      const response = await page.request.get(server.baseURL + '/api/agents/console')
      expect(response.ok(), await response.text()).toBe(true)
      return (await response.json()).agents
    }
    const agentName = /^Agent · [0-9a-f]{6}$/
    const chiefName = /^Chief · [0-9a-f]{6}$/
    const managerName = /^Trigger native Map · [0-9a-f]{6}$/
    await expect.poll(async () => (await agents()).map(agent => agent.name).sort()).toEqual([
      expect.stringMatching(agentName), expect.stringMatching(chiefName), expect.stringMatching(managerName),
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
    const silent = initialAgents.find(agent => agentName.test(agent.name))!
    await expect.poll(async () => (await page.request.get(server.baseURL + '/api/agents/console/' + silent.agentId)).json()).toMatchObject({
      status: 'ready', sourceTaskId: agentTask, launchOptions: { sendInitialMessage: false, input: null, prompt: 'AGENT-SAVED-PROMPT' },
    })
    async function messages(agent: Agent) {
      const response = await page.request.get(server.baseURL + '/api/agents/console/history/' + agent.agentId)
      expect(response.ok(), await response.text()).toBe(true)
      const transcript = await response.json()
      return transcript.messages.filter((message: { role: string }) => message.role === 'user').map((message: { text: string }) => message.text) as string[]
    }
    const message = '  CURRENT-CHIEF-TRIGGER\r\n\tkeep whitespace  '
    async function currentChief() {
      const response = await page.request.get(server.baseURL + '/api/chief')
      expect(response.ok(), await response.text()).toBe(true)
      return (await response.json()).current
    }
    const claim = await currentChief()
    expect(claim.target.agentId).toBe(chief.agentId)
    const at = new Date(Date.now() + 1500).toISOString()
    fs.writeFileSync(triggerFile, JSON.stringify([
      { id: 'message-current', enabled: true, condition: { type: 'once', at }, action: {
        type: 'send_message', input: message,
      } },
      { id: 'chief-occupied', enabled: true, condition: { type: 'once', at }, action: {
        ...chiefAction, snapshot: { ...chiefAction.snapshot, input: 'MUST-NOT-START-ANOTHER-CHIEF' },
      } },
    ]))
    const reloaded = await page.request.post(server.baseURL + '/api/triggers/reload', { data: {} })
    expect(reloaded.ok(), await reloaded.text()).toBe(true)
    await expect.poll(() => server.diagnostics()).toMatch(/rule=chief-occupied .*launch_effect=NotStarted .*reason=chief-already-exists/)
    await expect.poll(async () => (await messages(chief)).sort()).toEqual([
      `CHIEF-FIXED-INSTRUCTIONS\n\n[Named file inputs]\nbrief: ${brief}\n[/Named file inputs]\n\nCHIEF-TRIGGER-INPUT`, message,
    ].sort())
    expect(await currentChief()).toMatchObject({ claimId: claim.claimId, target: { agentId: chief.agentId } })
    expect(await messages(silent)).toEqual([])
    expect(received.some(text => /AGENT-(FIXED-INSTRUCTIONS|SAVED-PROMPT|UNSENT-INPUT)|MUST-NOT-START-ANOTHER-CHIEF/.test(text))).toBe(false)
    expect((await agents()).map(agent => agent.agentId).sort()).toEqual(initialAgents.map(agent => agent.agentId).sort())
    expect(server.herdrCalls()).toEqual([])
    await page.goto(server.baseURL)
    await page.getByRole('tab', { name: 'console', exact: true }).click()
    for (const { name } of [chief, manager]) {
      await page.getByRole('tab', { name, exact: true }).click()
      const panel = page.getByRole('tabpanel', { name, exact: true })
      const body = panel.getByRole('list', { name: '对话正文', exact: true })
      await expect(body).toContainText(name === chief.name ? 'CURRENT-CHIEF-TRIGGER' : 'MAP-TRIGGER-INPUT')
      await expect(body).toContainText('TRIGGER-NATIVE-RECEIVED')
      await expect(panel.getByRole('button', { name: /^(显示|隐藏)工具详情$/ })).toHaveCount(0)
    }
    await page.getByRole('tab', { name: 'trigger', exact: true }).click()
    await expect(triggers.getByRole('switch', { name: 'chief-occupied', exact: true })).toBeChecked()
    await triggers.getByRole('button', { name: 'chief-occupied', exact: true }).click()
    await expect(triggers.getByRole('switch', { name: '停用规则' })).toBeChecked()
    await expect(triggers).toContainText('调用 Bot')
    await expect(triggers.getByText('MUST-NOT-START-ANOTHER-CHIEF', { exact: true })).toBeVisible()
    await triggers.getByText('详细发起配置', { exact: true }).click()
    await expect(triggers.getByText('CHIEF-FIXED-INSTRUCTIONS', { exact: true })).toBeVisible()
    await expect(triggers.getByRole('heading', { name: '有序降级' })).toHaveCount(0)
    await page.screenshot({ path: info.outputPath('native-trigger-chief-occupied.png'), fullPage: true })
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
