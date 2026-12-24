import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, test, type TestInfo } from '@playwright/test'
import { fixtureAgentId, postWorkflowFixture, startLoopbackHttpServer, startServer, writeSuite, type E2EServer } from '../../support/support'
import { jsonPost } from '../../support/ui'
import { installCreateBot, mapFile, release, stages } from '../../scheduler/bots/createBot'

const rootMap = 'scheduler-root.json'
const childMap = 'scheduler-child.json'
const mapTitle = 'Native scheduler Map'
const requestText = 'Return the result for scheduler request 42.'
const managerPrompt = 'Preserve this scheduler manager Task instruction.'
const reportBody = 'The external fixture result is ready.'
const fixtureKey = 'owned-native-scheduler'

type ProviderRequest = {
  messages: { role: string; content: string | { text?: string }[]; tool_calls?: unknown[] }[]
  tools?: { function: { name: string } }[]
  reasoning_effort?: string
}

function messageText(content: ProviderRequest['messages'][number]['content']) {
  return typeof content === 'string' ? content : content.map(part => part.text ?? '').join('')
}

test.use({ hasTouch: true })

async function withNativeScheduler(harness: 'pi' | 'omp', info: TestInfo, run: (fixture: {
  server: E2EServer; requests: ProviderRequest[]; followUpInput: string; followUpReply: string
}) => Promise<void>) {
  const module = process.env.NATIVE_WORKFLOW_MODULE
  if (!module || !path.isAbsolute(module) || !fs.existsSync(module)) throw new Error('Set NATIVE_WORKFLOW_MODULE to the candidate bundle')
  const server = await startServer({ herdr: {} })
  const directory = path.dirname(server.localConfigPath)
  const requests: ProviderRequest[] = []
  const followUpInput = `Child manager follow-up ${harness}.`
  const followUpReply = `Child manager follow-up reply ${harness}.`
  const provider = await startLoopbackHttpServer(async (request, response) => {
    if (request.method !== 'POST' || request.url !== '/v1/chat/completions' || request.headers.authorization !== 'Bearer ' + fixtureKey) {
      response.writeHead(400).end()
      return
    }
    const chunks: Buffer[] = []
    for await (const chunk of request) chunks.push(chunk)
    const body: ProviderRequest = JSON.parse(Buffer.concat(chunks).toString('utf8'))
    requests.push(body)
    const workText = body.messages.filter(message => message.role === 'user').map(message => messageText(message.content))
      .find(text => text.startsWith('Workflow work input:\n'))
    const work = workText && JSON.parse(workText.slice(workText.indexOf('\n') + 1))
    const followUp = body.messages.some(message => message.role === 'user' && messageText(message.content) === followUpInput)
    const count = body.messages.reduce((total, message) => total + (message.tool_calls?.length ?? 0), 0)
    const nodeId = work?.map === childMap ? 'worker' : work?.map === rootMap ? 'nested' : undefined
    const commands = nodeId ? [
      { name: 'run', args: { action: 'dispatch', nodeId } },
      { name: 'collect', args: {} },
      { name: 'run', args: { action: 'complete', nodeId, reason: 'Accept the collected file.' } },
      { name: 'run', args: { action: 'finish' } },
      ...(nodeId === 'worker' ? [
        { name: 'approve', args: {} },
        { name: 'report', args: { body: 'The child Map delivered the external result.', can_complete: true } },
      ] : []),
    ] : []
    const command = followUp ? undefined : commands[count]
    const delta = followUp ? { role: 'assistant', content: followUpReply }
      : command ? { role: 'assistant', tool_calls: [{ index: 0, id: `scheduler-${requests.length}`, type: 'function',
        function: { name: command.name, arguments: JSON.stringify(command.args) } }] }
        : { role: 'assistant', content: 'Scheduler fixture turn finished.' }
    const frame = (value: object, reason: string | null) => 'data: ' + JSON.stringify({ id: 'native-scheduler', object: 'chat.completion.chunk',
      created: 1, model: 'mechanical', choices: [{ index: 0, delta: value, finish_reason: reason }] }) + '\n\n'
    response.writeHead(200, { 'content-type': 'text/event-stream' })
    response.end(frame(delta, null) + frame({}, command ? 'tool_calls' : 'stop') + 'data: [DONE]\n\n')
  })
  try {
    fs.writeFileSync(path.join(directory, 'auth.json'), JSON.stringify({ fixture: { type: 'api_key', key: fixtureKey } }))
    fs.writeFileSync(path.join(directory, 'models.json'), JSON.stringify({ providers: { fixture: {
      baseUrl: provider.baseURL + '/v1', api: 'openai-completions', models: [{ id: 'mechanical', reasoning: true,
        compat: { supportsReasoningEffort: true, thinkingFormat: 'openai' } }],
    } } }))
    fs.appendFileSync(server.metadataFile, '\n[[models]]\nid = "scheduler-model"\nlabel = "Scheduler fixture model"\nprovider_model = "fixture/mechanical"\nthinking = { pi-durable = ["low"] }\n')
    fs.appendFileSync(server.localConfigPath, '\nproject = ' + JSON.stringify(fileURLToPath(new URL('../../../../', import.meta.url))) +
      '\n[core.agent.pi-durable]' +
      '\nauth_file = "auth.json"\n[core.agent.pi-durable.native_workflow]\nmodule = ' + JSON.stringify(module) + '\n')
    await run({ server, requests, followUpInput, followUpReply })
  } finally {
    try {
      await info.attach('provider-requests', { body: JSON.stringify(requests, null, 2), contentType: 'application/json' })
      await info.attach('backend-log', { body: server.diagnostics(), contentType: 'text/plain' })
    } finally {
      try { await server.cleanup() } finally { await provider.close() }
    }
  }
}

