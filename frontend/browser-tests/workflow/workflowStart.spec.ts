import fs from 'node:fs'
import path from 'node:path'
import { test, expect } from '@playwright/test'
import { configureScheduler, fixtureChatConnection, fixtureChatId, postWorkflowFixture, startServer, type E2EServer } from '../support/support'
import { expectNoHorizontalOverflow } from '../support/ui'
let server: E2EServer | null = null
test.afterEach(async () => { await server?.cleanup(); server = null })
// S1 actual delivered page, S2 HTTP, S3 controlled external recorder, S4 files.
// P12/P68 violation: refresh replays POST/start. Observe 750ms after each
// refresh/reentry and retain external calls; no infinite absence claim.
async function fixture() {
  server = await startServer({ separateCwd: true, herdr: { behavior: { native_session: { source: 'herdr:omp', agent: 'omp', kind: 'id', value: 'browser-manager-04' } } } })
  const zonePath = path.join(path.dirname(server.configPath), 'bot-playground')
  fs.mkdirSync(zonePath)
  let response = await fetch(`${server.baseURL}/api/zones`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ id: 'test/zone', path: zonePath }) })
  expect(response.status).toBe(200)
  const zone = (await response.json()).zones[0].id
  const ids: Record<string, string> = {}
  for (const role of ['manager', 'normal']) {
    response = await fetch(`${server.baseURL}/api/tasks`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ name: role, taskType: role, agent: 'omp', chatName: '{chat.no}', model: 'default', thinking: 'default', skill: null, prompt: 'FIXED ROLE' }) })
    expect(response.status).toBe(200)
    ids[role] = (await response.json()).tasks.find((task: { name: string }) => task.name === role).id
  }
  const maps = path.join(server.cwd, 'meta-data/workflow-maps'), bots = path.join(server.cwd, 'meta-data/bots')
  fs.mkdirSync(maps, { recursive: true }); fs.mkdirSync(bots, { recursive: true })
  fs.writeFileSync(path.join(maps, 'launch.json'), JSON.stringify({ title: '启动图', description: '', nodes: { A: { title: 'A', bot_id: 'worker', input: 'NODE ONLY', zone, blocked_by: [] } } }))
  fs.writeFileSync(path.join(bots, 'worker.json'), JSON.stringify({ id: 'worker', name: '', when: '', description: '', input_rule: '', output_rule: '', task_id: ids.normal }))
  return { server, zone, ids }
}

