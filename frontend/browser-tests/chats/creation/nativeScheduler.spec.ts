import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, test } from '@playwright/test'
import { fixtureChatId, postWorkflowFixture, startLoopbackHttpServer, startServer } from '../../support/support'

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

// Mechanism only: the loopback provider selects tools, and controlled Herdr records the Pi/OMP launch.
// The authenticated fixture node writes and reports its file; no installed host, Suite extension, or real model runs.
for (const agent of ['pi', 'omp'] as const) test(`scheduler starts and reopens a native manager with an external ${agent} node (controlled mechanism)`, async ({ page }, info) => {
  const module = process.env.NATIVE_WORKFLOW_MODULE
  if (!module || !path.isAbsolute(module) || !fs.existsSync(module)) throw new Error('Set NATIVE_WORKFLOW_MODULE to the candidate bundle')
  const server = await startServer({ herdr: {} })
  const directory = path.dirname(server.localConfigPath)
  const zone = path.join(directory, 'scheduler-zone')
  const artifact = path.join(zone, 'result.txt')
  const outputs = [{ id: 'result', path: artifact }]
  const requests: ProviderRequest[] = []
  const followUpInput = `Child manager follow-up ${agent}.`
  const followUpReply = `Child manager follow-up reply ${agent}.`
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
      { name: 'run', args: { action: 'finish', outputs } },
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
    fs.mkdirSync(zone)
    const definitions = path.join(server.cwd, 'meta-data')
    const maps = path.join(definitions, 'workflow-maps')
    const bots = path.join(definitions, 'bots')
    fs.mkdirSync(maps, { recursive: true })
    fs.mkdirSync(bots, { recursive: true })
    const suite = 'scheduler-' + agent
    const entrypoint = path.join(definitions, 'scheduler-suite.ts')
    fs.writeFileSync(entrypoint, "throw new Error('Controlled Herdr must not execute Suite extensions')\n")
    fs.writeFileSync(path.join(definitions, 'suites.json'), JSON.stringify({ suites: [{
      id: suite, name: 'Scheduler fixture · ' + (agent === 'pi' ? 'Pi' : 'OMP'), harness: agent, extensions: [entrypoint], skills: [], mcp: [],
      ...(agent === 'pi' ? { prompts: [], codemode: 'on' } : { lsp: [], dap: [] }),
    }] }))
    fs.writeFileSync(path.join(directory, 'auth.json'), JSON.stringify({ fixture: { type: 'api_key', key: fixtureKey } }))
    fs.writeFileSync(path.join(directory, 'models.json'), JSON.stringify({ providers: { fixture: {
      baseUrl: provider.baseURL + '/v1', api: 'openai-completions', models: [{ id: 'mechanical', reasoning: true,
        compat: { supportsReasoningEffort: true, thinkingFormat: 'openai' } }],
    } } }))
    fs.appendFileSync(server.metadataFile, '\n[[models]]\nid = "scheduler-model"\nlabel = "Scheduler fixture model"\nprovider_model = "fixture/mechanical"\nthinking = { pi-durable = ["low"] }\n')
    fs.appendFileSync(server.localConfigPath, '\nproject = ' + JSON.stringify(fileURLToPath(new URL('../../../../', import.meta.url))) +
      '\n[core.chat.pi-durable]\nnode = ' + JSON.stringify(process.execPath) +
      '\nauth_file = "auth.json"\ndata_directory = "native-durable"\nnative_workflow = { module = ' + JSON.stringify(module) + ' }\n')
    const sessionId = 'native-scheduler-' + agent
    const sessionFile = path.join(zone, 'session.jsonl')
    fs.writeFileSync(sessionFile, JSON.stringify({ type: 'session', version: 3, id: sessionId, cwd: zone }) + '\n')
    server.setHerdrBehavior({ native_session: agent === 'pi'
      ? { source: 'herdr:pi', agent, kind: 'path', value: sessionFile }
      : { source: 'herdr:omp', agent, kind: 'id', value: sessionId }, native_cwd: zone })
    await server.restart()
    const endpoint = server.baseURL
    const historyReads: string[] = []
    page.on('request', request => {
      if (new URL(request.url()).pathname.startsWith('/api/chats/orchestrate/history/')) historyReads.push(request.url())
    })
    const registered = await page.request.post(endpoint + '/api/zones', { data: { id: 'scheduler-zone', path: zone } })
    expect(registered.ok(), await registered.text()).toBe(true)
    async function createTask(data: { name: string } & Record<string, unknown>) {
      const response = await page.request.post(endpoint + '/api/tasks', { data: { chatName: '{task.name}', ...data } })
      expect(response.ok(), await response.text()).toBe(true)
      return (await response.json()).tasks.find((task: { name: string }) => task.name === data.name).id as string
    }
    const leaf = await createTask({ name: 'Original external leaf', taskType: 'normal', agent, model: 'default', thinking: 'default',
      skill: 'code-review', prompt: 'Keep the external leaf Task prompt.', suite })
    const manager = await createTask({ name: 'Native scheduler manager', taskType: 'manager', agent: 'pi-durable', model: 'scheduler-model',
      thinking: 'low', skill: null, prompt: managerPrompt })
    function writeBot(id: string, target: object) {
      fs.writeFileSync(path.join(bots, id + '.json'), JSON.stringify({ id, name: id, when: '', description: '', input_rule: '', output_rule: '', ...target }))
    }
    function writeMap(file: string, title: string, nodeId: string, botId: string, input: string, managerTaskId?: string) {
      fs.writeFileSync(path.join(maps, file), JSON.stringify({ title, description: '', map_output_rule: { files: [{ id: 'result' }] },
        nodes: { [nodeId]: { title: nodeId, bot_id: botId, input, zone: 'scheduler-zone', blocked_by: [],
          auto_approved: true, output_rule: [{ id: 'result' }], ...(managerTaskId ? { manager_task_id: managerTaskId } : {}) } } }))
    }
    writeBot('scheduler-nested', { map_file: childMap })
    writeBot('scheduler-external', { task_id: leaf })
    writeMap(rootMap, mapTitle, 'nested', 'scheduler-nested', '', manager)
    writeMap(childMap, 'Native scheduler child', 'worker', 'scheduler-external', 'External scheduler leaf input.')

    await page.goto(endpoint + '?layout=expanded')
    await page.getByRole('tab', { name: 'scheduler', exact: true }).click()
    await page.getByRole('button', { name: mapTitle, exact: true }).click()
    await page.getByRole('button', { name: '开始', exact: true }).click()
    await page.getByRole('combobox', { name: '管理者 Task' }).selectOption(manager)
    await page.getByRole('combobox', { name: '管理者 zone' }).selectOption('scheduler-zone')
    await page.getByRole('textbox', { name: '本次要求', exact: true }).fill(requestText)
    await page.getByRole('button', { name: '校验启动配置', exact: true }).click()
    await expect(page.getByText(/配置校验通过/)).toBeVisible()
    await page.getByRole('button', { name: '发起流程', exact: true }).click()
    const dialog = page.getByRole('dialog')
    await expect(dialog).toContainText(requestText)
    expect(requests).toEqual([])
    expect(server.herdrCalls().filter(call => call.kind === 'agent_start')).toEqual([])
    const commitResponse = page.waitForResponse(response => response.url().startsWith(endpoint + '/api/workflow/launches/') &&
      response.url().endsWith('/commit') && response.request().method() === 'POST')
    await dialog.getByRole('button', { name: '批准本次操作', exact: true }).click()
    const committed = await commitResponse
    expect(committed.ok(), await committed.text()).toBe(true)
    const launch = await committed.json()
    expect(launch.kind).toBe('orchestrate')
    expect(launch.chat).toMatchObject({ purpose: 'manager', thinking: 'low' })
    const identity = launch.chat
    const chatUrl = `${endpoint}/api/chats/orchestrate/${identity.chatId}`
    const orchestrateTab = page.getByRole('tab', { name: 'orchestrate', exact: true })
    await expect(orchestrateTab).toHaveAttribute('aria-selected', 'true')
    await expect(page.getByRole('heading', { name: '确认 Bot 委派启动', exact: true })).toHaveCount(0)
    await expect.poll(() => server.herdrCalls().filter(call => call.kind === 'agent_start')).toEqual([
      expect.objectContaining({ agent_kind: agent, args: expect.arrayContaining([entrypoint]) }),
    ])
    const first = requests[0]
    const managerInput = first.messages.find(message => message.role === 'user')!
    expect(JSON.parse(messageText(managerInput.content).split('\n')[1])).toMatchObject({ role: 'manager', map: rootMap, request: requestText })
    expect(first.messages.filter(message => message.role === 'system').map(message => messageText(message.content)).join('\n')).toContain(managerPrompt)
    expect(first.reasoning_effort).toBe('low')
    let context: { chatId: string; nodeId: string; executionId: string; autoApproved: boolean } | undefined
    await expect.poll(async () => {
      let chatId: string
      try { chatId = fixtureChatId(server, sessionId) } catch { return null }
      const response = await postWorkflowFixture(server, '/api/workflow/node/context', { chatId })
      if (!response.ok) return response.status
      context = { ...(await response.json()), chatId }
      return 200
    }).toBe(200)
    expect(context).toMatchObject({ nodeId: 'worker', autoApproved: true })
    const chatId = context!.chatId
    const approval = await postWorkflowFixture(server, '/api/workflow/node/approve', { chatId, executionId: context!.executionId, source: 'auto' })
    expect(approval.ok, await approval.text()).toBe(true)
    const resultText = `Scheduler ${agent} fixture result\n`
    fs.writeFileSync(artifact, resultText)
    const report = await postWorkflowFixture(server, '/api/workflow/node/report', { chatId, body: reportBody, canComplete: true, outputs })
    expect(report.ok, await report.text()).toBe(true)
    async function observeCompletedMaps() {
      const tree = page.getByRole('region', { name: '会话树' })
      const rootRow = tree.getByText('根 conversation', { exact: true }).locator('..')
      await expect(rootRow).toContainText(rootMap)
      await expect(rootRow).toContainText('已结束')
      // The native execution is the child Map's conversation edge, not a node endpoint.
      const child = tree.getByRole('listitem', { name: 'Map manager ' + childMap })
      await expect(child.getByText(childMap, { exact: true })).toBeVisible()
      const childRow = child.getByText(childMap, { exact: true }).locator('..')
      await expect(childRow).toContainText('已结束')
      await expect(tree.getByRole('button', { name: /^节点 nested/ })).toHaveCount(0)
      // The external execution ends in a focusable virtual-edge node endpoint.
      const workerEndpoint = child.getByRole('button', { name: '节点 worker completed' })
      await expect(workerEndpoint).toBeVisible()
      await workerEndpoint.focus()
      await expect(workerEndpoint).toBeFocused()
      const historyBefore = historyReads.length
      await workerEndpoint.click()
      const endpointDetails = child.getByRole('group', { name: '节点 worker 的详情' })
      await expect(endpointDetails).toBeVisible()
      await expect(endpointDetails).toContainText('chatId')
      await expect(endpointDetails).toContainText(context!.chatId)
      await expect(endpointDetails).toContainText('kind')
      await expect(endpointDetails).toContainText('task')
      await expect(endpointDetails).toContainText('status')
      await expect(endpointDetails).toContainText('completed')
      await expect(endpointDetails).toContainText('approved')
      await expect(endpointDetails).toContainText('auto')
      await expect(endpointDetails).toContainText('collected')
      await expect(endpointDetails).toContainText('true')
      await expect(endpointDetails).not.toContainText('Task 名称')
      await expect(page.getByRole('region', { name: '对话阅读区' })).toBeVisible()
      expect(historyReads).toEqual(historyReads.slice(0, historyBefore))
      // Only the manager's own transcript may be read; child node Chats stay unread.
      // Conversation-scoped reads of this same Chat (from the focus section) are fine.
      const historyChatId = (url: string) => new URL(url).pathname.split('/').pop()
      expect(historyReads.filter(url => historyChatId(url) !== identity.chatId)).toEqual([])
      await workerEndpoint.click()
      await expect(child.getByRole('group', { name: '节点 worker 的详情' })).toHaveCount(0)
      const summaryToggle = page.getByText('运行概要 · 2', { exact: true })
      await summaryToggle.click()
      const runSummary = summaryToggle.locator('..')
      await expect(page.getByRole('heading', { name: rootMap + ' · 已结束', exact: true })).toBeVisible()
      await expect(page.getByRole('heading', { name: childMap + ' · 已结束', exact: true })).toBeVisible()
      await expect(runSummary.getByRole('listitem').filter({ hasText: 'nested · completed' })).toBeVisible()
      await expect(runSummary.getByRole('listitem').filter({ hasText: 'worker · completed' })).toBeVisible()
      await expect(page.getByText(reportBody, { exact: true })).toBeVisible()
    }
    await observeCompletedMaps()
    const observed = await page.request.get(chatUrl)
    expect(observed.ok(), await observed.text()).toBe(true)
    const state = await observed.json()
    const rootCallId = 'scheduler:' + identity.chatId
    const childCall = state.workflow.calls.find((call: { mapTitle: string }) => call.mapTitle === childMap)
    expect(childCall).toBeDefined()
    expect(state.confirmations).toEqual([])
    expect(state.workflow.calls).toEqual(expect.arrayContaining([
      expect.objectContaining({ callId: rootCallId, conversationId: identity.conversationId, mapTitle: rootMap, status: 'finished', outputs,
        nodes: [expect.objectContaining({ nodeId: 'nested', approved: 'auto', collected: true, status: 'completed',
          execution: { kind: 'native', conversationId: childCall.conversationId } })] }),
      expect.objectContaining({ parentCallId: rootCallId, mapTitle: childMap, status: 'finished', outputs,
        nodes: [expect.objectContaining({ nodeId: 'worker', approved: 'auto', collected: true, status: 'completed', latestReportBody: reportBody,
          execution: { kind: 'external', chatId: context!.chatId } })] }),
    ]))
    expect(fs.readFileSync(artifact, 'utf8')).toBe(resultText)
    expect(requests.flatMap(request => request.tools ?? []).filter(tool => tool.function.name.startsWith('chief_'))).toEqual([])
    expect((await (await page.request.get(endpoint + '/api/chief')).json()).current).toBeNull()
    expect(fs.existsSync(path.join(directory, 'native-durable', 'workflow-ledger.json'))).toBe(false)
    await page.screenshot({ path: info.outputPath('native-scheduler-completed.png'), fullPage: true })
    await info.attach('workflow-snapshot', { body: JSON.stringify(state.workflow, null, 2), contentType: 'application/json' })

    // Conversation focus is a page behavior over the live run: the selected
    // edge replaces the body, while the full root path and run-level actions
    // stay. Only the selected conversation's history is read.
    const tree = page.getByRole('region', { name: '会话树' })
    const transcript = page.getByRole('list', { name: '对话正文' })
    const rootEdge = tree.getByRole('button', { name: '根 conversation', exact: true })
    const childEdge = tree.getByRole('button', { name: 'Map manager ' + childMap, exact: true })
    await expect(rootEdge).toHaveAttribute('aria-current', 'true')
    const childConversationId = (state.workflow.calls as { mapTitle: string; conversationId: number }[])
      .find(call => call.mapTitle === childMap)!.conversationId
    const historyRequests: string[] = []
    page.on('request', request => {
      if (request.url().includes('/api/chats/orchestrate/history/')) historyRequests.push(request.url())
    })
    expect(historyRequests.filter(url => url.includes('conversationId=' + childConversationId))).toEqual([])
    const childHistory = page.waitForResponse(response => response.url() ===
      `${endpoint}/api/chats/orchestrate/history/${identity.chatId}?conversationId=${childConversationId}`)
    await childEdge.click()
    expect((await childHistory).ok(), 'child history read').toBe(true)
    await expect(childEdge).toHaveAttribute('aria-current', 'true')
    await expect(rootEdge).not.toHaveAttribute('aria-current')
    await expect(transcript).toContainText(childMap)
    await expect(transcript).toContainText('"role":"manager and node"')
    // The child Map's input mentions the parent request, so only the root
    // conversation's own request field proves the body was replaced.
    await expect(transcript).not.toContainText('"request":"' + requestText + '"')
    // The native nested execution is represented by the child Map's edge, so the
    // retained root path is the root edge plus the child conversation edge.
    await expect(rootEdge).toBeVisible()
    await expect(tree.getByRole('listitem', { name: 'Map manager ' + childMap })).toBeVisible()

    // P6: a real page refresh restores the focused conversation while the run
    // lives; the page does not fall back to the root body.
    await page.reload()
    await page.getByRole('tab', { name: 'orchestrate', exact: true }).click()
    await expect(tree.getByRole('button', { name: 'Map manager ' + childMap, exact: true }))
      .toHaveAttribute('aria-current', 'true')
    await expect(tree.getByRole('button', { name: '根 conversation', exact: true })).not.toHaveAttribute('aria-current')
    await expect(transcript).toContainText('"role":"manager and node"')
    await expect(transcript).not.toContainText('"request":"' + requestText + '"')

    const rootHistory = page.waitForResponse(response => response.url() ===
      `${endpoint}/api/chats/orchestrate/history/${identity.chatId}`)
    await rootEdge.click()
    expect((await rootHistory).ok(), 'root history read').toBe(true)
    await expect(rootEdge).toHaveAttribute('aria-current', 'true')
    await expect(transcript).toContainText(requestText)
    await page.screenshot({ path: info.outputPath('native-scheduler-child-conversation.png'), fullPage: true })
    await childEdge.click()
    await expect(childEdge).toHaveAttribute('aria-current', 'true')

    // The composer targets the selected Map conversation: the controlled
    // provider receives the child manager's own transcript, its reply lands in
    // the selected body, and the root body stays untouched.
    const composer = page.getByRole('textbox', { name: '消息', exact: true })
    await composer.fill(followUpInput)
    const inputResponse = page.waitForResponse(response => response.url() === chatUrl + '/input' &&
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
    expect((await (await page.request.get(endpoint + '/api/chats/orchestrate')).json()).chats).toHaveLength(1)
    const rootAfterInput = page.waitForResponse(response => response.url() ===
      `${endpoint}/api/chats/orchestrate/history/${identity.chatId}`)
    await rootEdge.click()
    expect((await rootAfterInput).ok(), 'root history after child input').toBe(true)
    await expect(rootEdge).toHaveAttribute('aria-current', 'true')
    await expect(transcript).toContainText(requestText)
    await expect(transcript).not.toContainText(followUpInput)
    await expect(transcript).not.toContainText(followUpReply)
    await childEdge.click()
    await expect(childEdge).toHaveAttribute('aria-current', 'true')
    await expect(transcript).toContainText(followUpReply)

    await page.getByRole('button', { name: '释放会话', exact: true }).click()
    await expect(page.getByText('尚无打开的 orchestrate Chat。', { exact: true })).toBeVisible()
    fs.unlinkSync(path.join(maps, rootMap))
    const replay = await page.request.post(committed.url(), { data: { approved: true } })
    expect(replay.ok(), await replay.text()).toBe(true)
    expect(await replay.json()).toMatchObject({ kind: 'orchestrate', chat: { chatId: identity.chatId, runId: identity.runId,
      conversationId: identity.conversationId } })
    const historyResponse = await page.request.get(`${endpoint}/api/chats/orchestrate/history/${identity.chatId}`)
    expect(historyResponse.ok(), await historyResponse.text()).toBe(true)
    expect((await historyResponse.json()).messages.filter((message: { role: string; text: string }) => message.role === 'user')).toEqual([
      expect.objectContaining({ text: expect.stringContaining(requestText) }),
    ])
    await page.getByRole('tab', { name: '历史', exact: true }).click()
    const resumedResponse = page.waitForResponse(response => response.url() === chatUrl + '/resume')
    await page.getByRole('button', { name: `Resume ${identity.name}`, exact: true }).click()
    const resumed = await resumedResponse
    expect(resumed.ok(), await resumed.text()).toBe(true)
    const reopened = await resumed.json()
    expect(reopened).toMatchObject({ chatId: identity.chatId, conversationId: identity.conversationId })
    expect(reopened.runId).not.toBe(identity.runId)
    expect(fs.existsSync(path.join(maps, rootMap))).toBe(false)
    await observeCompletedMaps()
    expect(server.herdrCalls().filter(call => call.kind === 'agent_start')).toHaveLength(1)
    await page.getByRole('button', { name: '释放会话', exact: true }).click()
    await expect(page.getByText('尚无打开的 orchestrate Chat。', { exact: true })).toBeVisible()
  } finally {
    await info.attach('provider-requests', { body: JSON.stringify(requests, null, 2), contentType: 'application/json' })
    await info.attach('backend-log', { body: server.diagnostics(), contentType: 'text/plain' })
    try { await server.cleanup() } finally { await provider.close() }
  }
})