// Mechanism only: the loopback provider selects tools, and controlled Herdr records the Pi/OMP launch.
// The authenticated fixture node writes and reports its file; no installed host, Suite extension, or real model runs.
for (const harness of ['pi', 'omp'] as const) test(`scheduler starts and reopens a native manager with an external ${harness} node (controlled mechanism)`,
  async ({ page }, info) => withNativeScheduler(harness, info, async ({ server, requests, followUpInput, followUpReply }) => {
    const dock = path.join(path.dirname(server.localConfigPath), 'scheduler-dock')
    const artifact = path.join(dock, 'result.txt')
    const outputs = [{ id: 'result', path: artifact }]
    fs.mkdirSync(dock)
    const definitions = path.join(server.cwd, 'meta-data')
    const maps = path.join(definitions, 'workflow-maps')
    const bots = path.join(definitions, 'bots')
    fs.mkdirSync(maps, { recursive: true })
    fs.mkdirSync(bots, { recursive: true })
    const suite = 'scheduler-' + harness
    const entrypoint = path.join(definitions, 'scheduler-suite.ts')
    fs.writeFileSync(entrypoint, "throw new Error('Controlled Herdr must not execute Suite extensions')\n")
    writeSuite(server, { id: suite, name: 'Scheduler fixture', harness, extensions: [entrypoint] })
    const sessionId = 'native-scheduler-' + harness
    const sessionFile = path.join(dock, 'session.jsonl')
    fs.writeFileSync(sessionFile, JSON.stringify({ type: 'session', version: 3, id: sessionId, cwd: dock }) + '\n')
    server.setHerdrBehavior({ native_session: harness === 'pi'
      ? { source: 'herdr:pi', agent: harness, kind: 'path', value: sessionFile }
      : { source: 'herdr:omp', agent: harness, kind: 'id', value: sessionId }, native_cwd: dock })
    await server.restart()
    const endpoint = server.baseURL
    const historyReads: string[] = []
    const conversationWrites: { url: string; runId: string; conversationId: number }[] = []
    page.on('request', request => {
      const pathname = new URL(request.url()).pathname
      if (pathname.startsWith('/api/agents/console/history/')) historyReads.push(request.url())
      if (request.method() === 'POST' && /^\/api\/agents\/console\/[^/]+\/(focus|input)$/.test(pathname)) {
        const { runId, conversationId } = request.postDataJSON()
        conversationWrites.push({ url: request.url(), runId, conversationId })
      }
    })
    const registered = await page.request.post(endpoint + '/api/docks', { data: { id: 'scheduler-dock', path: dock } })
    expect(registered.ok(), await registered.text()).toBe(true)
    async function createTask(data: { name: string } & Record<string, unknown>) {
      const response = await page.request.post(endpoint + '/api/tasks', { data })
      expect(response.ok(), await response.text()).toBe(true)
      return (await response.json()).tasks.find((task: { name: string }) => task.name === data.name).id as string
    }
    const leaf = await createTask({ name: 'Original external leaf', taskType: 'normal', harness, model: 'default', thinking: 'default',
      skill: 'code-review', prompt: 'Keep the external leaf Task prompt.', suite })
    const manager = await createTask({ name: 'Native scheduler manager', taskType: 'manager', harness: 'pi-durable', model: 'scheduler-model',
      thinking: 'low', skill: null, prompt: managerPrompt })
    function writeBot(id: string, target: object) {
      fs.writeFileSync(path.join(bots, id + '.json'), JSON.stringify({ id, name: id, when: '', description: '', input_rule: '', output_rule: '', ...target }))
    }
    function writeMap(file: string, title: string, nodeId: string, nodeTitle: string, botId: string, input: string, managerTaskId?: string) {
      fs.writeFileSync(path.join(maps, file), JSON.stringify({ title, description: '', variables: [{ id: 'delivery' }], outputs: { result: 'delivery' },
        nodes: { [nodeId]: { title: nodeTitle, bot_id: botId, input_message: input, dock: 'scheduler-dock', blocked_by: [],
          auto_approved: true, outputs: { result: 'delivery' }, ...(managerTaskId ? { manager_task_id: managerTaskId } : {}) } } }))
    }
    writeBot('scheduler-nested', { map_file: childMap })
    writeBot('scheduler-external', { task_id: leaf })
    writeMap(rootMap, mapTitle, 'nested', 'Gather results', 'scheduler-nested', '', manager)
    writeMap(childMap, 'Native scheduler child', 'worker', 'Prepare file', 'scheduler-external', 'External scheduler leaf input.')

    await page.goto(endpoint)
    await page.getByRole('tab', { name: 'scheduler', exact: true }).click()
    await page.getByRole('button', { name: mapTitle, exact: true }).click()
    await page.getByRole('button', { name: '发起 Map', exact: true }).click()
    await page.getByRole('combobox', { name: '管理者 Task' }).selectOption(manager)
    await page.getByRole('combobox', { name: '管理者 Dock' }).selectOption('scheduler-dock')
    await page.getByRole('textbox', { name: '本次要求', exact: true }).fill(requestText)
    const dialog = page.getByRole('dialog')
    await expect(dialog.getByRole('textbox', { name: '本次要求' })).toHaveValue(requestText)
    expect(requests).toEqual([])
    expect(server.herdrCalls().filter(call => call.kind === 'agent_start')).toEqual([])
    const preview = page.waitForResponse(`${endpoint}/api/scheduler/maps/${rootMap}/launch-preview`)
    const commitResponse = page.waitForResponse(response => response.url().startsWith(endpoint + '/api/workflow/launches/') &&
      response.url().endsWith('/commit') && response.request().method() === 'POST')
    await dialog.getByRole('button', { name: '确认发起', exact: true }).click()
    const checked = await preview
    expect(checked.request().postDataJSON()).toMatchObject({ managerTaskId: manager, dock: 'scheduler-dock', userInput: requestText,
      expectedMapSource: fs.readFileSync(path.join(maps, rootMap), 'utf8') })
    const { title, previewId } = await checked.json()
    expect(title).toMatch(/^Native scheduler Map · [0-9a-f]{6}$/)
    const committed = await commitResponse
    expect(committed.url()).toBe(`${endpoint}/api/workflow/launches/${previewId}/commit`)
    expect(committed.request().postDataJSON()).toEqual({ approved: true })
    expect(committed.ok(), await committed.text()).toBe(true)
    const launch = await committed.json()
    expect(launch.kind).toBe('console')
    expect(launch.agent).toMatchObject({ name: title, purpose: 'manager', thinking: 'low' })
    const identity = launch.agent
    const agentUrl = `${endpoint}/api/agents/console/${identity.agentId}`
    const consoleTab = page.getByRole('tab', { name: 'console', exact: true })
    await expect(consoleTab).toHaveAttribute('aria-selected', 'true')
    await expect(page.getByRole('tab', { name: title, exact: true })).toBeVisible()
    await expect(page.getByRole('button', { name: '拒绝委派', exact: true })).toHaveCount(0)
    await expect.poll(() => server.herdrCalls().filter(call => call.kind === 'agent_start')).toEqual([
      expect.objectContaining({ agent_kind: harness, args: expect.arrayContaining([entrypoint]) }),
    ])
    const first = requests[0]
    const managerInput = first.messages.find(message => message.role === 'user')!
    expect(JSON.parse(messageText(managerInput.content).split('\n')[1])).toMatchObject({ role: 'manager', map: rootMap, request: requestText })
    expect(first.messages.filter(message => message.role === 'system').map(message => messageText(message.content)).join('\n')).toContain(managerPrompt)
    expect(first.reasoning_effort).toBe('low')
    let context: { agentId: string; nodeId: string; executionId: string; autoApproved: boolean } | undefined
    await expect.poll(async () => {
      let agentId: string
      try { agentId = fixtureAgentId(server, sessionId) } catch { return null }
      const response = await postWorkflowFixture(server, '/api/workflow/node/context', { agentId })
      if (!response.ok) return response.status
      context = { ...(await response.json()), agentId }
      return 200
    }).toBe(200)
    expect(context).toMatchObject({ nodeId: 'worker', autoApproved: true })
    const agentId = context!.agentId
    const approval = await postWorkflowFixture(server, '/api/workflow/node/approve', { agentId, executionId: context!.executionId, source: 'auto' })
    expect(approval.ok, await approval.text()).toBe(true)
    const resultText = `Scheduler ${harness} fixture result\n`
    fs.writeFileSync(artifact, resultText)
    const report = await postWorkflowFixture(server, '/api/workflow/node/report', { agentId, body: reportBody, canComplete: true, outputs })
    expect(report.ok, await report.text()).toBe(true)
    const tree = page.getByRole('region', { name: '会话树' })
    const rootEdge = tree.getByRole('button', { name: 'conversation', exact: true })
    const childEdge = tree.getByRole('button', { name: 'Map manager Gather results', exact: true })
    const transcript = page.getByRole('list', { name: '对话正文' })
    const details = page.getByRole('region', { name: '执行详情' })
    const nested = details.getByLabel('节点 Gather results nested 已交接', { exact: true })
    const worker = details.getByLabel('节点 Prepare file worker 已交接', { exact: true })
    const showTools = page.getByRole('button', { name: '显示工具详情', exact: true })
    const dispatch = transcript.locator('summary').filter({ hasText: /dispatch.*done/ })
    async function observeCompletedRoot() {
      await expect(rootEdge).toHaveAttribute('aria-current', 'true')
      await expect(rootEdge.getByText('conversation', { exact: true })).toBeVisible()
      await expect(rootEdge).not.toContainText(mapTitle)
      await expect(rootEdge).toContainText('已结束')
      await expect(childEdge.getByText('Gather results', { exact: true })).toBeVisible()
      await expect(childEdge).toContainText('已结束')
      await expect(tree.getByText(/nested|worker|Prepare file/)).toHaveCount(0)
      await expect(details.getByRole('heading', { name: mapTitle + ' · 已结束', exact: true })).toBeVisible()
      await expect(nested).toBeVisible()
      await expect(nested).toContainText('Gather results')
      await expect(worker).toHaveCount(0)
    }
    async function observeCompletedChild() {
      await expect(childEdge).toHaveAttribute('aria-current', 'true')
      await expect(transcript).toContainText('"role":"manager and node"')
      await expect(details.getByRole('heading', { name: 'Native scheduler child · 已结束', exact: true })).toBeVisible()
      await expect(nested).toHaveCount(0)
      await expect(worker).toContainText('Prepare file')
      await expect(worker).toContainText('已交接')
      await expect(showTools).toBeVisible()
      await expect(dispatch).toBeHidden()
      const historyBefore = historyReads.length
      await worker.focus()
      await expect(worker).toBeFocused()
      await worker.click()
      const workerDetails = details.getByRole('group', { name: '节点 worker 的详情' })
      await expect(workerDetails).toBeVisible()
      await expect(workerDetails).toContainText('自动批准')
      await expect(workerDetails).toContainText('已收集')
      await expect(workerDetails.getByText(reportBody, { exact: true })).toBeVisible()
      await expect(workerDetails).toContainText('Task')
      await workerDetails.getByText('技术详情', { exact: true }).click()
      await expect(workerDetails.getByText('worker', { exact: true })).toBeVisible()
      await expect(workerDetails.getByText('agentId', { exact: true })).toBeVisible()
      await expect(workerDetails.getByText(context!.agentId, { exact: true })).toBeVisible()
      await expect(workerDetails).not.toContainText('Task 名称')
      await expect(page.getByRole('region', { name: '对话阅读区' })).toBeVisible()
      await worker.click()
      await expect(workerDetails).toBeHidden()
      expect(historyReads).toHaveLength(historyBefore)
      // Manager conversations share a Agent. Opening a node must never read the worker's history.
      expect(historyReads.filter(url => new URL(url).pathname.split('/').pop() !== identity.agentId)).toEqual([])
    }
    await observeCompletedRoot()
    const observed = await page.request.get(agentUrl)
    expect(observed.ok(), await observed.text()).toBe(true)
    const state = await observed.json()
    const rootCallId = 'scheduler:' + identity.agentId
    const childCall = state.workflow.calls.find((call: { mapTitle: string }) => call.mapTitle === childMap)
    expect(childCall).toBeDefined()
    expect(state.confirmations).toEqual([])
    expect(state.workflow.calls).toEqual(expect.arrayContaining([
      expect.objectContaining({ callId: rootCallId, conversationId: identity.conversationId, mapTitle: rootMap, status: 'finished', outputs,
        nodes: [expect.objectContaining({ nodeId: 'nested', approved: 'auto', collected: true, status: 'completed',
          execution: { kind: 'native', conversationId: childCall.conversationId } })] }),
      expect.objectContaining({ parentCallId: rootCallId, mapTitle: childMap, status: 'finished', outputs,
        nodes: [expect.objectContaining({ nodeId: 'worker', approved: 'auto', collected: true, status: 'completed', latestReportBody: reportBody,
          execution: { kind: 'external', agentId: context!.agentId } })] }),
    ]))
    expect(fs.readFileSync(artifact, 'utf8')).toBe(resultText)
    expect(requests.flatMap(request => request.tools ?? []).filter(tool => tool.function.name.startsWith('chief_'))).toEqual([])
    expect((await (await page.request.get(endpoint + '/api/chief')).json()).current).toBeNull()
    expect(fs.existsSync(path.join(server.dataDirectory, 'pi-durable-native', 'workflow-ledger.json'))).toBe(false)
    await page.screenshot({ path: info.outputPath('native-scheduler-completed.png'), fullPage: true })
    await info.attach('workflow-snapshot', { body: JSON.stringify(state.workflow, null, 2), contentType: 'application/json' })

    // Conversation focus is a page behavior over the live run: the selected
    // edge replaces the body, while the full root path and run-level actions
    // stay. Only the selected conversation's history is read.
    await showTools.click()
    await expect(dispatch).toBeVisible()
    const childConversationId = childCall.conversationId
    expect(historyReads.filter(url => url.includes('conversationId=' + childConversationId))).toEqual([])
    const childHistory = page.waitForResponse(response => response.url() ===
      `${endpoint}/api/agents/console/history/${identity.agentId}?conversationId=${childConversationId}`)
    await childEdge.click()
    expect((await childHistory).ok(), 'child history read').toBe(true)
    await observeCompletedChild()
    await expect(rootEdge).not.toHaveAttribute('aria-current')
    await expect(transcript).toContainText(childMap)
    // The child Map's input mentions the parent request, so only the root
    // conversation's own request field proves the body was replaced.
    await expect(transcript).not.toContainText('"request":"' + requestText + '"')
    // The native nested execution is represented by the child Map's edge, so the
    // retained root path is the root edge plus the child conversation edge.
    await expect(rootEdge).toBeVisible()
    await expect(tree.getByRole('listitem', { name: 'Map manager Gather results' })).toBeVisible()
    await showTools.click()
    await expect(dispatch).toBeVisible()

    // P6: reopening Console after a refresh restores the focused conversation
    // while the run lives, without falling back to the root body.
    await page.reload()
    await consoleTab.click()
    await expect(tree.getByRole('button', { name: 'Map manager Gather results', exact: true }))
      .toHaveAttribute('aria-current', 'true')
    await expect(tree.getByRole('button', { name: 'conversation', exact: true })).not.toHaveAttribute('aria-current')
    await expect(transcript).toContainText('"role":"manager and node"')
    await expect(transcript).not.toContainText('"request":"' + requestText + '"')

    await expect(showTools).toBeVisible()
    await expect(dispatch).toBeHidden()
    const rootHistory = page.waitForResponse(response => response.url() ===
      `${endpoint}/api/agents/console/history/${identity.agentId}`)
    await rootEdge.click()
    expect((await rootHistory).ok(), 'root history read').toBe(true)
    await expect(rootEdge).toHaveAttribute('aria-current', 'true')
    await expect(transcript).toContainText(requestText)
    await page.screenshot({ path: info.outputPath('native-scheduler-child-conversation.png'), fullPage: true })
    const composer = page.getByRole('textbox', { name: '消息', exact: true })
    const parentDraft = 'Unsent scheduler draft ' + harness
    await composer.fill(parentDraft)
    await test.step('Navigate the same root and child Managers by touch without sending the draft', async () => {
      const desktop = page.viewportSize()!
      const before = conversationWrites.length
      const toggle = page.getByRole('button', { name: '会话树', exact: true })
      const drawer = page.getByRole('dialog', { name: '编排详情' })
      const back = drawer.getByRole('button', { name: '返回会话树', exact: true })
      const close = drawer.getByRole('button', { name: '关闭', exact: true })
      await page.setViewportSize({ width: 390, height: 844 })
      await expect(toggle).toHaveAttribute('aria-expanded', 'false')
      const inspect = page.getByRole('button', { name: '执行详情', exact: true })
      await inspect.tap()
      await expect(drawer.getByRole('heading', { name: mapTitle + ' · 已结束', exact: true })).toBeVisible()
      await expect(nested).toBeVisible()
      await expect(tree).toBeHidden()
      await page.screenshot({ path: info.outputPath('07-root.png') })

      await back.tap()
      await expect(rootEdge).toHaveAttribute('aria-current', 'true')
      await childEdge.tap()
      await expect(drawer).toBeHidden()
      await inspect.tap()
      await expect(worker).toBeVisible()
      await expect(tree).toBeHidden()
      await back.tap()
      await expect(childEdge).toHaveAttribute('aria-current', 'true')
      await close.tap()
      await expect(drawer).toBeHidden()
      await expect(transcript).toContainText('"role":"manager and node"')
      await expect(composer).toHaveValue('')

      await inspect.tap()
      await expect(worker).toBeVisible()
      await back.tap()
      await rootEdge.tap()
      await expect(drawer).toBeHidden()
      await inspect.tap()
      await expect(nested).toBeVisible()
      await close.tap()
      await expect(drawer).toBeHidden()
      await expect(transcript).toContainText('"request":"' + requestText + '"')
      await expect(composer).toHaveValue(parentDraft)
      await page.setViewportSize(desktop)
      await expect(rootEdge).toHaveAttribute('aria-current', 'true')
      const writes = conversationWrites.slice(before)
      await info.attach('touch-navigation', { body: JSON.stringify(writes), contentType: 'application/json' })
      expect(writes).toEqual([
        { url: agentUrl + '/focus', runId: identity.runId, conversationId: childConversationId },
        { url: agentUrl + '/focus', runId: identity.runId, conversationId: identity.conversationId },
      ])
    })
    await nested.click()
    await details.getByText('调用信息', { exact: true }).click()
    await details.getByRole('button', { name: '进入子 Map Native scheduler child', exact: true }).click()
    await expect(childEdge).toHaveAttribute('aria-current', 'true')
    await expect(composer).toHaveValue('')

    // The composer targets the selected Map conversation: the controlled
    // provider receives the child manager's own transcript, its reply lands in
    // the selected body, and the root body stays untouched.
    await composer.fill(followUpInput)
    const inputResponse = page.waitForResponse(response => response.url() === agentUrl + '/input' &&
      response.request().method() === 'POST')
    await page.getByRole('button', { name: '发送', exact: true }).click()
    const accepted = await inputResponse
    expect(accepted.ok(), await accepted.text()).toBe(true)
    await expect(transcript).toContainText(followUpInput)
    await expect(transcript).toContainText(followUpReply)
    await expect.poll(() => requests.filter(request => request.messages.some(message => message.role === 'user' &&
      messageText(message.content) === followUpInput)).length).toBe(1)
    const followUp = requests.find(request => request.messages.some(message => message.role === 'user' &&
      messageText(message.content) === followUpInput))!
    const followUpConversation = followUp.messages.map(message => message.content ? messageText(message.content) : '').join('\n')
    expect(followUpConversation).toContain('"role":"manager and node"')
    expect(followUpConversation).toContain('"map":"' + childMap + '"')
    expect(followUpConversation).not.toContain('"request":"' + requestText + '"')
    expect(server.herdrCalls().filter(call => call.kind === 'agent_start')).toHaveLength(1)
    expect((await (await page.request.get(endpoint + '/api/agents/console')).json()).agents).toHaveLength(1)
    const rootAfterInput = page.waitForResponse(response => response.url() ===
      `${endpoint}/api/agents/console/history/${identity.agentId}`)
    await details.getByRole('button', { name: '返回父 Manager', exact: true }).click()
    expect((await rootAfterInput).ok(), 'root history after child input').toBe(true)
    await expect(composer).toHaveValue(parentDraft)
    await expect(details.getByRole('group', { name: '节点 nested 的详情' })).toBeVisible()
    await expect(details.getByText(rootCallId, { exact: true })).toBeVisible()
    await expect(rootEdge).toHaveAttribute('aria-current', 'true')
    await expect(transcript).toContainText(requestText)
    await expect(transcript).not.toContainText(followUpInput)
    await expect(transcript).not.toContainText(followUpReply)
    await childEdge.click()
    await expect(childEdge).toHaveAttribute('aria-current', 'true')
    await expect(transcript).toContainText(followUpReply)

    await page.getByRole('button', { name: '释放会话', exact: true }).click()
    await expect(page.getByText('尚无打开的 Console Agent。', { exact: true })).toBeVisible()
    const deleted = await page.request.post(`${endpoint}/api/scheduler/maps/${rootMap}/delete`, { data: {} })
    expect(deleted.ok(), await deleted.text()).toBe(true)
    expect(fs.existsSync(path.join(maps, rootMap))).toBe(false)
    const replay = await page.request.post(committed.url(), { data: { approved: true } })
    expect(replay.ok(), await replay.text()).toBe(true)
    expect(await replay.json()).toMatchObject({ kind: 'console', agent: { agentId: identity.agentId, runId: identity.runId,
      conversationId: identity.conversationId } })
    const historyResponse = await page.request.get(`${endpoint}/api/agents/console/history/${identity.agentId}`)
    expect(historyResponse.ok(), await historyResponse.text()).toBe(true)
    expect((await historyResponse.json()).messages.filter((message: { role: string; text: string }) => message.role === 'user')).toEqual([
      expect.objectContaining({ text: expect.stringContaining(requestText) }),
    ])
    await page.getByRole('tab', { name: '历史', exact: true }).click()
    const resumedResponse = page.waitForResponse(response => response.url() === agentUrl + '/resume')
    await page.getByRole('button', { name: `Resume ${identity.name}`, exact: true }).click()
    const resumed = await resumedResponse
    expect(resumed.ok(), await resumed.text()).toBe(true)
    const reopened = await resumed.json()
    expect(reopened).toMatchObject({ agentId: identity.agentId, conversationId: identity.conversationId, name: title })
    expect(reopened.runId).not.toBe(identity.runId)
    expect(fs.existsSync(path.join(maps, rootMap))).toBe(false)
    await rootEdge.click()
    await observeCompletedRoot()
    await childEdge.click()
    await observeCompletedChild()
    expect(server.herdrCalls().filter(call => call.kind === 'agent_start')).toHaveLength(1)
    await page.getByRole('button', { name: '释放会话', exact: true }).click()
    await expect(page.getByText('尚无打开的 Console Agent。', { exact: true })).toBeVisible()
  }))