// S1/S2, nesting P08/P09/P11: edit the actual declaration form, then change
// business text independently of two real material paths. A Map rewrite on
// rebinding, swallowed required-input error, or text-based discovery is visible
// in persisted HTTP readback and the external recorder, without internal mocks.
test('nesting P08 P09 P11 root named inputs are edited, rejected and rebound through the delivered page', async ({ page }, info) => {
  const { server, zone, ids } = await fixture()
  const first = path.join(path.dirname(server.configPath), 'first brief.txt')
  const second = path.join(path.dirname(server.configPath), 'second brief.txt')
  fs.writeFileSync(first, 'FIRST-MATERIAL-713'); fs.writeFileSync(second, 'SECOND-MATERIAL-284')
  const openMap = async () => {
    await page.goto(`${server.baseURL}?layout=expanded`)
    await page.getByRole('tab', { name: 'scheduler', exact: true }).click()
    await page.getByRole('button', { name: '启动图', exact: true }).click()
  }
  await openMap()
  await page.getByRole('button', { name: '编辑 Map 公开规则', exact: true }).click()
  await page.getByRole('checkbox', { name: '声明 Map 输入规则', exact: true }).check()
  const declarations = [{ id: 'brief', required: true }, { id: 'appendix', required: false }]
  await page.getByRole('textbox', { name: 'Map 文件输入声明 JSON', exact: true }).fill(JSON.stringify(declarations))
  await page.getByRole('button', { name: '保存公开规则', exact: true }).click()
  await expect(page.getByRole('form', { name: 'Map 公开规则', exact: true })).toHaveCount(0)
  await page.reload()
  await openMap()
  await page.getByRole('button', { name: '编辑 Map 公开规则', exact: true }).click()
  await expect(page.getByRole('textbox', { name: 'Map 文件输入声明 JSON', exact: true })).toHaveValue(JSON.stringify(declarations, null, 2))
  await page.getByRole('textbox', { name: 'Map 文件输入声明 JSON', exact: true }).fill(JSON.stringify([{ id: 'brief', required: true }, { id: 'brief', required: false }]))
  await page.getByRole('button', { name: '保存公开规则', exact: true }).click()
  await expect(page.getByRole('form', { name: 'Map 公开规则', exact: true }).getByRole('alert')).toContainText('brief')
  const readMap = async () => (await (await page.request.get(`${server.baseURL}/api/scheduler/maps/launch.json`)).json())
  expect((await readMap()).map_input_rule.files).toEqual(declarations)
  await page.getByRole('button', { name: '放弃公开规则编辑', exact: true }).click()
  const definition = await readMap()
  const runIds: string[] = []
  for (const [index, material] of [null, first, second].entries()) {
    await page.getByRole('button', { name: '开始', exact: true }).click()
    await page.getByRole('combobox', { name: '管理者 Task' }).selectOption(ids.manager)
    await page.getByRole('combobox', { name: '管理者 zone' }).selectOption(zone)
    const business = `BUSINESS-${index}: brief ${first} must not discover any file`
    await page.getByRole('textbox', { name: '本次要求', exact: true }).fill(business)
    if (material !== null) await page.getByRole('textbox', { name: '文件输入 brief（必需）', exact: true }).fill(material)
    await page.getByRole('button', { name: '校验启动配置', exact: true }).click()
    await expect(page.getByRole('form', { name: '发起 Run', exact: true }).getByRole('status')).toContainText('配置校验通过')
    if (index === 0) expect(server.herdrCalls()).toEqual([])
    server.setHerdrBehavior({ native_session: { source: 'herdr:omp', agent: 'omp', kind: 'id', value: `browser-named-${index}` } })
    await page.getByRole('button', { name: '发起流程', exact: true }).click()
    await expect(page.getByRole('heading', { name: 'Run 详情', exact: true })).toBeVisible()
    const id = page.url().split('#workflow/')[1]; runIds.push(id)
    const detail = await (await page.request.get(`${server.baseURL}/api/workflow/runs/${id}`)).json()
    expect(detail.run.mapInput).toEqual({ runInput: business, files: material === null ? [] : [{ id: 'brief', path: material }] })
    expect(detail.run.inputsReady).toBe(false)
    await page.locator('.workflow-run-background > summary').click()
    await expect(page.getByRole('region', { name: 'Run 文件输入', exact: true })).toContainText(material ?? '未保存文件输入绑定')
    expect(await readMap()).toEqual(definition)
    if (index < 2) await openMap()
  }
  expect(new Set(runIds).size).toBe(3)
  const beforeRestart = await Promise.all(runIds.map(async id => (await (await page.request.get(`${server.baseURL}/api/workflow/runs/${id}`)).json()).run))
  await server.restart()
  const afterRestart = await Promise.all(runIds.map(async id => (await (await page.request.get(`${server.baseURL}/api/workflow/runs/${id}`)).json()).run))
  expect(afterRestart).toEqual(beforeRestart)
  await page.goto(`${server.baseURL}/#workflow/${runIds[1]}`)
  await page.locator('.workflow-run-background > summary').click()
  await expect(page.getByRole('region', { name: 'Run 文件输入', exact: true })).toContainText(first)
  expect(server.herdrCalls().filter(call => call.kind === 'agent_start')).toHaveLength(3)
  await page.getByRole('region', { name: 'Run 文件输入', exact: true }).scrollIntoViewIfNeeded()
  await page.screenshot({ path: info.outputPath('named-root-inputs.png') })
})

