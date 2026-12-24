import { execFile } from 'node:child_process'
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { promisify } from 'node:util'
import { expect, test, type Page, type TestInfo } from '@playwright/test'
import { startLoopbackHttpServer, startServer } from '../../support/support'
import { registerMapWorker } from './nativeMapWorker'
import { activate, expectDialogInsideViewport, scrollToDialogAction, selectAgentOption } from '../../support/ui'

type Observation = {
  pid: number
  calls: Record<string, { id: string; taskId: number; conversationId: number; checked: number;
    nodes: Record<string, { attemptId: string; collected: boolean }>; reports: { id: string; body: string }[] }>
  waiters: { callId: string; taskId: number; key: string; status: string }[]
}

const handoff = 'native nested Map delivers approved files back to the chief page'

test(handoff, async ({ page }, info) => runHandoff(page, info, 'desktop'))
test('native nested collect survives forced process exit and page Resume', async ({ page }, info) =>
  runHandoff(page, info, 'recovery'))

test.describe('390px touch', () => {
  test.use({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true })
  test(handoff, async ({ page }, info) => runHandoff(page, info, 'touch'))
})

// The provider chooses tools; actual CodingTools write the file in the owned dock.
async function runHandoff(page: Page, info: TestInfo, mode: 'desktop' | 'recovery' | 'touch') {
  const touch = mode === 'touch'
  const recovery = mode === 'recovery'
  const module = process.env.NATIVE_WORKFLOW_MODULE
  if (!module || !path.isAbsolute(module) || !fs.existsSync(module)) throw new Error('Set NATIVE_WORKFLOW_MODULE to the candidate bundle')
  let artifact = ''
  let managerTaskId = ''
  const captured: unknown[] = []
  const provider = await startLoopbackHttpServer(async (request, response) => {
    if (request.method !== 'POST' || request.url !== '/v1/chat/completions' || request.headers.authorization !== 'Bearer owned-native-handoff') {
      response.writeHead(400).end()
      return
    }
    const chunks: Buffer[] = []
    for await (const chunk of request) chunks.push(chunk)
    const body = JSON.parse(Buffer.concat(chunks).toString())
    captured.push(body)
    const messages = body.messages as { role: string; content: unknown; tool_calls?: unknown[] }[]
    const users = messages.filter(message => message.role === 'user').map(message => typeof message.content === 'string'
      ? message.content : (message.content as { text?: string }[]).map(part => part.text ?? '').join(''))
    const workText = users.find(text => text.startsWith('Workflow work input:'))
    const work = workText ? JSON.parse(workText.slice(workText.indexOf('\n') + 1)) : undefined
    const count = messages.reduce((count, message) => count + (message.tool_calls?.length ?? 0), 0)
    const outputs = [{ id: 'result', path: artifact }]
    let commands: { name: string; args: object }[]
    if (!work) commands = [{ name: 'chief_delegate', args: { botId: 'outer-map', dockId: 'native-handoff', input: 'Produce and return the nested result.', materials: [], managerTaskId, output_rule: [{ id: 'result' }] } }]
    else if (work.role === 'node') commands = [
      { name: 'write', args: { path: artifact, content: 'native nested workflow result\n' } },
      { name: 'report', args: { body: 'The file is written; awaiting manual approval.', can_complete: false, outputs } },
      { name: 'approve', args: {} },
      { name: 'report', args: { body: 'Approved result is ready.', can_complete: true, outputs } },
    ]
    else if (work.map === 'inner.json') commands = [
      { name: 'run', args: { action: 'dispatch', nodeId: 'worker' } },
      { name: 'collect', args: {} },
      { name: 'collect', args: {} },
      { name: 'run', args: { action: 'complete', nodeId: 'worker', reason: 'Accepted approved worker report.' } },
      { name: 'run', args: { action: 'finish' } },
      { name: 'approve', args: {} },
      { name: 'report', args: { body: 'Nested Map delivered the approved result.', can_complete: true } },
    ]
    else commands = [
      { name: 'run', args: { action: 'dispatch', nodeId: 'nested' } },
      { name: 'collect', args: {} },
      { name: 'run', args: { action: 'complete', nodeId: 'nested', reason: 'Accepted nested handoff.' } },
      { name: 'run', args: { action: 'finish' } },
    ]
    const resultReceived = users.some(text => text.startsWith('Workflow result:'))
    const command = resultReceived ? undefined : commands[count]
    const delta = command ? { role: 'assistant', tool_calls: [{ index: 0, id: 'step-' + captured.length, type: 'function',
      function: { name: command.name, arguments: JSON.stringify(command.args) } }] }
      : { role: 'assistant', content: resultReceived ? '已交付嵌套 Map 结果。文件：' + artifact : '本轮已回复，等待后续结果。' }
    const frame = (delta: object, finish_reason: string | null) => 'data: ' + JSON.stringify({ id: 'native-handoff', object: 'chat.completion.chunk',
      created: 1, model: 'mechanical', choices: [{ index: 0, delta, finish_reason }] }) + '\n\n'
    response.writeHead(200, { 'content-type': 'text/event-stream' })
    response.end(frame(delta, null) + frame({}, command ? 'tool_calls' : 'stop') + 'data: [DONE]\n\n')
  })
  const server = await startServer()
  const observationFile = path.join(path.dirname(server.localConfigPath), 'native-observations.jsonl')
  const observations = (): Observation[] => {
    if (!fs.existsSync(observationFile)) return []
    const text = fs.readFileSync(observationFile, 'utf8')
    return text.slice(0, text.lastIndexOf('\n') + 1).split('\n').filter(Boolean).map(line => JSON.parse(line))
  }
  try {
    const directory = path.dirname(server.localConfigPath)
    const nativeFixture = path.join(directory, 'native-leaf-fixture.mjs')
    // This existing recovery scenario keeps its SDK-native leaf; external launch is covered separately.
    fs.writeFileSync(nativeFixture, `
import { createNativeWorkflow as create } from ${JSON.stringify(pathToFileURL(module).href)};
export function createNativeWorkflow(sdk, context, options) {
  return create(sdk, context, { ...options, async loadMap(name) {
    const definition = await options.loadMap(name);
    if (name !== 'inner.json') return definition;
    const { target, ...worker } = definition.nodes.worker;
    return { ...definition, nodes: { ...definition.nodes, worker } };
  } });
}
`)
    let selectedModule = nativeFixture
    if (recovery) {
      selectedModule = path.join(directory, 'observed-workflow.mjs')
      fs.writeFileSync(selectedModule, `
import fs from 'node:fs';
import { createNativeWorkflow as create } from ${JSON.stringify(pathToFileURL(nativeFixture).href)};
export function createNativeWorkflow(sdk, context, options) {
  const workflow = create(sdk, context, options);
  return { ...workflow, async open(...args) {
    const harness = await workflow.open(...args);
    let dirty = false, reading = false, stopped = false;
    function schedule() {
      dirty = true;
      if (reading || stopped) return;
      reading = true;
      queueMicrotask(async () => {
        try {
          while (dirty && !stopped) {
            dirty = false;
            const snapshot = await workflow.snapshot();
            const waiters = await harness.commit(async tx => {
              const result = [];
              for (const call of Object.values(snapshot.calls)) {
                if (call.waiter) {
                  const task = await tx.task(call.waiter.taskId);
                  result.push({ callId: call.id, ...call.waiter, status: task?.state.status });
                }
              }
              return result;
            }, context);
            if (!stopped && !dirty) fs.appendFileSync(${JSON.stringify(observationFile)}, JSON.stringify({ pid: process.pid, calls: snapshot.calls, waiters }) + '\\n');
          }
        } catch (error) {
          if (!stopped) fs.appendFileSync(${JSON.stringify(observationFile)}, JSON.stringify({ error: String(error) }) + '\\n');
        } finally { reading = false; }
      });
    }
    harness.observeCommits({ advance({ changes }) { if (changes.length) schedule(); }, end() { stopped = true; } });
    schedule();
    return harness;
  } };
}
`)
    }
    const dock = path.join(directory, 'native-handoff')
    fs.mkdirSync(dock)
    artifact = path.join(dock, 'result.txt')
    fs.writeFileSync(path.join(directory, 'auth.json'), JSON.stringify({ fixture: { type: 'api_key', key: 'owned-native-handoff' } }))
    fs.writeFileSync(path.join(directory, 'models.json'), JSON.stringify({ providers: { fixture: {
      baseUrl: provider.baseURL + '/v1', api: 'openai-completions', models: [{ id: 'mechanical' }],
    } } }))
    const maps = path.join(server.cwd, 'meta-data/workflow-maps')
    const bots = path.join(server.cwd, 'meta-data/bots')
    fs.mkdirSync(maps, { recursive: true })
    fs.mkdirSync(bots, { recursive: true })
    fs.writeFileSync(path.join(bots, 'outer-map.json'), JSON.stringify({ id: 'outer-map', name: 'Outer Map', visible: true,
      when: '', description: '', input_rule: '', output_rule: '', map_file: 'outer.json' }))
    fs.writeFileSync(path.join(bots, 'inner.json'), JSON.stringify({
      id: 'inner', name: 'Inner Map', when: '', description: '', input_rule: '', output_rule: '', map_file: 'inner.json',
    }))
    fs.writeFileSync(path.join(maps, 'inner.json'), JSON.stringify({
      title: 'Inner', description: '', variables: [{ id: 'delivery' }], outputs: { result: 'delivery' }, nodes: { worker: {
        title: 'Native fixture leaf', bot_id: 'native-fixture', input_message: 'Write ' + artifact, dock: 'native-handoff',
        blocked_by: [], auto_approved: false, outputs: { result: 'delivery' },
      } },
    }))
    fs.appendFileSync(server.metadataFile, '\n[[models]]\nid = "native-model"\nlabel = "Native tracer"\nprovider_model = "fixture/mechanical"\nthinking = { pi-durable = ["off"] }\n')
    const project = fileURLToPath(new URL('../../../../', import.meta.url))
    fs.appendFileSync(server.localConfigPath, '\nproject = ' + JSON.stringify(project) + '\n[core.agent.pi-durable]\nauth_file = "auth.json"\n[core.agent.pi-durable.native_workflow]\nmodule = ' +
      JSON.stringify(selectedModule) + '\n')
    await server.restart()
    const registered = await page.request.post(server.baseURL + '/api/docks', { data: { id: 'native-handoff', path: dock } })
    expect(registered.ok(), await registered.text()).toBe(true)
    await registerMapWorker(page.request, server.baseURL, bots)
    const managerReply = await page.request.post(server.baseURL + '/api/tasks', { data: {
      name: 'Native handoff manager', taskType: 'manager', harness: 'pi-durable',
      model: 'native-model', thinking: 'off', skill: null, prompt: '',
    } })
    expect(managerReply.ok(), await managerReply.text()).toBe(true)
    managerTaskId = (await managerReply.json()).tasks.find((task: { name: string }) => task.name === 'Native handoff manager').id
    fs.writeFileSync(path.join(maps, 'outer.json'), JSON.stringify({
      title: 'Outer', description: '', variables: [{ id: 'delivery' }], outputs: { result: 'delivery' }, nodes: { nested: {
        title: 'Nested', bot_id: 'inner', manager_task_id: managerTaskId, input_message: '', dock: 'native-handoff', blocked_by: [],
        auto_approved: true, outputs: { result: 'delivery' },
      } },
    }))
    const task = await page.request.post(server.baseURL + '/api/tasks', { data: {
      name: 'Native handoff chief', taskType: 'chief', harness: 'pi-durable', defaultDock: 'native-handoff',
      model: 'native-model', thinking: 'off', skill: null, prompt: '',
    } })
    expect(task.ok(), await task.text()).toBe(true)
    await page.goto(server.baseURL)
    await activate(page.getByRole('button', { name: 'chief bot', exact: true }), touch)
    const dialog = page.getByTestId('agent-launch-dialog')
    const chiefTask = (await task.json()).tasks.find((item: { name: string }) => item.name === 'Native handoff chief')
    await selectAgentOption(dialog.getByTestId('task'), chiefTask.id, touch)
    await selectAgentOption(dialog.getByTestId('agent-dock'), 'native-handoff', touch)
    const input = dialog.getByTestId('agent-input')
    if (touch) await input.tap()
    await input.fill('Produce and return the nested result.')
    const submit = dialog.getByTestId('agent-launch-submit')
    if (touch) {
      await expectDialogInsideViewport(dialog)
      await scrollToDialogAction(dialog, submit)
    }
    const launchResponse = page.waitForResponse(response => response.url() === server.baseURL + '/api/agents/console' && response.request().method() === 'POST')
    await activate(submit, touch)
    const launch = await launchResponse
    expect(launch.ok(), await launch.text()).toBe(true)
    let identity = await launch.json()
    const agentUrl = server.baseURL + '/api/agents/console/' + identity.agentId
    const focusBodies: unknown[] = []
    page.on('request', request => {
      if (request.method() === 'POST' && request.url() === agentUrl + '/focus') focusBodies.push(request.postDataJSON())
    })
    async function approve(title: string | RegExp) {
      const dialog = page.getByRole('dialog', { name: title, exact: true })
      const button = dialog.getByRole('button', { name: typeof title === 'string' ? '批准本次操作' : '确认发起', exact: true })
      if (touch) {
        await expectDialogInsideViewport(dialog)
        await scrollToDialogAction(dialog, button)
      }
      await activate(button, touch)
    }
    await expect(page.getByRole('heading', { name: /^发起 Map/ })).toBeVisible()
    expect(fs.existsSync(artifact)).toBe(false)
    const delegation = page.waitForRequest(request => request.method() === 'POST' && request.url().endsWith('/commit'))
    await approve(/^发起 Map/)
    const delegationBody = (await delegation).postDataJSON()
    expect(delegationBody).toMatchObject({ runId: identity.runId, approved: true })
    await expect(page.getByRole('heading', { name: '批准节点成果', exact: true })).toBeVisible()
    expect(fs.readFileSync(artifact, 'utf8')).toBe('native nested workflow result\n')
    await expect(page.getByLabel('完整操作预览', { exact: true })).toContainText(artifact)
    await page.screenshot({ path: info.outputPath('native-node-approval.png'), fullPage: true })
    if (recovery) {
      await expect.poll(() => observations().findLast(record => record.pid === identity.pid)?.waiters
        .filter(waiter => waiter.status === 'sleeping').length).toBe(2)
      const before = observations().findLast(record => record.pid === identity.pid)!
      const pending = await (await page.request.get(agentUrl)).json()
      const requestsBeforeCrash = captured.length
      await page.screenshot({ path: info.outputPath('native-collect-before-crash.png'), fullPage: true })
      expect(Number.isSafeInteger(identity.pid) && identity.pid > 0).toBe(true)
      // Acquire the actual process handle before killing; an absent PID is not a successful fault injection.
      await promisify(execFile)('powershell.exe', ['-NoProfile', '-Command',
        "$ErrorActionPreference='Stop'; $p=[Diagnostics.Process]::GetProcessById(" + identity.pid +
        "); $null=$p.Handle; $p.Kill(); if (!$p.WaitForExit(5000)) { throw 'Native process did not exit' }; [Console]::WriteLine($p.ExitCode)"],
        { windowsHide: true, timeout: 8000 })
      await expect.poll(async () => (await (await page.request.get(agentUrl)).json()).status).toBe('failed')
      await page.screenshot({ path: info.outputPath('native-collect-process-failed.png'), fullPage: true })
      // Release only the failed registry entry, after the kernel has confirmed the crash.
      await expect(page.getByRole('heading', { name: '批准节点成果', exact: true })).toHaveCount(0)
      await page.getByRole('button', { name: '释放会话', exact: true }).click()
      await expect(page.getByText('尚无打开的 Console Agent。', { exact: true })).toBeVisible()
      await page.getByRole('tab', { name: '历史', exact: true }).click()
      const historyPanel = page.getByRole('region', { name: 'Console 历史' })
      await historyPanel.locator('summary').click()
      const resumedResponse = page.waitForResponse(response => response.url() === agentUrl + '/resume')
      await historyPanel.getByRole('button', { name: `Resume ${identity.name}`, exact: true }).click()
      const resumed = await resumedResponse
      expect(resumed.ok(), await resumed.text()).toBe(true)
      const restored = await resumed.json()
      expect(restored.agentId).toBe(identity.agentId)
      expect(restored.conversationId).toBe(identity.conversationId)
      expect(restored.runId).not.toBe(identity.runId)
      identity = restored
      await expect(page.getByRole('heading', { name: '批准节点成果', exact: true })).toBeVisible()
      await expect.poll(() => observations().findLast(record => record.pid === identity.pid)?.waiters
        .filter(waiter => waiter.status === 'sleeping').length).toBe(2)
      const after = observations().findLast(record => record.pid === identity.pid)!
      expect(after.waiters).toEqual(before.waiters)
      expect(after.calls).toEqual(before.calls)
      const resumedState = await (await page.request.get(agentUrl)).json()
      expect(resumedState.confirmations).toEqual(pending.confirmations)
      expect(captured).toHaveLength(requestsBeforeCrash)
      await page.screenshot({ path: info.outputPath('native-collect-after-resume.png'), fullPage: true })
      await info.attach('collect-crash-recovery', { body: JSON.stringify({ before, after, requestsBeforeCrash, restored }, null, 2), contentType: 'application/json' })
    }
    const answers: unknown[] = []
    let lostStatus: number | undefined
    await page.route(agentUrl + '/confirm', async route => {
      answers.push(route.request().postDataJSON())
      if (answers.length !== 1) return route.continue()
      const committed = await route.fetch()
      lostStatus = committed.status()
      await route.abort('connectionreset')
    })
    await approve('批准节点成果')
    const retry = page.getByRole('button', { name: '按原决定重试批准', exact: true })
    await expect(retry).toBeEnabled()
    expect(lostStatus).toBe(200)
    await page.reload()
    await activate(page.getByRole('tab', { name: 'console', exact: true }), touch)
    await activate(retry, touch)
    await expect(retry).toHaveCount(0)
    expect(answers).toHaveLength(2)
    expect(answers[0]).toMatchObject({ runId: identity.runId, approved: true })
    expect(answers[1]).toEqual(answers[0])
    await info.attach('approval-retry', { body: JSON.stringify({ lostStatus, answers }), contentType: 'application/json' })
    await expect(page.getByText('已交付嵌套 Map 结果。文件：' + artifact, { exact: true })).toBeVisible()
    const stateResponse = await page.request.get(agentUrl)
    expect(stateResponse.ok()).toBe(true)
    const state = await stateResponse.json()
    expect(state.confirmations).toEqual([])
    expect(state.workflow.calls).toHaveLength(2)
    for (const call of state.workflow.calls) {
      expect(call.status).toBe('finished')
      expect(call.outputs).toEqual([{ id: 'result', path: artifact }])
      expect(call.nodes[0]).toMatchObject({ status: 'completed', collected: true })
    }
    const outer = state.workflow.calls.find((call: { mapTitle: string }) => call.mapTitle === 'outer.json')
    const inner = state.workflow.calls.find((call: { mapTitle: string }) => call.mapTitle === 'inner.json')
    expect(inner.nodes[0].approved).toBe('manual')
    // The Manager must show the executed definition even after the editable Map changes.
    const innerPath = path.join(maps, 'inner.json')
    const editable = JSON.parse(fs.readFileSync(innerPath, 'utf8'))
    editable.nodes = { replacement: editable.nodes.worker }
    fs.writeFileSync(innerPath, JSON.stringify(editable))
    const tree = page.getByRole('region', { name: '会话树' })
    const root = tree.getByRole('button', { name: 'conversation', exact: true })
    const details = page.getByRole('region', { name: '执行详情' })
    const toggle = page.getByRole('button', { name: '会话树', exact: true })
    const drawer = page.getByRole('dialog', { name: '编排详情' })
    const back = drawer.getByRole('button', { name: '返回会话树' })
    const close = drawer.getByRole('button', { name: '关闭', exact: true })
    const outerManager = tree.getByRole('button', { name: 'Map manager Outer', exact: true })
    const innerManager = tree.getByRole('button', { name: 'Map manager Nested', exact: true })
    if (touch) {
      await expect(toggle).toHaveAttribute('aria-expanded', 'false')
      await toggle.tap()
      await expect(drawer).toBeVisible()
    }
    await expect(root).toHaveAttribute('aria-current', 'true')
    await expect(details).toHaveCount(0)
    const parentName = outerManager.getByText('Outer', { exact: true })
    await expect(parentName).toBeVisible()
    await expect(tree).not.toContainText('Native handoff manager')
    const nestedName = innerManager.getByText('Nested', { exact: true })
    await expect(nestedName).toBeVisible()
    expect((await nestedName.boundingBox())!.x).toBeGreaterThan((await parentName.boundingBox())!.x)
    await page.screenshot({ path: info.outputPath('07-chief-tree.png') })
    const inspect = page.getByRole('button', { name: '执行详情', exact: true })
    await activate(outerManager, touch)
    if (touch) {
      await expect(drawer).toBeHidden()
      await inspect.tap()
    }
    await expect(details.getByRole('heading', { name: 'Outer · 已结束' })).toBeVisible()
    await expect(details.getByLabel('节点 Nested nested 已交接', { exact: true })).toBeVisible()
    if (touch) {
      await expect(tree).toBeHidden()
      await close.tap()
      await expect(drawer).toBeHidden()
      await inspect.tap()
      await expect(details.getByRole('heading', { name: 'Outer · 已结束' })).toBeVisible()
      await back.tap()
      await expect(details).toBeHidden()
    }
    await expect(outerManager).toHaveAttribute('aria-current', 'true')
    await activate(innerManager, touch)
    if (touch) {
      await expect(drawer).toBeHidden()
      await inspect.tap()
    }
    await expect(details.getByRole('heading', { name: 'Inner · 已结束' })).toBeVisible()
    if (touch) await expect(drawer.getByRole('button', { name: '切换至半屏' })).toBeVisible()
    await activate(details.getByText('调用信息', { exact: true }), touch)
    await expect(details.getByRole('list', { name: '变量绑定' })).toContainText(`delivery：${artifact}`)
    await expect(details.getByRole('list', { name: '交付成果' })).toContainText(`result：${artifact}`)
    // The SDK-native leaf has no external target title. Its frozen ID survives the definition edit.
    await activate(details.getByLabel('节点 worker 已交接', { exact: true }), touch)
    const worker = details.getByRole('group', { name: '节点 worker 的详情' })
    await expect(worker).toContainText('人工批准')
    await expect(worker).toContainText('已收集')
    await expect(worker.getByText('Approved result is ready.', { exact: true })).toBeVisible()
    await page.screenshot({ path: info.outputPath('07-chief-inner.png'), fullPage: true })
    if (touch) await back.tap()
    await expect(innerManager).toHaveAttribute('aria-current', 'true')
    await activate(root, touch)
    if (touch) {
      await expect(drawer).toBeHidden()
      await expect(toggle).toHaveAttribute('aria-expanded', 'false')
      await toggle.tap()
    }
    await expect(root).toHaveAttribute('aria-current', 'true')
    await expect(details).toHaveCount(0)
    if (touch) await close.tap()
    await expect(page.getByText('已交付嵌套 Map 结果。文件：' + artifact, { exact: true })).toBeVisible()
    await page.screenshot({ path: info.outputPath('native-chief-result.png'), fullPage: true })
    const historyResponse = await page.request.get(server.baseURL + '/api/agents/console/history/' + identity.agentId)
    const history = await historyResponse.json()
    expect(history.messages.filter((message: { role: string; text: string }) => message.role === 'user' && message.text.startsWith('Workflow result:'))).toHaveLength(1)
    if (recovery) {
      await expect.poll(() => observations().findLast(record => record.pid === identity.pid)?.waiters.length).toBe(0)
      const final = observations().findLast(record => record.pid === identity.pid)!
      expect(Object.values(final.calls)).toHaveLength(2)
      for (const call of Object.values(final.calls)) {
        expect(call.checked).toBe(call.reports.length)
        expect(Object.values(call.nodes)).toHaveLength(1)
        expect(Object.values(call.nodes)[0].collected).toBe(true)
      }
      const reports = Object.values(final.calls).map(call => call.reports.map(report => report.body))
      expect(reports).toContainEqual(['The file is written; awaiting manual approval.', 'Approved result is ready.'])
      expect(reports).toContainEqual(['Nested Map delivered the approved result.'])
    }
    await info.attach('workflow-state', { body: JSON.stringify(state, null, 2), contentType: 'application/json' })
    await info.attach('artifact', { body: fs.readFileSync(artifact), contentType: 'text/plain' })
    const releasing = page.waitForResponse(response => response.url() === agentUrl + '/release' && response.request().method() === 'POST')
    await activate(page.getByRole('button', { name: '释放会话', exact: true }), touch)
    const release = await releasing
    expect(release.ok()).toBe(true)
    const { agentId, runId } = identity
    expect(release.request().postDataJSON()).toEqual({ runId })
    expect(await release.json()).toMatchObject({ agentId, runId, outcome: 'released' })
    await expect(page.getByText('尚无打开的 Console Agent。', { exact: true })).toBeVisible()
    expect(focusBodies).toEqual([
      { runId, conversationId: outer.conversationId },
      { runId, conversationId: inner.conversationId },
      { runId, conversationId: identity.conversationId },
    ])
    await info.attach('07-chief-requests', { body: JSON.stringify({
      agentId, delegationRunId: delegationBody.runId, focusBodies, releaseStatus: release.status(), releaseRunId: runId,
    }, null, 2), contentType: 'application/json' })
  } finally {
    await info.attach('provider-requests', { body: JSON.stringify(captured, null, 2), contentType: 'application/json' })
    await info.attach('backend-log', { body: server.diagnostics(), contentType: 'text/plain' })
    if (fs.existsSync(observationFile)) await info.attach('native-observations', { body: fs.readFileSync(observationFile), contentType: 'application/x-ndjson' })
    await server.cleanup()
    await provider.close()
  }
}