test('无关联 Bot previews and commits edited Map parameters to the native scheduler',
  async ({ page }, info) => withNativeScheduler('pi', info, async ({ server, requests }) => {
    const maps = installCreateBot(server)
    const source = 'create-task-v2.json'
    const replacement = 'create-task-script-type.json'
    for (const file of [source, replacement]) fs.copyFileSync(path.join(release, 'workflow-maps', file), path.join(maps, file))
    fs.appendFileSync(server.configPath, `\n[core.roots]\nmeta_data = '${path.dirname(maps)}'\n`)
    const manager = 'task-18ee08eb121a3bd4-0'
    fs.writeFileSync(server.storageFile, JSON.stringify({ tasks: [
      { id: manager, name: 'Local manager', taskType: 'manager', harness: 'pi-durable', model: 'scheduler-model', thinking: 'low', skill: null, prompt: managerPrompt },
      ...stages.map(({ task, node }) => ({ id: task, name: node, taskType: 'normal', harness: 'pi', model: 'default', thinking: 'default', skill: null, prompt: '' })),
    ] }))
    await server.restart()
    const endpoint = server.baseURL
    for (const id of ['default/bot-playground', 'hugosol/pi-argonauts']) {
      const dock = path.join(server.cwd, id)
      fs.mkdirSync(dock, { recursive: true })
      await jsonPost(endpoint, '/api/docks', { id, path: dock })
    }
    await page.goto(endpoint)
    await page.getByTestId('tab-scheduler').click()
    await page.getByRole('button', { name: '创建task-V2', exact: true }).click()
    await page.getByRole('region', { name: 'Map 预览', exact: true }).getByRole('button', { name: '无关联 Bot', exact: true }).click()
    const dialog = page.getByRole('dialog', { name: '发起 Map · 创建bot-V2', exact: true })
    const title = dialog.getByRole('textbox', { name: '快捷标题' })
    const quickTitle = '脚本类型审查'
    const name = `创建bot-V2 · ${quickTitle}`
    await title.fill(`  ${quickTitle}  `)
    await expect(dialog.getByText(name, { exact: true })).toBeVisible()
    await title.press('Enter')
    await expect(title).toHaveValue(quickTitle)
    const ref = dialog.getByRole('textbox', { name: '文本输入 target_ref', exact: true })
    await expect(dialog.getByRole('textbox', { name: '文本输入 target_type', exact: true })).toHaveValue('map')
    await expect(ref).toHaveValue(source)
    await ref.fill(replacement)
    await dialog.getByRole('button', { name: '恢复原值 target_ref' }).click()
    await expect(ref).toHaveValue(source)
    await ref.fill(replacement)
    await expect(dialog.getByRole('group', { name: '参数 target_type' })).toContainText('入口带入')
    await expect(dialog.getByRole('group', { name: '参数 target_ref' })).toContainText('已修改')
    expect(requests).toEqual([])
    const preview = page.waitForResponse(`${endpoint}/api/scheduler/maps/${mapFile}/launch-preview`)
    const commit = page.waitForResponse(response => response.url().startsWith(endpoint + '/api/workflow/launches/') &&
      response.url().endsWith('/commit') && response.request().method() === 'POST')
    await dialog.getByRole('button', { name: '确认发起', exact: true }).click()
    const reviewed = await preview
    expect(reviewed.ok(), await reviewed.text()).toBe(true)
    expect(reviewed.request().postDataJSON().parameters).toEqual({ target_type: 'map', target_ref: replacement })
    const { previewId } = await reviewed.json()
    const committed = await commit
    expect(committed.url()).toBe(`${endpoint}/api/workflow/launches/${previewId}/commit`)
    expect(committed.ok(), await committed.text()).toBe(true)
    const launch = await committed.json()
    expect(launch).toMatchObject({ kind: 'console', agent: { purpose: 'manager' } })
    await expect(page.getByRole('tab', { name: 'console', exact: true })).toHaveAttribute('aria-selected', 'true')
    await expect.poll(() => {
      const input = requests[0]?.messages.find(message => message.role === 'user')
      return input && JSON.parse(messageText(input.content).split('\n')[1])
    }).toMatchObject({ role: 'manager', map: mapFile })
    const response = await page.request.get(`${endpoint}/api/agents/console/${launch.agent.agentId}`)
    expect(response.ok(), await response.text()).toBe(true)
    const state = await response.json()
    const [call] = state.workflow.calls
    expect(call.mapTitle).toBe(mapFile)
    const bindings = call.bindings.map(({ id, path }: { id: string; path: string }) => [id, fs.readFileSync(path, 'utf8')])
    expect(Object.fromEntries(bindings)).toEqual({ target_type: 'map', target_ref: replacement })
    expect(JSON.stringify(requests[0].messages)).not.toContain(quickTitle)
    const heading = page.getByRole('heading', { name, exact: true })
    await expect(heading).toBeVisible()
    await page.getByRole('button', { name: '释放会话', exact: true }).click()
    await expect(page.getByText('尚无打开的 Console Agent。', { exact: true })).toBeVisible()

    const definition = path.join(maps, mapFile)
    fs.writeFileSync(definition, JSON.stringify({ ...JSON.parse(fs.readFileSync(definition, 'utf8')), title: '改名后的流程' }))
    await page.getByRole('tab', { name: '历史', exact: true }).click()
    const search = page.getByRole('searchbox', { name: '查找历史' })
    await search.fill('改名后的流程')
    await expect(page.getByText('没有匹配的历史。试试其他名称或用途。')).toBeVisible()
    await search.fill(quickTitle)
    await page.getByRole('button', { name: `Resume ${name}`, exact: true }).click()
    await expect(heading).toBeVisible()
    await page.getByRole('button', { name: '释放会话', exact: true }).click()
    await expect(page.getByText('尚无打开的 Console Agent。', { exact: true })).toBeVisible()
  }))