test('GitHub launch writes the clone request and preserves 本次要求 as Run background', async ({ page }, info) => {
  const { server, zone, ids } = await fixture()
  const mapDirectory = path.join(server.cwd, 'meta-data/workflow-maps')
  const definition = JSON.parse(fs.readFileSync(path.join(mapDirectory, 'launch.json'), 'utf8'))
  definition.title = 'GitHub 仓库拉取与探索'
  definition.map_input_rule = { files: [{ id: 'clone_request', required: true }] }
  definition.nodes.A.output_rule = [{ id: 'registered_zone' }]
  definition.nodes.B = {
    title: '探索仓库', bot_id: 'worker', input: '', blocked_by: ['A'],
    input_rule: [{ id: 'registered-repo', type: 'node', source_node_ref: 'A', node_output_ref: 'registered_zone' }],
    zone: { type: 'dynamic', input_id: 'registered-repo' },
  }
  fs.writeFileSync(path.join(mapDirectory, 'github-repository-exploration.json'), JSON.stringify(definition))
  const zonePath = path.join(path.dirname(server.configPath), 'bot-playground')
  const materials = path.join(zonePath, '.manager-zone')
  const parentDirectory = path.dirname(server.configPath)
  const githubUrl = 'git@github.com:example/source.git'
  const direction = '  梳理 CLI 入口\n\n只读检查配置。  '

  await page.goto(`${server.baseURL}?layout=expanded`)
  await page.getByRole('tab', { name: 'scheduler', exact: true }).click()
  await page.getByRole('button', { name: definition.title, exact: true }).click()
  await page.getByRole('button', { name: '开始', exact: true }).click()
  const form = page.getByRole('form', { name: '发起 Run', exact: true })
  const link = form.getByRole('textbox', { name: 'GitHub 仓库链接' })
  const parent = form.getByRole('textbox', { name: '克隆父目录' })
  const requirements = form.getByRole('textbox', { name: '本次要求' })
  await expect(link).toHaveAttribute('placeholder', /https:\/\/github\.com/)
  await expect(parent).toHaveAttribute('placeholder', /服务器已有目录/)
  await expect(requirements).toHaveAttribute('placeholder', /支持 Markdown/)
  await expect(form.locator('textarea')).toHaveCount(1)
  await expect(form.getByRole('group', { name: 'Run 文件输入绑定' })).toHaveCount(0)
  await form.getByRole('combobox', { name: '管理者 Task' }).selectOption(ids.manager)
  await form.getByRole('combobox', { name: '管理者 zone' }).selectOption(zone)
  const preflight = form.getByRole('button', { name: '校验启动配置' })
  const submit = form.getByRole('button', { name: '发起流程' })

  const launchRequests: string[] = []
  page.on('request', request => {
    if (request.method() === 'POST' && /\/github-repository-exploration\.json\/(preflight|runs)$/.test(request.url())) launchRequests.push(request.url())
  })
  await expect(link).toHaveAttribute('required', '')
  await expect(parent).toHaveAttribute('required', '')
  await preflight.click()
  await expect(form.getByRole('alert')).toContainText('请填写 GitHub 仓库链接。')
  await expect(link).toBeFocused()
  await parent.fill(parentDirectory)
  await submit.click()
  await expect(form.getByRole('alert')).toContainText('请填写 GitHub 仓库链接。')
  await expect(link).toBeFocused()
  await link.fill(githubUrl)
  await parent.fill('   ')
  await submit.click()
  await expect(form.getByRole('alert')).toContainText('请填写克隆父目录。')
  await expect(parent).toBeFocused()
  expect(launchRequests).toEqual([])
  expect(server.herdrCalls()).toEqual([])
  expect(fs.existsSync(materials)).toBe(false)
  await form.screenshot({ path: info.outputPath('github-launch-required.png') })
  await parent.fill(parentDirectory)
  await requirements.fill(direction)
  await preflight.click()
  await expect(form.getByRole('status')).toContainText('配置校验通过')
  expect(fs.existsSync(materials)).toBe(false)
  await form.screenshot({ path: info.outputPath('github-launch-fields.png') })
  await page.setViewportSize({ width: 390, height: 844 })
  await expectNoHorizontalOverflow(page)
  await form.screenshot({ path: info.outputPath('github-launch-fields-phone.png') })

  fs.writeFileSync(materials, 'occupied')
  await submit.click()
  await expect(page.getByRole('alert', { name: '管理者启动错误', exact: true })).toContainText('未发起管理者 Chat')
  const failedId = page.url().split('#workflow/')[1]
  const failed = await (await page.request.get(`${server.baseURL}/api/workflow/runs/${failedId}`)).json()
  expect(failed.kind).toBe('execution')
  expect(failed.startupError.stage).toBe('materials')
  expect((await page.request.post(`${server.baseURL}/api/workflow/runs/${failedId}/start`)).status()).toBe(409)
  expect(server.herdrCalls()).toEqual([])
  expect(fs.readFileSync(materials, 'utf8')).toBe('occupied')
  fs.unlinkSync(materials)
  await page.goto(`${server.baseURL}?layout=expanded`)
  await page.getByRole('tab', { name: 'scheduler', exact: true }).click()
  await page.getByRole('button', { name: definition.title, exact: true }).click()
  await page.getByRole('button', { name: '开始', exact: true }).click()
  await form.getByRole('combobox', { name: '管理者 Task' }).selectOption(ids.manager)
  await form.getByRole('combobox', { name: '管理者 zone' }).selectOption(zone)
  await link.fill(githubUrl)
  await parent.fill(parentDirectory)
  await requirements.fill(direction)
  await submit.click()
  await expect(page.getByRole('heading', { name: 'Run 详情', exact: true })).toBeVisible()
  const id = page.url().split('#workflow/')[1]
  const { run } = await (await page.request.get(`${server.baseURL}/api/workflow/runs/${id}`)).json()
  const directory = path.join(materials, '.workflow', id)
  const clonePath = path.join(directory, 'clone_request.json')
  expect(run.mapInput.files).toEqual([{ id: 'clone_request', path: clonePath }])
  expect(run.mapInput.runInput).toBe(direction)
  await page.getByText('运行背景 · 本次要求与管理者', { exact: true }).click()
  await expect(page.getByTestId('run-user-input')).toHaveJSProperty('textContent', direction)
  expect(run.inputsReady).toBe(false)
  expect(JSON.parse(fs.readFileSync(clonePath, 'utf8'))).toEqual({ github_url: githubUrl, parent_directory: parentDirectory })
  expect(fs.readdirSync(directory)).toEqual(['clone_request.json'])
  expect(server.herdrCalls().filter(call => call.kind === 'agent_start')).toHaveLength(1)
  await page.getByRole('combobox', { name: '选择节点' }).selectOption('B')
  const execution = page.getByRole('region', { name: '当前执行事实', exact: true })
  await expect(execution).toContainText('动态 zone 尚未解析；派发时读取节点输入 registered-repo 的 zone_id。')
  await expect(execution).not.toContainText(zonePath)
  await execution.screenshot({ path: info.outputPath('workflow-input-driven-zone-pending-phone.png') })
  const frozen = page.getByLabel('冻结节点定义', { exact: true })
  await frozen.getByText('冻结节点定义', { exact: true }).click()
  await expect(frozen).toContainText('dynamic · 来自节点输入 registered-repo')
  await frozen.screenshot({ path: info.outputPath('workflow-input-driven-zone-phone.png') })
})

