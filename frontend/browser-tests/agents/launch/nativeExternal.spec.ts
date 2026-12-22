import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, test } from '@playwright/test'
import { fixtureAgentId, postWorkflowFixture, startLoopbackHttpServer, startServer, writeSuite } from '../../support/support'
import { selectAgentOption } from '../../support/ui'
import { historySnapshot } from '../../support/history'

// Native orchestration and HTTP are real. Herdr records the original Pi/OMP launch boundary;
// the authenticated fixture acts as the external node, not as a real model or Suite runtime.
for (const harness of ['pi', 'omp'] as const) test(`native nested Map retains ${harness} Task and Suite launch and consumes its result`, async ({ page }, info) => {
  const module = process.env.NATIVE_WORKFLOW_MODULE
  if (!module || !path.isAbsolute(module) || !fs.existsSync(module)) throw new Error('Set NATIVE_WORKFLOW_MODULE to the candidate bundle')
  let artifact = ''
  let managerTaskId = ''
  const requests: unknown[] = []
  const provider = await startLoopbackHttpServer(async (request, response) => {
    if (request.method !== 'POST' || request.url !== '/v1/chat/completions' || request.headers.authorization !== 'Bearer owned-native-external') {
      response.writeHead(400).end()
      return
    }
    const chunks: Buffer[] = []
    for await (const chunk of request) chunks.push(chunk)
    const body = JSON.parse(Buffer.concat(chunks).toString())
    requests.push(body)
    const messages = body.messages as { role: string; content: unknown; tool_calls?: unknown[] }[]
    const users = messages.filter(message => message.role === 'user').map(message => typeof message.content === 'string'
      ? message.content : (message.content as { text?: string }[]).map(part => part.text ?? '').join(''))
    const workText = users.find(text => text.startsWith('Workflow work input:'))
    const work = workText ? JSON.parse(workText.slice(workText.indexOf('\n') + 1)) : undefined
    const finished = users.some(text => text.startsWith('Workflow result:'))
    const count = messages.reduce((count, message) => count + (message.tool_calls?.length ?? 0), 0)
    const outputs = [{ id: 'result', path: artifact }]
    const commands = work?.map === 'external-child.json' ? [
      { name: 'run', args: { action: 'dispatch', nodeId: 'worker' } },
      { name: 'collect', args: {} },
      { name: 'run', args: { action: 'complete', nodeId: 'worker', reason: 'Accepted the original host result.' } },
      { name: 'run', args: { action: 'finish', outputs } },
      { name: 'approve', args: {} },
      { name: 'report', args: { body: 'Native child Map delivered the external result.', can_complete: true } },
    ] : work ? [
      { name: 'run', args: { action: 'dispatch', nodeId: 'nested' } },
      { name: 'collect', args: {} },
      { name: 'run', args: { action: 'complete', nodeId: 'nested', reason: 'Accepted the native nested handoff.' } },
      { name: 'run', args: { action: 'finish', outputs } },
    ] : [{ name: 'chief_delegate', args: { botId: 'external-root', zoneId: 'external-zone', input: 'Deliver the external node result.', materials: [], managerTaskId, output_rule: [{ id: 'result' }] } }]
    const command = finished ? undefined : commands[count]
    const delta = command ? { role: 'assistant', tool_calls: [{ index: 0, id: 'external-' + requests.length, type: 'function',
      function: { name: command.name, arguments: JSON.stringify(command.args) } }] }
      : { role: 'assistant', content: finished ? '外部节点已交付：' + artifact : 'Waiting for the external handoff.' }
    const frame = (value: object, finish_reason: string | null) => 'data: ' + JSON.stringify({ id: 'native-external', object: 'chat.completion.chunk',
      created: 1, model: 'mechanical', choices: [{ index: 0, delta: value, finish_reason }] }) + '\n\n'
    response.writeHead(200, { 'content-type': 'text/event-stream' })
    response.end(frame(delta, null) + frame({}, command ? 'tool_calls' : 'stop') + 'data: [DONE]\n\n')
  })
  const server = await startServer({ herdr: {} })
  try {
    const directory = path.dirname(server.localConfigPath)
    const zone = path.join(directory, 'external-zone')
    fs.mkdirSync(zone)
    artifact = path.join(zone, 'result.txt')
    const definitions = path.join(server.cwd, 'meta-data')
    const maps = path.join(definitions, 'workflow-maps')
    const bots = path.join(definitions, 'bots')
    fs.mkdirSync(maps, { recursive: true })
    fs.mkdirSync(bots, { recursive: true })
    fs.writeFileSync(path.join(bots, 'external-root.json'), JSON.stringify({ id: 'external-root', name: 'External root Map', visible: true,
      when: '', description: '', input_rule: '', output_rule: '', map_file: 'external.json' }))
    const entrypoint = path.join(definitions, 'selected-suite.ts')
    fs.writeFileSync(entrypoint, "throw new Error('Controlled Herdr must not execute Suite extensions')\n")
    writeSuite(server, { id: 'selected-' + harness, name: 'Selected external Suite', harness, extensions: [entrypoint] })
    fs.writeFileSync(path.join(directory, 'auth.json'), JSON.stringify({ fixture: { type: 'api_key', key: 'owned-native-external' } }))
    fs.writeFileSync(path.join(directory, 'models.json'), JSON.stringify({ providers: { fixture: {
      baseUrl: provider.baseURL + '/v1', api: 'openai-completions', models: [{ id: 'mechanical' }],
    } } }))
    fs.appendFileSync(server.metadataFile, '\n[[models]]\nid = "native-model"\nlabel = "Native tracer"\nprovider_model = "fixture/mechanical"\nthinking = { pi-durable = ["off"] }\n')
    const project = fileURLToPath(new URL('../../../../', import.meta.url))
    fs.appendFileSync(server.localConfigPath, '\nproject = ' + JSON.stringify(project) + '\n[core.agent.pi-durable]\nauth_file = "auth.json"\n[core.agent.pi-durable.native_workflow]\nmodule = ' + JSON.stringify(module) + '\n')
    const sessionId = 'native-' + harness + '-leaf'
    const sessionFile = path.join(zone, 'session.jsonl')
    fs.writeFileSync(sessionFile, JSON.stringify({ type: 'session', version: 3, id: sessionId, cwd: zone }) + '\n')
    server.setHerdrBehavior({ native_session: harness === 'pi'
      ? { source: 'herdr:pi', agent: harness, kind: 'path', value: sessionFile }
      : { source: 'herdr:omp', agent: harness, kind: 'id', value: sessionId }, native_cwd: zone })
    await server.restart()
    const registered = await page.request.post(server.baseURL + '/api/zones', { data: { id: 'external-zone', path: zone } })
    expect(registered.ok(), await registered.text()).toBe(true)
    const leafReply = await page.request.post(server.baseURL + '/api/tasks', { data: {
      name: 'Original leaf', taskType: 'normal', harness, model: 'default', thinking: 'default',
      skill: 'code-review', prompt: 'PRESERVED-TASK-PROMPT', suite: 'selected-' + harness,
    } })
    expect(leafReply.ok(), await leafReply.text()).toBe(true)
    const leaf = (await leafReply.json()).tasks.find((task: { name: string }) => task.name === 'Original leaf')
    fs.writeFileSync(path.join(bots, 'external.json'), JSON.stringify({ id: 'external', name: 'External node', when: '', description: '',
      input_rule: '', output_rule: '', task_id: leaf.id }))
    fs.writeFileSync(path.join(bots, 'external-map.json'), JSON.stringify({ id: 'external-map', name: 'Native child Map', when: '', description: '',
      input_rule: '', output_rule: '', map_file: 'external-child.json' }))
    fs.writeFileSync(path.join(maps, 'external-child.json'), JSON.stringify({ title: 'External child', description: '', map_output_rule: { files: [{ id: 'result' }] },
      nodes: { worker: { title: 'Original leaf', bot_id: 'external', input: 'EXTERNAL-WORK-INPUT', zone: 'external-zone',
        blocked_by: [], auto_approved: true, output_rule: [{ id: 'result' }] } } }))
    const managerReply = await page.request.post(server.baseURL + '/api/tasks', { data: {
      name: 'Native external manager', taskType: 'manager', harness: 'pi-durable',
      model: 'native-model', thinking: 'off', skill: null, prompt: '',
    } })
    expect(managerReply.ok(), await managerReply.text()).toBe(true)
    managerTaskId = (await managerReply.json()).tasks.find((task: { name: string }) => task.name === 'Native external manager').id
    fs.writeFileSync(path.join(maps, 'external.json'), JSON.stringify({ title: 'External root', description: '', map_output_rule: { files: [{ id: 'result' }] },
      nodes: { nested: { title: 'Native child Map', bot_id: 'external-map', manager_task_id: managerTaskId, input: '', zone: 'external-zone',
        blocked_by: [], auto_approved: true, output_rule: [{ id: 'result' }] } } }))
    const chiefReply = await page.request.post(server.baseURL + '/api/tasks', { data: {
      name: 'Native external chief', taskType: 'chief', harness: 'pi-durable', defaultZone: 'external-zone',
      model: 'native-model', thinking: 'off', skill: null, prompt: '',
    } })
    expect(chiefReply.ok(), await chiefReply.text()).toBe(true)
    await page.goto(server.baseURL)
    await page.getByRole('button', { name: 'chief bot', exact: true }).click()
    const chiefTask = (await chiefReply.json()).tasks.find((item: { name: string }) => item.name === 'Native external chief')
    await selectAgentOption(page.getByTestId('task'), chiefTask.id)
    await selectAgentOption(page.getByTestId('agent-zone'), 'external-zone')
    await page.getByTestId('agent-input').fill('Run external.json and return its result.')
    const launchResponse = page.waitForResponse(response => response.url() === server.baseURL + '/api/agents/orchestrate' && response.request().method() === 'POST')
    await page.getByTestId('agent-launch-submit').click()
    const launched = await launchResponse
    expect(launched.ok(), await launched.text()).toBe(true)
    const identity = await launched.json()
    await page.getByRole('button', { name: '批准本次操作', exact: true }).click()
    await expect.poll(() => server.herdrCalls().filter(call => call.kind === 'agent_start').length).toBe(1)
    expect(server.herdrCalls().find(call => call.kind === 'agent_start')).toMatchObject({ agent_kind: harness, args: expect.arrayContaining([entrypoint]) })
    let nodeAgentId = ''
    await expect.poll(() => {
      try { nodeAgentId = fixtureAgentId(server, sessionId); return true } catch { return false }
    }).toBe(true)
    let context: { runId: string; nodeId: string; executionId: string }
    await expect.poll(async () => {
      const response = await postWorkflowFixture(server, '/api/workflow/node/context', { agentId: nodeAgentId })
      if (!response.ok) return response.status
      context = await response.json()
      return 200
    }).toBe(200)
    expect(context!.nodeId).toBe('worker')
    const approval = await postWorkflowFixture(server, '/api/workflow/node/approve', { agentId: nodeAgentId, executionId: context!.executionId, source: 'auto' })
    expect(approval.ok, await approval.text()).toBe(true)
    fs.writeFileSync(artifact, 'External ' + harness + ' fixture result\n')
    const report = await postWorkflowFixture(server, '/api/workflow/node/report', { agentId: nodeAgentId, body: 'External result is ready.',
      canComplete: true, outputs: [{ id: 'result', path: artifact }] })
    expect(report.ok, await report.text()).toBe(true)
    await expect(page.getByText('外部节点已交付：' + artifact, { exact: true })).toBeVisible()
    const state = await (await page.request.get(server.baseURL + '/api/agents/orchestrate/' + identity.agentId)).json()
    expect(state.workflow.calls).toEqual([
      expect.objectContaining({ mapTitle: 'external.json', status: 'finished', outputs: [{ id: 'result', path: artifact }],
        nodes: [expect.objectContaining({ nodeId: 'nested', approved: 'auto', collected: true, status: 'completed' })] }),
      expect.objectContaining({ mapTitle: 'external-child.json', status: 'finished', outputs: [{ id: 'result', path: artifact }],
        nodes: [expect.objectContaining({ nodeId: 'worker', approved: 'auto', collected: true, status: 'completed' })] }),
    ])
    const session = historySnapshot(server).sessions.find(row => row.agent_id === nodeAgentId)
    expect(session).toMatchObject({ harness, source_task_id: leaf.id })
    expect(JSON.parse(session!.launch_options as string)).toMatchObject({
      suite: 'selected-' + harness, trigger: { prompt: 'PRESERVED-TASK-PROMPT', skill: 'code-review' },
    })
    expect(fs.existsSync(path.join(server.dataDirectory, 'pi-durable-native', 'workflow-ledger.json'))).toBe(false)
    await page.screenshot({ path: info.outputPath('native-' + harness + '-result.png'), fullPage: true })
    await info.attach('external-launch-and-workflow', { body: JSON.stringify({ calls: server.herdrCalls(), workflow: state.workflow }, null, 2), contentType: 'application/json' })
    await page.getByRole('button', { name: '释放会话', exact: true }).click()
    await expect(page.getByText('尚无打开的 Orchestrate Agent。', { exact: true })).toBeVisible()
  } finally {
    await info.attach('provider-requests', { body: JSON.stringify(requests), contentType: 'application/json' })
    await info.attach('backend-log', { body: server.diagnostics(), contentType: 'text/plain' })
    await server.cleanup()
    await provider.close()
  }
})
