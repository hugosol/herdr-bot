import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, test } from '@playwright/test'
import { fixtureAgentConnection, fixtureAgentId, postAsAgent, startLoopbackHttpServer, startServer, testWorkflowModule, writeSuite } from '../../support/support'
import { selectAgentOption } from '../../support/ui'
import { historySnapshot } from '../../support/history'

// Controlled Herdr proves launch and report protocol, not installed Pi/OMP or Suite execution.
const dispatches = [['pi', 'manual'], ['omp', 'manual'], ['pi', 'auto'], ['omp', 'auto']] as const
for (const [harness, source] of dispatches) test(`native chief delegates ${harness} Task without waiting and reads its later report (${source})`, async ({ page }, info) => {
  const autoComplete = source === 'auto'
  const module = testWorkflowModule()
  const requests: { messages: { role: string; content: string | { text?: string }[]; tool_calls?: unknown[] }[] }[] = []
  const pageRequests: string[] = []
  let reportId = ''
  const args = { botId: 'chief-task', dockId: 'chief-task-dock', input: 'TASK-BUSINESS-INPUT', materials: [], output_rule: [{ id: 'result' }] }
  const provider = await startLoopbackHttpServer(async (request, response) => {
    if (request.method !== 'POST' || request.url !== '/v1/chat/completions' || request.headers.authorization !== 'Bearer owned-chief-task') {
      response.writeHead(400).end()
      return
    }
    const chunks: Buffer[] = []
    for await (const chunk of request) chunks.push(chunk)
    const body = JSON.parse(Buffer.concat(chunks).toString())
    requests.push(body)
    const messages = body.messages as typeof requests[number]['messages']
    const text = (value: typeof messages[number]['content']) => typeof value === 'string' ? value : value.map(part => part.text ?? '').join('')
    const last = messages.findLastIndex(message => message.role === 'user' &&
      (text(message.content).startsWith('TASK-DELEGATE') || text(message.content).startsWith('Chief report\n') || text(message.content).startsWith('TASK-READ')))
    const current = last < 0 ? '' : text(messages[last].content)
    const count = messages.slice(last + 1).reduce((total, message) => total + (message.tool_calls?.length ?? 0), 0)
    const notifiedReport = current.match(/Report: ([^\s\\]+)/)?.[1]
    const commands = current.startsWith('Chief report\n') || current.startsWith('TASK-READ')
      ? [{ name: 'chief_read_report', args: { id: notifiedReport ?? reportId } }]
      : [{ name: 'chief_definitions', args: { kind: 'bots' } }, { name: 'chief_delegate', args }]
    const command = commands[count]
    const content = current.startsWith('Chief report\n') ? '已读取后续 Task 报告。' : current.startsWith('TASK-READ') ? '已按要求查看原报告。' : '委派调用已返回，未等待业务完成。'
    const delta = command ? { role: 'assistant', tool_calls: [{ index: 0, id: 'chief-task-' + requests.length, type: 'function',
      function: { name: command.name, arguments: JSON.stringify(command.args) } }] } : { role: 'assistant', content }
    const frame = (value: object, reason: string | null) => 'data: ' + JSON.stringify({ id: 'chief-task', object: 'chat.completion.chunk',
      created: 1, model: 'mechanical', choices: [{ index: 0, delta: value, finish_reason: reason }] }) + '\n\n'
    response.writeHead(200, { 'content-type': 'text/event-stream' })
    response.end(frame(delta, null) + frame({}, command ? 'tool_calls' : 'stop') + 'data: [DONE]\n\n')
  })
  const server = await startServer({ herdr: {} })
  try {
    page.on('request', request => pageRequests.push(request.method() + ' ' + request.url()))
    const directory = path.dirname(server.localConfigPath)
    const dock = path.join(directory, 'chief-task-dock')
    fs.mkdirSync(dock)
    const artifact = path.join(dock, 'result.txt')
    const metadata = path.join(server.cwd, 'meta-data')
    const bots = path.join(metadata, 'bots')
    fs.mkdirSync(bots, { recursive: true })
    const entrypoint = path.join(metadata, 'chief-task-suite.ts')
    fs.writeFileSync(entrypoint, "throw new Error('Controlled Herdr must not execute Suite extensions')\n")
    const suite = 'chief-task-' + harness
    writeSuite(server, { id: suite, name: 'Chief Task Suite', harness, extensions: [entrypoint] })
    fs.writeFileSync(path.join(directory, 'auth.json'), JSON.stringify({ fixture: { type: 'api_key', key: 'owned-chief-task' } }))
    fs.writeFileSync(path.join(directory, 'models.json'), JSON.stringify({ providers: { fixture: {
      baseUrl: provider.baseURL + '/v1', api: 'openai-completions', models: [{ id: 'mechanical' }],
    } } }))
    fs.appendFileSync(server.metadataFile, '\n[[models]]\nid = "native-model"\nlabel = "Native tracer"\nprovider_model = "fixture/mechanical"\nthinking = { pi-durable = ["off"] }\n')
    fs.appendFileSync(server.localConfigPath, '\nproject = ' + JSON.stringify(fileURLToPath(new URL('../../../../', import.meta.url))) +
      '\n[core.agent.pi-durable]\nauth_file = "auth.json"\n[core.agent.pi-durable.native_workflow]\nmodule = ' + JSON.stringify(module) + '\n')
    const sessionId = 'native-chief-task-' + harness
    const sessionFile = path.join(dock, 'session.jsonl')
    fs.writeFileSync(sessionFile, JSON.stringify({ type: 'session', version: 3, id: sessionId, cwd: dock }) + '\n')
    server.setHerdrBehavior({ native_session: harness === 'pi'
      ? { source: 'herdr:pi', agent: harness, kind: 'path', value: sessionFile }
      : { source: 'herdr:omp', agent: harness, kind: 'id', value: sessionId }, native_cwd: dock })
    await server.restart()
    const dockReply = await page.request.post(server.baseURL + '/api/docks', { data: { id: args.dockId, path: dock } })
    expect(dockReply.ok(), await dockReply.text()).toBe(true)
    const taskInput = { name: 'Delegated original Task', taskType: 'normal', harness, model: 'default', thinking: 'default',
      skill: 'code-review', prompt: 'TASK-BEFORE-APPROVAL', suite }
    const taskReply = await page.request.post(server.baseURL + '/api/tasks', { data: taskInput })
    expect(taskReply.ok(), await taskReply.text()).toBe(true)
    const leaf = (await taskReply.json()).tasks.find((task: { name: string }) => task.name === taskInput.name)
    fs.writeFileSync(path.join(bots, 'chief-task.json'), JSON.stringify({ id: args.botId, name: 'Direct Task Bot', visible: true,
      when: '', description: '', input_rule: '', output_rule: '', task_id: leaf.id }))
    const chiefReply = await page.request.post(server.baseURL + '/api/tasks', { data: {
      name: 'Direct Task chief', taskType: 'chief', harness: 'pi-durable', defaultDock: args.dockId,
      model: 'native-model', thinking: 'off', skill: null, prompt: '',
    } })
    expect(chiefReply.ok(), await chiefReply.text()).toBe(true)
    await page.goto(server.baseURL)
    await page.getByRole('button', { name: 'chief bot', exact: true }).click()
    const chiefTask = (await chiefReply.json()).tasks.find((item: { name: string }) => item.name === 'Direct Task chief')
    await selectAgentOption(page.getByTestId('task'), chiefTask.id)
    await selectAgentOption(page.getByTestId('agent-dock'), args.dockId)
    await expect(page.getByRole('button', { name: '派发并自动完成' })).toHaveCount(0)
    await page.getByTestId('agent-input').fill('TASK-DELEGATE-REFUSE')
    const launchResponse = page.waitForResponse(response => response.url() === server.baseURL + '/api/agents/console' && response.request().method() === 'POST')
    await page.getByTestId('agent-launch-submit').click()
    const launched = await launchResponse
    expect(launched.ok(), await launched.text()).toBe(true)
    const identity = await launched.json()
    const agentUrl = server.baseURL + '/api/agents/console/' + identity.agentId
    await expect(page.getByRole('heading', { name: '确认委派 · Direct Task Bot', exact: true })).toBeVisible()
    expect(server.herdrCalls().filter(call => call.kind === 'agent_start')).toEqual([])
    await page.getByRole('button', { name: '拒绝委派', exact: true }).click()
    await page.getByRole('button', { name: '确认拒绝', exact: true }).click()
    await expect(page.getByRole('dialog')).toBeHidden()
    await expect(page.getByText('已拒绝本次操作。', { exact: true })).toBeVisible()
    await expect.poll(async () => (await (await page.request.get(agentUrl)).json()).confirmations).toEqual([])
    expect(server.herdrCalls().filter(call => call.kind === 'agent_start')).toEqual([])
    await page.getByRole('textbox', { name: '消息', exact: true }).fill('TASK-DELEGATE-APPROVE')
    await page.getByRole('button', { name: '发送', exact: true }).click()
    const dialog = page.getByRole('dialog', { name: '确认委派 · Direct Task Bot' })
    const requirement = dialog.getByRole('textbox', { name: '本次要求' })
    await expect(requirement).toHaveValue(args.input)
    await expect(dialog.getByRole('radio', { name: '仅启动' })).toHaveCount(0)
    await requirement.fill('TASK-REVIEWED-INPUT')
    const outside = path.join(directory, 'outside-dock.txt')
    fs.writeFileSync(outside, 'Reference material')
    await dialog.getByRole('button', { name: '添加材料' }).click()
    await dialog.getByLabel('材料名称 1').fill('brief')
    await dialog.getByLabel('绝对路径 1').fill(outside)
    await dialog.getByLabel('交付名称 1').fill('edited-result')
    const pending = (await (await page.request.get(agentUrl)).json()).confirmations[0]
    expect(pending.delegation).toMatchObject({ kind: 'task', botId: args.botId, userInput: args.input })
    const edited = await page.request.put(server.baseURL + '/api/tasks/' + leaf.id, { data: { ...taskInput, prompt: 'TASK-LOADED-AT-EXECUTION' } })
    expect(edited.ok(), await edited.text()).toBe(true)
    const confirm = dialog.getByRole('button', { name: '确认发起', exact: true })
    const automatic = dialog.getByRole('button', { name: '派发并自动完成', exact: true })
    const policy = dialog.getByText(/交付时自动批准成果.*全部在线受管实例/)
    const viewport = page.viewportSize()
    if (autoComplete && viewport) await page.setViewportSize({ width: 390, height: 680 })
    await expect(policy).toBeInViewport()
    await expect(confirm).toBeInViewport()
    await expect(automatic).toBeInViewport()
    await page.screenshot({ path: info.outputPath('native-chief-task-approval.png'), fullPage: true })
    if (autoComplete && viewport) await page.setViewportSize(viewport)
    await automatic.click()
    await expect(dialog.getByText(/Task 已变化/)).toBeVisible()
    await expect(requirement).toHaveValue('TASK-REVIEWED-INPUT')
    expect(server.herdrCalls().filter(call => call.kind === 'agent_start')).toHaveLength(0)
    const commit = '**/api/workflow/launches/*/commit'
    if (autoComplete) await page.route(commit, async route => {
      expect((await route.fetch()).ok()).toBe(true)
      await route.abort('connectionreset')
    }, { times: 1 })
    const sent = page.waitForRequest(commit)
    if (autoComplete) await automatic.click()
    else await dialog.getByLabel('交付名称 1').press('Enter')
    const decision = await sent
    expect(decision.postDataJSON()).toMatchObject({ confirmationId: pending.confirmationId, approved: true,
      selection: { kind: 'task', taskId: leaf.id, userInput: 'TASK-REVIEWED-INPUT',
        fileInputs: [{ id: 'brief', path: outside }], outputRule: [{ id: 'edited-result' }] } })
    if (autoComplete) {
      expect(decision.postDataJSON().selection.autoComplete).toBe(true)
      const lookup = page.getByRole('button', { name: '核实委派结果' })
      await lookup.click()
      await expect(lookup).toHaveCount(0)
      expect(pageRequests.filter(request => request === 'POST ' + decision.url())).toHaveLength(1)
    } else expect(decision.postDataJSON().selection).not.toHaveProperty('autoComplete')
    const duplicate = await page.request.post(decision.url(), { data: decision.postDataJSON() })
    expect(duplicate.ok(), await duplicate.text()).toBe(true)
    await expect.poll(() => server.herdrCalls().filter(call => call.kind === 'agent_start').length).toBe(1)
    const historyUrl = server.baseURL + '/api/agents/console/history/' + identity.agentId
    await expect.poll(async () => {
      const history = await (await page.request.get(historyUrl)).json()
      return history.messages.filter((message: { role: string; text: string }) => message.role === 'assistant' && message.text === '委派调用已返回，未等待业务完成。').length
    }).toBe(2)
    expect(fs.existsSync(artifact)).toBe(false)
    expect((await (await page.request.get(agentUrl)).json()).workflow.calls).toEqual([])
    const tree = page.getByRole('region', { name: '会话树' })
    const delegation = tree.getByRole('listitem', { name: 'Task 委派 chief-task', exact: true })
    await expect(delegation).toBeVisible()
    await expect(delegation).toContainText('Task')
    await expect(delegation).toContainText('chief-task')
    await expect(delegation.getByRole('button')).toHaveCount(0)
    await expect(tree.getByText('Delegated original Task')).toHaveCount(0)
    await expect(page.getByRole('tablist', { name: 'Console Agents' }).getByRole('tab')).toHaveCount(1)
    const transcript = page.getByRole('region', { name: '对话阅读区' })
    await expect(transcript.getByText('委派调用已返回，未等待业务完成。', { exact: true })).toHaveCount(2)
    await delegation.click()
    await expect(tree.getByRole('button', { name: 'conversation', exact: true })).toHaveAttribute('aria-current', 'true')
    await expect(page.getByRole('region', { name: '执行详情' })).toHaveCount(0)
    await expect(transcript.getByText('委派调用已返回，未等待业务完成。', { exact: true })).toHaveCount(2)
    let workerId = ''
    await expect.poll(() => {
      try { workerId = fixtureAgentId(server, sessionId); return true } catch { return false }
    }).toBe(true)
    expect(pageRequests.filter(request => request.includes(workerId))).toEqual([])
    const session = historySnapshot(server).sessions.find(row => row.agent_id === workerId && row.session_id === sessionId)
    expect(session).toMatchObject({ harness, source_task_id: leaf.id })
    expect(JSON.parse(session!.launch_options as string)).toMatchObject({
      suite, trigger: { prompt: 'TASK-LOADED-AT-EXECUTION', skill: 'code-review' },
    })
    expect(server.herdrCalls().find(call => call.kind === 'agent_start')).toMatchObject({ agent_kind: harness, args: expect.arrayContaining([entrypoint]) })
    fs.writeFileSync(artifact, 'Controlled direct Task report\n')
    const body = { background: args.input, execution: 'Original Task at chief-task-dock', result: 'success', summary: 'TASK-REPORT-CONTENT',
      deliverables: [artifact], pendingDecisions: [], outputs: [{ id: 'edited-result', path: artifact }] }
    const worker = fixtureAgentConnection(server, { agentId: workerId })
    const context = await postAsAgent(server, '/api/chief/delivery/context', worker, {})
    expect(context.ok, await context.clone().text()).toBe(true)
    const policyAtDelivery = await context.json()
    expect(policyAtDelivery).toMatchObject({ executionId: expect.any(String), autoApproved: autoComplete,
      autoClose: autoComplete, approved: false, approvalSource: null, completed: false })
    const { executionId } = policyAtDelivery
    const approval = await postAsAgent(server, '/api/chief/delivery/approve', worker, { executionId, source })
    expect(approval.ok, await approval.clone().text()).toBe(true)
    expect(await approval.json()).toMatchObject({ executionId, approved: true, approvalSource: source })
    const oldRules = await postAsAgent(server, '/api/chief/delivery/report', worker, {
      executionId, body: { ...body, outputs: [{ id: 'result', path: artifact }] },
    })
    expect(oldRules.ok).toBe(false)
    expect((await oldRules.json()).code).toBe('undeclared-output')
    const closedTabs = () => server.herdrCalls().filter(call => call.kind === 'tab_close').map(call => call.target)
    expect(closedTabs()).toEqual([])
    const saved = await postAsAgent(server, '/api/chief/delivery/report', worker, { executionId, body })
    expect(saved.ok, await saved.clone().text()).toBe(true)
    const submitted = await saved.json()
    expect(submitted).toMatchObject({ saved: true, completed: true })
    const expectedClosed = autoComplete ? [server.herdrTabs()[0].tab_id] : []
    await expect.poll(closedTabs).toEqual(expectedClosed)
    reportId = submitted.report.id
    await expect(page.getByText('已读取后续 Task 报告。', { exact: true })).toBeVisible()
    const receiptResponse = await page.request.get(server.baseURL + '/api/chief/reports/' + reportId + '/receipt')
    expect(receiptResponse.ok(), await receiptResponse.text()).toBe(true)
    const receipt = await receiptResponse.json()
    expect(receipt.received).toBe(true)
    await page.getByRole('textbox', { name: '消息', exact: true }).fill('TASK-READ original report')
    await page.getByRole('button', { name: '发送', exact: true }).click()
    await expect(page.getByText('已按要求查看原报告。', { exact: true })).toBeVisible()
    expect(await (await page.request.get(server.baseURL + '/api/chief/reports/' + reportId + '/receipt')).json()).toEqual(receipt)
    const history = await (await page.request.get(historyUrl)).json()
    expect(history.messages.filter((message: { role: string; text: string }) => message.role === 'user' && message.text.startsWith('Chief report\n'))).toHaveLength(1)
    expect(JSON.stringify(requests)).toContain('TASK-REPORT-CONTENT')
    expect(JSON.stringify(requests)).toContain('TASK-REVIEWED-INPUT')
    expect(JSON.stringify(requests)).toContain('outside-dock.txt')
    expect(closedTabs()).toEqual(expectedClosed)
    expect(server.herdrCalls().filter(call => call.kind === 'agent_start')).toHaveLength(1)
    expect(pageRequests.filter(request => request.includes(workerId))).toEqual([])
    expect(pageRequests.filter(request => request.startsWith('POST ') && request.endsWith('/input'))).toEqual([
      'POST ' + server.baseURL + '/api/agents/console/' + identity.agentId + '/input',
      'POST ' + server.baseURL + '/api/agents/console/' + identity.agentId + '/input',
    ])
    expect(fs.existsSync(path.join(server.dataDirectory, 'pi-durable-native', 'workflow-ledger.json'))).toBe(false)
    await page.screenshot({ path: info.outputPath('native-chief-task-report.png'), fullPage: true })
    await info.attach('task-report-receipt', { body: JSON.stringify({ report: submitted.report, receipt, calls: server.herdrCalls() }, null, 2), contentType: 'application/json' })
    await page.getByRole('button', { name: '释放会话', exact: true }).click()
    await expect(page.getByText('尚无打开的 Console Agent。', { exact: true })).toBeVisible()
  } finally {
    await info.attach('provider-requests', { body: JSON.stringify(requests, null, 2), contentType: 'application/json' })
    await info.attach('backend-log', { body: server.diagnostics(), contentType: 'text/plain' })
    await server.cleanup()
    await provider.close()
  }
})