// Approved seams: delivered page + HTTP, process restart, external Herdr recorder
// and the three real record files. P28.04/P49.01/P68.08 source: ticket 16.
// Plausible violation: startup scans saved identities and re-enables management
// or lets a pending report bypass the process-local ownership restriction.
// Keep report/collect and every mutation real; only the external host is controlled.
test('P28.04 P49.01 P68.08 real restart preserves facts but rejects old Run tools @time-contract', async ({ page }, info) => {
  const { server, zone, ids } = await fixture()
  const mapPath = path.join(server.cwd, 'meta-data/workflow-maps/launch.json')
  const map = JSON.parse(fs.readFileSync(mapPath, 'utf8'))
  map.nodes.B = { ...map.nodes.A, title: 'B' }
  map.nodes.C = { ...map.nodes.A, title: 'C' }
  fs.writeFileSync(mapPath, JSON.stringify(map))
  const post = (route: string, data: object) => postWorkflowFixture(server, route, data)
  const started = await post('/api/scheduler/maps/launch.json/runs', { managerTaskId: ids.manager, zone, userInput: '保存原始现场' })
  expect(started.status).toBe(201)
  const { id } = await started.json()
  const managerChatId = fixtureChatId(server, 'browser-manager-04')
  expect((await post('/api/workflow/manager/prepare_inputs', { chatId: managerChatId, fileInputs: [], confirmed: true, reason: 'Reviewed restart fixture inputs' })).status).toBe(200)
  for (const nodeId of ['A', 'B']) {
    server.setHerdrBehavior({ native_session: { source: 'herdr:omp', agent: 'omp', kind: 'id', value: `restart-node-${nodeId}` } })
    const response = await post('/api/workflow/manager/dispatch', { chatId: managerChatId, nodes: [nodeId] })
    expect(response.status).toBe(200)
    expect((await response.json()).results[0].status).toBe('running')
  }
  const reported = await post('/api/workflow/node/report', { chatId: fixtureChatId(server, 'restart-node-A'), body: '重启前报告：结果地址与限制仍需管理者核实', canComplete: false })
  expect(reported.status).toBe(200)
  const failed = await post('/api/workflow/manager/fail', { chatId: managerChatId, nodeId: 'B', reason: '已核实的节点执行故障' })
  expect(failed.status).toBe(200)
  const before = await (await page.request.get(`${server.baseURL}/api/workflow/runs/${id}`)).json()
  expect(before.managed).toBe(true)
  expect(before.run.status).toBe('running')
  expect(before.run.nodes.A.status).toBe('running')
  expect(before.run.nodes.B.status).toBe('failed')
  expect(before.run.nodes.B.failure.stage).toBe('execution')
  expect(before.pendingReports.A).toBeDefined()
  const root = path.join(server.cwd, '.data/workflow-runs', id)
  const records = () => Object.fromEntries(['run.json', 'history.jsonl', 'messages.jsonl'].map(file => [file, fs.readFileSync(path.join(root, file), 'utf8')]))
  const saved = records(), calls = server.herdrCalls()
  await server.restart()
  const restarted = await (await page.request.get(`${server.baseURL}/api/workflow/runs/${id}`)).json()
  expect(restarted).toEqual({ ...before, managed: false })
  await page.goto(`${server.baseURL}/#workflow/${id}`)
  await page.locator('.workflow-run-background > summary').click()
  await expect(page.getByRole('region', { name: '管理者 Chat', exact: true }).getByText(fixtureChatId(server, 'browser-manager-04'), { exact: true })).toBeVisible()
  const navigation = page.getByRole('navigation', { name: '已保存节点状态' })
  await expect(navigation.locator('[data-node-id="A"]')).toHaveAttribute('data-node-state', 'running')
  await expect(navigation.locator('[data-node-id="B"]')).toHaveAttribute('data-node-state', 'failed')
  const outcomes = []
  for (const [action, fields] of [
    ['status', {}], ['collect', {}], ['dispatch', { nodes: ['C'] }],
    ['complete', { nodeId: 'A', reason: '确认可交接' }], ['finish', {}],
    ['pause', {}], ['resume', {}], ['fail', { nodeId: 'A', reason: '核实失败' }],
    ['recover', { nodeId: 'B', confirmed: true, reason: '已修复' }],
    ['retry', { nodeId: 'B', confirmed: true, reason: '人工确认另起执行' }],
    ['reconcile_dispatch', { nodeId: 'B', finding: 'created', reason: '人工核实' }],
  ] as const) {
    const response = await post(`/api/workflow/manager/${action}`, { chatId: managerChatId, ...fields })
    const body = await response.json()
    outcomes.push({ action, status: response.status, body })
    expect(response.status, action).toBe(401)
    expect(body.code, action).toBe('invalid-chat-credentials')
  }
  for (const sessionId of ['restart-node-A', 'restart-node-B']) {
    const chatId = fixtureChatId(server, sessionId)
    const response = await post('/api/workflow/node/report', { chatId, body: '不能在重启后追加', canComplete: false })
    const body = await response.json()
    outcomes.push({ action: 'report', chatId, status: response.status, body })
    expect(response.status).toBe(401)
    expect(body.code).toBe('invalid-chat-credentials')
  }
  const runURLBeforeReload1 = page.url()

  await page.reload()

  await expect(page.getByRole('tab', { name: 'chat', exact: true })).toHaveAttribute('aria-selected', 'true')

  await page.goto(runURLBeforeReload1)
  await expect(page.getByRole('heading', { name: 'Run 详情' })).toBeVisible()
  // Bounded absence evidence: 1000ms after all rejected tools and page reload.
  await page.waitForTimeout(1000)
  expect(server.herdrCalls()).toEqual(calls)
  expect(records()).toEqual(saved)
  expect(await (await page.request.get(`${server.baseURL}/api/workflow/runs/${id}`)).json()).toEqual(restarted)
  fs.writeFileSync(info.outputPath('restart-read-only-evidence.json'), JSON.stringify({ before, restarted, recordsBefore: saved, recordsAfter: records(), outcomes, callsBefore: calls, callsAfter: server.herdrCalls(), observationMs: 1000 }, null, 2))
  await page.screenshot({ path: info.outputPath('restart-read-only.png') })
})

// P54.02 source: ticket 16. Violation: reconstructing process-local startup
// errors from persisted business history on restart. Observe the actual page
// and byte-identical records; diagnostics are captured separately, not replayed.
// The preceding restart test independently proves persistent node failure.
test('P54.02 real restart drops manager startup errors without rewriting business facts @time-contract', async ({ page }, info) => {
  const { server, zone, ids } = await fixture()
  server.setHerdrBehavior({ native_session: { source: 'herdr:omp', agent: 'omp', kind: 'id', value: 'failed-manager-restart' }, fail_prompt: true })
  const response = await page.request.post(`${server.baseURL}/api/scheduler/maps/launch.json/runs`, { data: { managerTaskId: ids.manager, zone, userInput: '不应出现在诊断里的本次要求' } })
  expect(response.status()).toBe(500)
  const before = await response.json()
  expect(before.startupError.stage).toBe('submit')
  expect(before.run.manager.chatId).toBe(fixtureChatId(server, 'failed-manager-restart'))
  await page.goto(`${server.baseURL}/#workflow/${before.id}`)
  await expect(page.getByRole('alert', { name: '管理者启动错误' })).toBeVisible()
  const diagnostics = server.diagnostics()
  expect(diagnostics).toContain(`run=${before.id} manager-start stage=submit`)
  expect(diagnostics).not.toContain('不应出现在诊断里的本次要求')
  // Preserve process diagnostics outside the three business files before exit.
  fs.writeFileSync(info.outputPath('pre-restart-diagnostics.log'), diagnostics)
  const root = path.join(server.cwd, '.data/workflow-runs', before.id)
  const saved = Object.fromEntries(['run.json', 'history.jsonl', 'messages.jsonl'].map(file => [file, fs.readFileSync(path.join(root, file), 'utf8')]))
  expect(saved['history.jsonl']).toBe('')
  expect(saved['messages.jsonl']).toBe('')
  expect(JSON.parse(saved['run.json'])).not.toHaveProperty('startupError')
  const calls = server.herdrCalls()
  await server.restart()
  const after = await (await page.request.get(`${server.baseURL}/api/workflow/runs/${before.id}`)).json()
  expect(after).toEqual({ ...before, managed: false, startupError: null })
  // The helper reuses its allocated port; a hash-only goto is not a refresh.
  const runURLBeforeReload2 = page.url()

  await page.reload()

  await expect(page.getByRole('tab', { name: 'chat', exact: true })).toHaveAttribute('aria-selected', 'true')

  await page.goto(runURLBeforeReload2)
  await expect(page.getByRole('heading', { name: 'Run 详情' })).toBeVisible()
  await page.locator('.workflow-run-background > summary').click()
  await expect(page.getByRole('region', { name: '管理者 Chat', exact: true }).getByText(before.run.manager.chatId, { exact: true })).toBeVisible()
  await expect(page.getByRole('region', { name: '管理者 Chat', exact: true }).getByRole('link', { name: '查看历史记录', exact: true })).toHaveAttribute('href', `#chat/history/${encodeURIComponent(before.run.manager.chatId)}`)
  await expect(page.getByText(/^历史现场 \/ 未接管：/)).toBeVisible()
  await expect(page.getByRole('alert', { name: '管理者启动错误' })).toHaveCount(0)
  const runURLBeforeReload3 = page.url()

  await page.reload()

  await expect(page.getByRole('tab', { name: 'chat', exact: true })).toHaveAttribute('aria-selected', 'true')

  await page.goto(runURLBeforeReload3)
  await page.locator('.workflow-run-background > summary').click()
  await expect(page.getByRole('region', { name: '管理者 Chat', exact: true }).getByText(before.run.manager.chatId, { exact: true })).toBeVisible()
  await expect(page.getByRole('region', { name: '管理者 Chat', exact: true }).getByRole('link', { name: '查看历史记录', exact: true })).toHaveAttribute('href', `#chat/history/${encodeURIComponent(before.run.manager.chatId)}`)
  await page.waitForTimeout(1000)
  await expect(page.getByRole('alert', { name: '管理者启动错误' })).toHaveCount(0)
  expect(server.diagnostics()).not.toContain('manager-start')
  expect(server.herdrCalls()).toEqual(calls)
  const recordsAfter = Object.fromEntries(['run.json', 'history.jsonl', 'messages.jsonl'].map(file => [file, fs.readFileSync(path.join(root, file), 'utf8')]))
  expect(recordsAfter).toEqual(saved)
  expect(fs.readFileSync(info.outputPath('pre-restart-diagnostics.log'), 'utf8')).toBe(diagnostics)
  fs.writeFileSync(info.outputPath('restart-manager-error-evidence.json'), JSON.stringify({ before, after, recordsBefore: saved, recordsAfter, callsBefore: calls, callsAfter: server.herdrCalls(), observationMs: 1000 }, null, 2))
  await page.screenshot({ path: info.outputPath('restart-no-manager-error.png') })
})

test('P12 invalid direct start preserves a prepared Run without external effects', async ({ page }, info) => {
  const { server } = await fixture()
  await page.goto(`${server.baseURL}?layout=expanded`)
  await page.getByRole('tab', { name: 'scheduler', exact: true }).click()
  await page.getByRole('button', { name: '启动图', exact: true }).click()
  await page.getByRole('button', { name: '开始', exact: true }).click()
  await page.getByRole('button', { name: '发起流程', exact: true }).click()
  await expect(page.getByRole('form', { name: '发起 Run' })).toContainText('启动预检未通过')
  expect(page.url()).not.toContain('#workflow/')
  expect(server.herdrCalls()).toEqual([])
  await page.getByRole('link', { name: '打开已预启动的 Run', exact: true }).click()
  await expect(page.getByRole('form', { name: 'Run 发起配置', exact: true })).toBeVisible()
  const id = page.url().split('#workflow/')[1]
  const detail = await (await page.request.get(`${server.baseURL}/api/workflow/runs/${id}`)).json()
  expect(detail.kind).toBe('prepared')
  expect(detail.preparation.id).toBe(id)
  expect(detail.preparation.map).toBe('launch.json')
  expect(detail.run).toBeUndefined()
  expect(server.herdrCalls()).toEqual([])
  fs.writeFileSync(info.outputPath('rejected-start-external-calls.json'), JSON.stringify(server.herdrCalls()))
})

// P45/P54 violation: showing startup success, hiding the real Chat, or losing
// process-local error on page refresh. Controlled failure is not native-host proof.
test('session-identity-fork-groups: P45 P54 startup failure and real partial effects survive browser refresh @time-contract', async ({ page }, info) => {
  const { server, zone, ids } = await fixture()
  server.setHerdrBehavior({ native_session: { source: 'herdr:omp', agent: 'omp', kind: 'id', value: 'failed-manager-04' }, fail_prompt: true })
  const response = await page.request.post(`${server.baseURL}/api/scheduler/maps/launch.json/runs`, { data: { managerTaskId: ids.manager, zone, userInput: '' } })
  expect(response.status()).toBe(500)
  const detail = await response.json()
  expect(detail.startupError.stage).toBe('submit')
  await page.goto(`${server.baseURL}/#workflow/${detail.id}`)
  await expect(page.getByRole('alert', { name: '管理者启动错误' })).toContainText('已发生的外部效果未回滚')
  const { chatId, token } = fixtureChatConnection(server, { sessionId: 'failed-manager-04' })
  expect(detail.run.manager.chatId).toBe(chatId)
  const diagnostic = page.getByRole('alert', { name: '管理者启动错误', exact: true })
  await expect(diagnostic.getByText('agent 已启动', { exact: true })).toBeVisible()
  await expect(diagnostic.getByText('Chat 已接入', { exact: true })).toBeVisible()
  await expect(diagnostic.getByText('初始指示未提交', { exact: true })).toBeVisible()
  await expect(diagnostic.locator('dt').filter({ hasText: /^sessionId$/ }).locator('+ dd')).toHaveText('failed-manager-04')
  await expect(diagnostic.locator('dt').filter({ hasText: /^chatId$/ }).locator('+ dd')).toHaveText(chatId)
  await page.locator('.workflow-run-background > summary').click()
  const manager = page.getByRole('region', { name: '管理者 Chat', exact: true })
  await expect(manager.getByText(chatId, { exact: true })).toBeVisible()
  await expect(manager.getByRole('link', { name: '查看历史记录', exact: true })).toHaveAttribute('href', `#chat/history/${encodeURIComponent(chatId)}`)
  const calls = server.herdrCalls()
  const runURLBeforeReload4 = page.url()

  await page.reload()

  await expect(page.getByRole('tab', { name: 'chat', exact: true })).toHaveAttribute('aria-selected', 'true')

  await page.goto(runURLBeforeReload4)
  await expect(page.getByRole('alert', { name: '管理者启动错误' })).toContainText('submit')
  await expect(diagnostic.locator('dt').filter({ hasText: /^sessionId$/ }).locator('+ dd')).toHaveText('failed-manager-04')
  await expect(diagnostic.locator('dt').filter({ hasText: /^chatId$/ }).locator('+ dd')).toHaveText(chatId)
  await page.locator('.workflow-run-background > summary').click()
  await expect(manager.getByText(chatId, { exact: true })).toBeVisible()
  await expect(manager.getByRole('link', { name: '查看历史记录', exact: true })).toHaveAttribute('href', `#chat/history/${encodeURIComponent(chatId)}`)
  await page.waitForTimeout(750)
  expect(server.herdrCalls()).toEqual(calls)
  expect(server.diagnostics()).toContain(`run=${detail.id}`)
  expect(server.diagnostics()).toContain('stage=submit')
  const evidence = JSON.stringify({ detail, calls, diagnostics: server.diagnostics() }, null, 2)
  expect(evidence.includes(token), 'workflow diagnostics expose a registration credential').toBe(false)
  expect((await page.content()).includes(token), 'workflow failure page exposes a registration credential').toBe(false)
  fs.writeFileSync(info.outputPath('failure-effects-and-calls.json'), evidence)
  await page.screenshot({ path: info.outputPath('startup-error-refresh.png') })
})

test('P9 P10 P12 P67 P68 manager Run opens refreshable read-only details @time-contract', async ({ page }, info) => {
  const { server, zone, ids } = await fixture()
  const runRoot = path.join(path.dirname(server.configPath), 'nondefault-run-records')
  configureScheduler(server, { run_directory: runRoot })
  await server.restart()
  await page.goto(`${server.baseURL}?layout=expanded`)
  await page.getByRole('tab', { name: 'scheduler', exact: true }).click()
  await page.getByRole('button', { name: '启动图', exact: true }).click()
  await page.getByRole('button', { name: '开始', exact: true }).click()
  await page.getByRole('combobox', { name: '管理者 Task' }).selectOption(ids.manager)
  await page.getByRole('combobox', { name: '管理者 zone' }).selectOption(zone)
  const requirements = '# 浏览器原文\n\n- 不可改写  空格\n末尾\n'
  await page.getByRole('textbox', { name: '本次要求' }).fill(requirements)
  await page.getByRole('button', { name: '发起流程', exact: true }).click()
  await expect(page.getByRole('heading', { name: 'Run 详情' })).toBeVisible()
  const url = page.url()
  expect(url).toContain('#workflow/')
  const runId = url.split('#workflow/')[1]
  expect(fs.existsSync(path.join(runRoot, runId, 'run.json'))).toBe(true)
  expect(fs.existsSync(path.join(server.cwd, '.data/workflow-runs'))).toBe(false)
  expect(server.herdrCalls().find(call => call.kind === 'agent_prompt')?.text).toContain(path.join(runRoot, runId, 'run.json'))
  await expect(page.getByTestId('run-user-input')).toHaveText(requirements)
  await expect(page.getByRole('textbox', { name: '本次要求' })).toHaveCount(0)
  await page.locator('.workflow-run-background > summary').click()
  await expect(page.getByRole('region', { name: '管理者 Chat', exact: true }).getByText(fixtureChatId(server, 'browser-manager-04'), { exact: true })).toBeVisible()
  const count = server.herdrCalls().filter(call => call.kind === 'agent_start').length
  expect(count).toBe(1)
  const runURLBeforeReload5 = page.url()

  await page.reload()

  await expect(page.getByRole('tab', { name: 'chat', exact: true })).toHaveAttribute('aria-selected', 'true')

  await page.goto(runURLBeforeReload5)
  await expect(page.getByRole('heading', { name: 'Run 详情' })).toBeVisible()
  await page.waitForTimeout(750)
  await page.getByRole('tab', { name: 'chat', exact: true }).click()
  await page.getByRole('tab', { name: 'workflow', exact: true }).click()
  await expect(page.getByRole('heading', { name: 'Run 详情' })).toBeVisible()
  await page.waitForTimeout(750)
  expect(server.herdrCalls().filter(call => call.kind === 'agent_start')).toHaveLength(count)
  fs.writeFileSync(info.outputPath('external-calls.json'), JSON.stringify(server.herdrCalls(), null, 2))
  fs.writeFileSync(info.outputPath('run-records.json'), JSON.stringify({
    root: runRoot, serviceCwd: server.cwd,
    run: JSON.parse(fs.readFileSync(path.join(runRoot, runId, 'run.json'), 'utf8')),
    history: fs.readFileSync(path.join(runRoot, runId, 'history.jsonl'), 'utf8'),
    messages: fs.readFileSync(path.join(runRoot, runId, 'messages.jsonl'), 'utf8'),
  }, null, 2))
  await page.screenshot({ path: info.outputPath('run-details.png') })
  await page.setViewportSize({ width: 390, height: 844 })
  await expectNoHorizontalOverflow(page)
  await page.screenshot({ path: info.outputPath('run-details-mobile.png') })
  await page.getByRole('link', { name: '返回全部 Run' }).click()
  await expect(page.getByRole('searchbox')).toBeVisible()
  await expect(page.getByRole('heading', { name: 'Run 详情' })).toHaveCount(0)
  await expect(page).toHaveURL(/#workflow$/)
})
