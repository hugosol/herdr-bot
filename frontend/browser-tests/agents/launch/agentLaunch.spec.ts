import { execFileSync } from 'node:child_process'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'

import { expect, test } from '@playwright/test'
import type { Page } from '@playwright/test'

import { confirmAgentAdmission, fixtureAgentConnection, registerAgent, startServer, writeSuite, type E2EServer } from '../../support/support'
import { historySnapshot } from '../../support/history'
import { openAgentOptions, selectAgentOption, switchToTaskList, dockRowFor } from '../../support/ui'

const TASK = {
  name: '审查',
  harness: 'omp',
  model: 'default',
  thinking: 'default',
  skill: null,
  prompt: '',
}

let server: E2EServer | null = null
let dockRoot: string | null = null

test.afterEach(async () => {
  try { await server?.cleanup() }
  finally {
    server = null
    if (dockRoot !== null) {
      fs.rmSync(dockRoot, { recursive: true, force: true })
      dockRoot = null
    }
  }
})

async function jsonPost(baseURL: string, endpoint: string, body: unknown) {
  const response = await fetch(`${baseURL}${endpoint}`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (!response.ok) {
    throw new Error(`${endpoint} 失败：HTTP ${response.status} ${await response.text()}`)
  }
  return response.json()
}

/** 预建普通目录与 Git 工作树，并把它们登记到真实服务。 */
async function prepareDocks(baseURL: string) {
  dockRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'pi-argonauts docks '))
  const normal = path.join(dockRoot, 'alpha')
  const git = path.join(dockRoot, 'beta')
  fs.mkdirSync(normal)
  fs.mkdirSync(git)
  execFileSync('git', ['init', git], { stdio: 'ignore' })

  await jsonPost(baseURL, '/api/docks', { id: 'test/normal', path: normal })
  const second = await jsonPost(baseURL, '/api/docks', { id: 'test/git', path: git })
  return {
    normal: 'test/normal',
    git: 'test/git',
    normalPath: second.docks.find((dock: { id: string }) => dock.id === 'test/normal').path as string,
  }
}

async function prepareTask(baseURL: string, task: Record<string, unknown> = TASK) {
  const saved = await jsonPost(baseURL, '/api/tasks', task)
  return saved.tasks[saved.tasks.length - 1] as { id: string }
}

async function openAgentDialog(page: Page, dockPath: string) {
  await page.getByTestId('tab-files').click()
  const row = dockRowFor(page, dockPath)
  await expect(row).toHaveCount(1)
  await row.getByTestId('dock-launch-agent').click()
  const dialog = page.getByTestId('agent-launch-dialog')
  await expect(dialog).toBeVisible()
  return dialog
}

async function waitForHerdrCall(page: Page, kind: string) {
  await expect
    .poll(
      () => server?.herdrCalls().some((call) => call.kind === kind) ?? false,
      { message: `受控 Herdr 应收到 ${kind}`, timeout: 10_000 },
    )
    .toBe(true)
}

function callsOfKind(kind: string): Record<string, unknown>[] {
  return (server?.herdrCalls() ?? []).filter((call) => call.kind === kind)
}

test('发起 Agent 只标记入口带入的选项，改回原值不恢复，切换 Task 取消同一 Suite 的标记', async ({ page }, info) => {
  server = await startServer()
  const docks = await prepareDocks(server.baseURL)
  writeSuite(server, { id: 'review', name: '审查工具', harness: 'omp' })
  writeSuite(server, { id: 'other', name: '其他工具', harness: 'omp' })
  await page.emulateMedia({ reducedMotion: 'reduce' })
  const preset = { ...TASK, suite: 'review', defaultDock: docks.normal }
  const first = await prepareTask(server.baseURL, preset)
  const second = await prepareTask(server.baseURL, { ...preset, name: '复核' })
  await prepareTask(server.baseURL, { ...TASK, name: '无预设' })
  await page.goto(server.baseURL)
  const dialog = await openAgentDialog(page, docks.git)
  const dock = dialog.getByTestId('agent-dock')
  const task = dialog.getByTestId('task')
  const suite = dialog.getByTestId('agent-suite')
  await openAgentOptions(dialog)
  await expect(suite).toHaveValue('review')
  await dialog.getByTestId('agent-input').focus()
  const accent = await dock.evaluate(element => getComputedStyle(element).borderColor)
  const plain = await task.evaluate(element => getComputedStyle(element).borderColor)
  const secondary = await dialog.getByTestId('agent-harness').evaluate(element => getComputedStyle(element).borderColor)
  expect(accent).not.toBe(plain)
  expect(accent).not.toBe(secondary)
  async function expectBorders(dockColor: string, taskColor: string, suiteColor: string) {
    await dialog.getByTestId('agent-input').focus()
    await expect(dock).toHaveCSS('border-color', dockColor)
    await expect(task).toHaveCSS('border-color', taskColor)
    await expect(suite).toHaveCSS('border-color', suiteColor)
  }
  await expectBorders(accent, plain, secondary)
  await dialog.screenshot({ path: info.outputPath('dock-prefill.png') })
  await selectAgentOption(dock, docks.normal)
  await selectAgentOption(dock, docks.git)
  await expectBorders(plain, plain, secondary)
  await dialog.getByTestId('agent-launch-close').click()
  await page.getByTestId('tab-tasks').click()
  const launch = async (name: string) => {
    await page.getByTestId('task-item')
      .filter({ has: page.getByRole('heading', { name, exact: true }) }).getByTestId('task-launch-agent').click()
    await openAgentOptions(dialog)
  }
  await launch(TASK.name)
  await expectBorders(accent, accent, accent)
  await dialog.screenshot({ path: info.outputPath('task-prefill.png') })
  await suite.focus()
  await expect(suite).not.toHaveCSS('border-color', accent)
  await expectBorders(accent, accent, accent)
  await dialog.getByTestId('agent-harness').selectOption('pi')
  await expect(dialog.getByTestId('agent-suite-issue')).toBeVisible()
  await expect(suite).not.toHaveCSS('border-color', accent)
  await dialog.getByTestId('agent-harness').selectOption('omp')
  await expectBorders(accent, accent, accent)
  await suite.selectOption('other')
  await expectBorders(accent, accent, secondary)
  await suite.selectOption('review')
  await expectBorders(accent, accent, secondary)
  await dialog.getByTestId('agent-launch-close').click()
  await launch(TASK.name)
  await expectBorders(accent, accent, accent)
  await selectAgentOption(task, second.id)
  await expect(suite).toHaveValue('review')
  await expectBorders(accent, plain, secondary)
  await selectAgentOption(task, first.id)
  await expectBorders(accent, plain, secondary)
  await dialog.getByTestId('agent-launch-close').click()
  await launch('无预设')
  await expectBorders(plain, accent, secondary)
})

test('发起 Agent 和 Task 页按 Bot 可见性筛选，隐藏项不可发起', async ({ page }, testInfo) => {
  server = await startServer()
  const docks = await prepareDocks(server.baseURL)
  const cases: { name: string; flags: (boolean | undefined)[]; shown: boolean }[] = [
    { name: '全部隐藏', flags: [false, false], shown: false },
    { name: '无关联', flags: [], shown: true },
    { name: '可见', flags: [true], shown: true },
    { name: '先隐藏后可见', flags: [false, true], shown: true },
    { name: '先可见后隐藏', flags: [true, false], shown: true },
    { name: '单项隐藏', flags: [false], shown: false },
    { name: '默认可见', flags: [undefined], shown: true },
  ]
  const directory = path.join(server.cwd, 'meta-data', 'bots')
  fs.mkdirSync(directory, { recursive: true })
  const ids = new Map<string, string>()
  for (const [index, entry] of cases.entries()) {
    const task = await prepareTask(server.baseURL, { ...TASK, name: entry.name })
    ids.set(entry.name, task.id)
    for (const [n, visible] of entry.flags.entries()) {
      const id = 'bot-' + index + '-' + n
      fs.writeFileSync(path.join(directory, id + '.json'), JSON.stringify({
        id, name: id, task_id: task.id, visible,
        when: '', description: '', input_rule: '', output_rule: '',
      }))
    }
  }
  await page.goto(server.baseURL)
  const dialog = await openAgentDialog(page, docks.normal)
  const select = dialog.getByRole('combobox', { name: 'Task', exact: true })
  await expect(select).toBeEnabled()
  await select.click()
  const options = dialog.getByRole('listbox', { name: 'Task' }).getByRole('option')
  for (const { name, shown } of cases) {
    const option = options.and(page.locator(`[data-value="${ids.get(name)}"]`))
    await expect(option).toHaveCount(shown ? 1 : 0)
    if (shown) await expect(option).toHaveText(`${name}omp`)
  }
  await options.filter({ hasText: '先可见后隐藏' }).click()
  await expect(select).toHaveJSProperty('value', ids.get('先可见后隐藏'))
  await expect(select).toContainText('先可见后隐藏')
  await page.screenshot({ path: testInfo.outputPath('task-visibility.png'), fullPage: true })
  await dialog.getByRole('button', { name: '关闭', exact: true }).click()
  await page.getByTestId('tab-tasks').click()
  const toggle = page.getByRole('button', { name: '仅显示 visible Task' })
  const list = page.getByTestId('task-list')
  await expect(toggle).toHaveAttribute('aria-pressed', 'true')
  for (const entry of cases) {
    await expect(list.getByRole('heading', { name: entry.name, exact: true })).toHaveCount(entry.shown ? 1 : 0)
  }
  await page.screenshot({ path: testInfo.outputPath('task-visible-default.png'), fullPage: true })
  await switchToTaskList(page)
  await toggle.click()
  await expect(toggle).toHaveAttribute('aria-pressed', 'false')
  for (const entry of cases) {
    const row = list.getByTestId('task-item').filter({ has: page.getByRole('heading', { name: entry.name, exact: true }) })
    await expect(row).toBeVisible()
    await expect(row.getByTestId('task-launch-agent')).toHaveCount(entry.shown ? 1 : 0)
    await expect(row.getByTestId('task-edit')).toBeEnabled()
    await expect(row.getByTestId('task-delete')).toBeEnabled()
  }
  await page.getByRole('searchbox', { name: '搜索 Task' }).fill('单项隐藏')
  await toggle.click()
  await expect(list.getByTestId('task-item')).toHaveCount(0)
  await page.getByRole('button', { name: '清除筛选', exact: true }).click()
  await expect(toggle).toHaveAttribute('aria-pressed', 'false')
  await expect(list.getByTestId('task-item')).toHaveCount(cases.length)
  await page.getByTestId('tab-files').click()
  await page.getByTestId('tab-tasks').click()
  await expect(toggle).toHaveAttribute('aria-pressed', 'true')
  await expect(list.getByTestId('task-item')).toHaveCount(cases.filter(entry => entry.shown).length)
  await page.setViewportSize({ width: 390, height: 844 })
  await expect(toggle).toBeVisible()
  await toggle.click()
  await expect(list.getByTestId('task-item')).toHaveCount(cases.length)
  await page.screenshot({ path: testInfo.outputPath('task-visible-mobile.png'), fullPage: true })
})

for (const [choice, expected] of [
  ['code-review', { name: 'code-review', args: '', instructions: '固定指示\n\n本次输入' }],
  ['', '固定指示\n\n本次输入'],
] as const) {
  test(`AH07 初始 Skill 本次选择 ${choice || '无'}，重新打开恢复 Task 默认值`, async ({ page }, testInfo) => {
    server = await startServer({ herdr: {} })
    const docks = await prepareDocks(server.baseURL)
    const task = await prepareTask(server.baseURL, { ...TASK, taskType: 'normal', suite: null, skill: 'teach', prompt: '固定指示' })
    const other = await prepareTask(server.baseURL, { ...TASK, taskType: 'normal', suite: null, name: '另一 Task', skill: 'code-review' })
    await page.goto(server.baseURL)
    let dialog = await openAgentDialog(page, docks.normal)
    await selectAgentOption(dialog.getByTestId('task'), task.id)
    await openAgentOptions(dialog)
    let skill = dialog.getByRole('combobox', { name: '初始 Skill' })
    await expect(skill).toHaveValue('teach')
    await skill.selectOption('')
    await selectAgentOption(dialog.getByTestId('task'), other.id)
    await expect(skill).toHaveValue('code-review')
    await selectAgentOption(dialog.getByTestId('task'), task.id)
    await expect(skill).toHaveValue('teach')
    await skill.selectOption(choice)
    await dialog.getByTestId('agent-input').fill('本次输入')
    await skill.scrollIntoViewIfNeeded()
    await expect(skill).toBeVisible()
    await page.screenshot({ path: testInfo.outputPath('initial-skill.png'), fullPage: true })
    await dialog.getByTestId('agent-launch-submit').click()
    await expect(dialog.getByTestId('agent-launch-success')).toHaveText('发起成功，初始指示已提交')
    await expect(skill).toBeDisabled()
    const prompts = callsOfKind('connect_input')
    expect(prompts).toHaveLength(1)
    expect(prompts[0].input).toEqual(expected)
    expect((await server.getTasks()).tasks.find(saved => saved.id === task.id)?.skill).toBe('teach')
    await dialog.getByTestId('agent-launch-close').click()
    dialog = await openAgentDialog(page, docks.normal)
    await selectAgentOption(dialog.getByTestId('task'), task.id)
    await openAgentOptions(dialog)
    skill = dialog.getByRole('combobox', { name: '初始 Skill' })
    await expect(skill).toHaveValue('teach')
  })
}

test('AH19 Agent 单次切换 harness 和 Suite 后保存实际启动选项，不修改 Task', async ({ page }) => {
  server = await startServer({ herdr: {} })
  const docks = await prepareDocks(server.baseURL)
  const root = path.dirname(server.configPath)
  const suiteDirectory = path.join(root, 'meta-data')
  fs.mkdirSync(suiteDirectory, { recursive: true })
  const entrypoint = path.join(suiteDirectory, 'pi-launch-override.ts')
  fs.writeFileSync(entrypoint, "throw new Error('The browser fixture must not execute Suite extensions')\n")
  writeSuite(server, { id: 'omp-source', name: '来源工具', harness: 'omp' })
  writeSuite(server, { id: 'pi-launch', name: '启动工具', harness: 'pi', extensions: [entrypoint] })
  const native = path.join(docks.normalPath, 'override-native.jsonl')
  fs.writeFileSync(native, `${JSON.stringify({ type: 'session', version: 3, id: 'override-native', cwd: docks.normalPath })}\n`)
  server.setHerdrBehavior({ native_session: { agent: 'pi', source: 'herdr:pi', kind: 'path', value: native } })
  const task = await prepareTask(server.baseURL, {
    ...TASK, suite: 'omp-source', model: 'deepseek-flash', thinking: 'high', skill: 'teach', prompt: '固定 prompt',
  })
  const tasksBefore = await server.getTasks()
  const taskFileBefore = fs.readFileSync(server.storageFile)

  await page.goto(server.baseURL)
  const dialog = await openAgentDialog(page, docks.normal)
  await openAgentOptions(dialog)
  const harness = dialog.getByTestId('agent-harness')
  const suite = dialog.getByTestId('agent-suite')
  const preview = dialog.getByTestId('agent-name-preview')
  const quickTitle = '检查 {harness}'
  await dialog.getByTestId('agent-quick-title').fill(quickTitle)
  const name = '[审查] normal · 检查 {harness}'
  await expect(preview).toHaveText(name)
  await expect(harness).toHaveValue('omp')
  await expect(suite).toHaveValue('omp-source')
  await harness.selectOption('pi')
  await expect(suite).toHaveValue('omp-source')
  await expect(suite.locator('option:checked')).toBeDisabled()
  await expect(dialog.getByTestId('agent-suite-issue')).toContainText('不适用于 pi')
  await expect(dialog.getByTestId('agent-launch-submit')).toBeDisabled()
  await expect(dialog.getByTestId('agent-model')).toHaveValue('default')
  await expect(dialog.getByTestId('agent-thinking')).toHaveValue('default')
  await expect(dialog.getByTestId('agent-skill')).toHaveValue('teach')

  await suite.selectOption('pi-launch')
  await expect(preview).toHaveText(name)
  await dialog.getByTestId('agent-model').selectOption('gpt-6.3-astra')
  await dialog.getByTestId('agent-thinking').selectOption('minimal')
  await dialog.getByTestId('agent-skill').selectOption('code-review')
  const input = '  本次发起\n\n保留末尾\t '
  await dialog.getByTestId('agent-input').fill(input)
  await dialog.getByTestId('agent-launch-submit').click()
  await expect(dialog.getByTestId('agent-launch-success')).toHaveText('发起成功，初始指示已提交')
  await expect(dialog.getByTestId('agent-result-name')).toHaveText(name)
  expect(callsOfKind('agent_start')).toEqual([expect.objectContaining({
    agent_kind: 'pi', args: expect.arrayContaining(['openai-codex/gpt-6.3-astra', 'minimal', entrypoint]),
  })])

  const { sessions } = historySnapshot(server)
  expect(sessions).toMatchObject([{ launch_title: name, harness: 'pi', source_task_id: task.id }])
  expect(JSON.parse(sessions[0].launch_options as string)).toEqual(expect.objectContaining({
    harness: 'pi', suite: 'pi-launch', taskType: 'normal', role: 'standalone',
    input, dockId: docks.normal, quickTitle,
    providerModel: 'openai-codex/gpt-6.3-astra',
    trigger: { model: 'gpt-6.3-astra', thinking: 'minimal', skill: 'code-review', prompt: '固定 prompt' },
  }))
  expect((await server.getTasks()).tasks).toEqual(tasksBefore.tasks)
  expect(fs.readFileSync(server.storageFile)).toEqual(taskFileBefore)
})

test('AH07 App 发起使用默认 Space 并等待原生 ready', async ({ page }, testInfo) => {
  server = await startServer({
    herdr: { behavior: { app_spaces: [] } },
  })
  await server.stop()
  const directory = path.dirname(server.configPath)
  fs.writeFileSync(path.join(directory, 'herdr', 'agent-app-mode'), '')
  let config = fs.readFileSync(server.configPath, 'utf8')
    .replace("active = 'tui'", "active = 'app'")
  if (process.env.PI_ARGONAUTS_ROUTING_STATIC !== undefined) {
    config = config.replace(/^static_directory = .*$/m, `static_directory = '${process.env.PI_ARGONAUTS_ROUTING_STATIC}'`)
  }
  fs.writeFileSync(server.configPath, config)
  await server.restart()
  const docks = await prepareDocks(server.baseURL)
  await prepareTask(server.baseURL)
  await page.goto(server.baseURL)
  const dialog = await openAgentDialog(page, docks.normal)
  await dialog.getByTestId('agent-input').fill('App placement business input')
  const submit = dialog.getByTestId('agent-launch-submit')
  await submit.click()
  await expect(dialog.getByRole('alert')).toHaveText(
    '发起失败：找不到名为「bot-playground」的 Herdr App Space。请先创建该 Space，或修改默认 Space 配置后重试。',
  )
  expect(fs.existsSync(path.join(directory, 'herdr', 'app-tabs.jsonl'))).toBe(false)
  await expect(submit).toBeEnabled()

  server.setHerdrBehavior({ app_spaces: [{ id: 'space-default', name: 'bot-playground', tabs: [] }] })
  await submit.click()
  const progress = dialog.getByLabel('发起进度')
  await expect(progress).toContainText('harness 已启动')
  await expect(progress).toContainText('输入就绪等待就绪')
  expect(callsOfKind('connect_input')).toHaveLength(0)
  const tabs = fs.readFileSync(path.join(directory, 'herdr', 'app-tabs.jsonl'), 'utf8')
    .trim().split('\n').map(line => JSON.parse(line))
  expect(tabs).toHaveLength(1)
  expect(tabs[0].space).toBe('space-default')
  const { env, pid } = tabs[0].request
  const data = { launchId: env.PI_ARGONAUTS_LAUNCH_ID, harness: 'omp', cwd: docks.normalPath, pid }
  await jsonPost(server.baseURL, '/api/sessions/events', { kind: 'launch_identity', sessionId: 'browser-app-native', data })
  expect(callsOfKind('connect_input')).toHaveLength(0)
  const connection = await registerAgent(server, 'browser-app-native', { harness: data.harness, cwd: data.cwd, pid: data.pid, launch: { launchId: data.launchId } })
  await jsonPost(server.baseURL, '/api/sessions/events', { kind: 'launch_ready', sessionId: 'browser-app-native', data })
  await expect(progress).toContainText('输入就绪已就绪')
  await expect(progress).toContainText('已登记，等待确认')
  await expect(progress).toContainText('提交初始指示待提交')
  expect(callsOfKind('connect_input')).toHaveLength(0)
  await confirmAgentAdmission(server, connection)
  await expect(dialog.getByTestId('agent-launch-success')).toHaveText('发起成功，初始指示已提交')
  expect(callsOfKind('core_send')).toHaveLength(0)
  expect(callsOfKind('connect_input')).toEqual([expect.objectContaining({
    sessionId: 'browser-app-native', agentId: connection.agentId, input: 'App placement business input',
  })])
  await expect(dialog).not.toContainText('space-default')
  await page.screenshot({ path: testInfo.outputPath('app-space-fallback.png'), fullPage: true })
})

test('从普通目录与 Git 工作树对应的 Dock 行发起 Agent：预览名称、阶段、成功与定位', { tag: '@time-contract' }, async ({ page }, info) => {
  server = await startServer({
    herdr: {
      workspaces: [{ workspace_id: 'w-target', label: 'alpha' }, { workspace_id: 'w-beta', label: 'beta' }],
      behavior: { manual_launch_events: true, agent_start_delay_ms: 2_000, prompt_delay_ms: 1_500 },
    },
  })
  const docks = await prepareDocks(server.baseURL)
  await prepareTask(server.baseURL)
  const tasksBefore = await server.getTasks()
  await page.goto(server.baseURL)

  // 两个 Dock 行都有独立的“+”；分别打开时绑定正确的 Dock。
  const gitDialog = await openAgentDialog(page, docks.git)
  await expect(gitDialog.getByTestId('agent-dock')).toContainText(docks.git)
  await gitDialog.getByTestId('agent-launch-close').click()
  await expect(gitDialog).toHaveCount(0)

  const dialog = await openAgentDialog(page, docks.normal)
  await expect(dialog.getByTestId('agent-dock')).toContainText(docks.normal)
  await expect(dialog.getByLabel('Herdr Workspace')).toHaveCount(0)

  const preview = dialog.getByTestId('agent-name-preview')
  await expect(preview).toHaveText(/^\[审查\] normal · [0-9a-f]{6}$/)
  const automaticName = await preview.textContent()
  const previewRequests: string[] = []
  page.on('request', request => {
    if (request.url().endsWith('/api/agents/preview')) previewRequests.push(request.url())
  })
  const title = dialog.getByRole('textbox', { name: '快捷标题', exact: true })
  await title.fill('   ')
  await expect(preview).toHaveText(automaticName!)
  await title.fill('  发布检查 {agent.no}  ')
  const previewName = '[审查] normal · 发布检查 {agent.no}'
  await expect(preview).toHaveText(previewName)
  expect(previewRequests).toEqual([])
  expect(await server.getTasks()).toEqual(tasksBefore)

  await dialog.getByTestId('agent-input').fill('普通任务：检查登录逻辑')
  await dialog.getByTestId('agent-launch-submit').click()

  // S1/P50: a Tab and agent-start request do not authorize input. The page
  // must show the backend-owned initialization phase, not infer submission.
  await waitForHerdrCall(page, 'agent_start')
  const progress = dialog.getByLabel('发起进度')
  await expect(progress).toContainText('harness 已启动')
  await expect(progress).toContainText('正在等待 OMP 初始化')
  await expect(progress).toContainText('原生会话身份等待确认')
  await page.screenshot({ path: info.outputPath('harness-initializing.png') })
  expect(callsOfKind('agent_prompt')).toHaveLength(0)
  const argv = callsOfKind('tab_create')[0].argv as string[]
  const env = (key: string) => argv.find(arg => arg.startsWith(`${key}=`))?.slice(key.length + 1)
  const data = { launchId: env('PI_ARGONAUTS_LAUNCH_ID'), harness: 'omp', cwd: docks.normalPath, pid: JSON.parse(fs.readFileSync(path.join(path.dirname(server.configPath), 'herdr', 'started.jsonl'), 'utf8').trim()).pid }
  await jsonPost(server.baseURL, '/api/sessions/events', { kind: 'launch_identity', sessionId: 'browser-owned-native', data })
  await expect(progress).toContainText('原生会话身份已确认')
  await expect(progress).toContainText('初始化 Harness已完成')
  await expect(progress).toContainText('等待接入')
  expect(callsOfKind('agent_prompt')).toHaveLength(0)
  const connection = await registerAgent(server, 'browser-owned-native', { harness: data.harness, cwd: data.cwd, pid: data.pid, launch: { launchId: data.launchId } })
  await jsonPost(server.baseURL, '/api/sessions/events', { kind: 'launch_ready', sessionId: 'browser-owned-native', data })
  await expect(progress).toContainText('输入就绪已就绪')
  await expect(progress).toContainText('已登记，等待确认')
  await expect(progress).toContainText('提交初始指示待提交')
  await expect(progress).toBeInViewport({ ratio: 1 })
  await page.screenshot({ path: info.outputPath('launch-progress.png') })
  expect(callsOfKind('connect_input')).toHaveLength(0)
  await confirmAgentAdmission(server, connection)

  // 就绪之后才进入提交阶段；提交响应未确认之前没有成功。
  await expect(progress).toContainText('正在提交初始指示', {
    timeout: 10_000,
  })
  await expect(dialog.getByTestId('agent-launch-success')).toHaveCount(0)

  await expect(dialog.getByTestId('agent-launch-success')).toHaveText(
    '发起成功，初始指示已提交',
    { timeout: 10_000 },
  )
  await expect(dialog.getByTestId('agent-result-name')).toHaveText(previewName)
  await expect(dialog.getByTestId('agent-result-dock')).toHaveText(docks.normalPath)

  // 外部记录：Tab 名与预览一致；位置只由宿主掌握。
  const tabs = server.herdrTabs()
  expect(tabs).toHaveLength(1)
  expect(tabs[0].label).toBe(previewName)
  expect(tabs[0].cwd).toBe(docks.normalPath)
  expect(tabs[0].workspace).toBe('w-target')
  await expect(dialog.getByTestId('agent-result-tab')).toHaveCount(0)
  await expect(dialog.getByTestId('agent-result-pane')).toHaveCount(0)

  const prompts = callsOfKind('connect_input')
  expect(prompts).toHaveLength(1)
  expect(prompts[0].input).toBe('普通任务：检查登录逻辑')

  // 结果留在弹窗；没有自动切换到会话列表。
  await expect(page.getByTestId('tab-files')).toHaveAttribute('aria-selected', 'true')
  await expect(dialog).toBeVisible()
  await dialog.getByTestId('agent-launch-close').click()
  await expect(page.getByTestId('agent-launch-dialog')).toHaveCount(0)
})

// AH07: for the same ready, admitted Task, only the authenticated reply
// distinguishes a refusal from input that may already have reached the harness.
for (const rejected of [true, false]) {
  test(`AH07 AH13 AH19 初始 Skill ${rejected ? '明确拒绝' : '回执丢失'}，发起结果和当前会话都能辨认，刷新不重发`, async ({ page }, info) => {
    const nativeId = 'failure-controlled-native'
    const backend = server = await startServer({ safeShutdown: true, herdr: { behavior: {
      native_session: { source: 'herdr:omp', agent: 'omp', kind: 'id', value: nativeId },
      ...(rejected ? { reject_input: 'Skill authorization missing' } : { drop_receipt: true }),
    } } })
    const docks = await prepareDocks(backend.baseURL)
    await prepareTask(backend.baseURL, { ...TASK, skill: 'teach', prompt: '固定指示' })
    const events = page.waitForResponse(r => r.url() === backend.baseURL + '/api/sessions/events')
    await page.goto(backend.baseURL)
    expect((await events).headers()['content-type']).toContain('text/event-stream')
    const dialog = await openAgentDialog(page, docks.normal)
    await openAgentOptions(dialog)
    await dialog.locator('summary').filter({ hasText: 'Skill 参数' }).click()
    await dialog.getByRole('textbox', { name: 'Skill 参数' }).fill('--file "two words"')
    await dialog.getByTestId('agent-input').fill('附加说明')
    const accepted = page.waitForResponse(r => r.status() === 202 && r.url() === backend.baseURL + '/api/agents')
    await expect(dialog.getByLabel('Herdr Workspace')).toHaveCount(0)
    await dialog.getByTestId('agent-launch-submit').click()
    const { launchId } = await (await accepted).json()
    const failure = dialog.getByTestId('agent-launch-failure')
    const reason = rejected ? 'Skill authorization missing' : '可能已发送'
    await expect(failure).toContainText(reason)
    await expect(failure).toContainText('不会自动重发')
    await expect(failure).not.toContainText(rejected ? '可能已发送' : '初始指示未提交')
    await expect(dialog.getByTestId('agent-launch-success')).toHaveCount(0)
    const facts = dialog.getByTestId('agent-result')
    await expect(facts).toContainText('harness 已启动')
    await expect(facts).toContainText('Agent 已接入')
    await expect(facts).toContainText(rejected ? '初始指示被拒绝' : '初始指示投递结果未确认')
    const { agentId, token } = fixtureAgentConnection(backend, { sessionId: nativeId })
    const result = await (await page.request.get(backend.baseURL + '/api/agents/' + launchId)).json()
    expect(result).toMatchObject({ agentId, stage: 'failed', harnessStartOutcome: 'started', inputSubmitted: false,
      inputOutcome: rejected ? 'rejected' : 'unknown', failure: { message: expect.stringContaining(reason) } })
    const tabs = backend.herdrTabs()
    expect(tabs).toHaveLength(1)
    await expect(dialog.getByTestId('agent-result-tab')).toHaveCount(0)
    await expect(dialog.getByTestId('agent-result-pane')).toHaveCount(0)
    expect((await page.content()).includes(token) || backend.diagnostics().includes(token)).toBe(false)
    await page.screenshot({ path: info.outputPath('launch.png'), fullPage: true })
    await dialog.getByTestId('agent-launch-close').click()
    await page.getByRole('tab', { name: 'agent', exact: true }).click()
    const card = page.getByTestId('session-card').filter({ hasText: nativeId })
    await expect(card).toContainText(reason)
    await expect(card).toContainText('不会自动重发')
    await page.reload()
    await page.getByRole('tab', { name: 'agent', exact: true }).click()
    await expect(card).toContainText(reason)
    await expect(card).toContainText('不会自动重发')
    await expect(card).toContainText('原生终端继续')
    await page.screenshot({ path: info.outputPath('session.png'), fullPage: true })
    const history = await page.request.get(backend.baseURL + '/api/agents/history?agentId=' + encodeURIComponent(agentId))
    expect((await history.json()).sessions).toMatchObject([{ agentId, records: [{ sessionId: nativeId,
      launchOptions: { skillArgs: '--file "two words"', input: '附加说明' } }] }])
    expect(callsOfKind('agent_start')).toHaveLength(1)
    expect(callsOfKind('agent_prompt')).toHaveLength(0)
    expect(callsOfKind('connect_input')).toEqual([expect.objectContaining({ agentId, sessionId: nativeId,
      input: { name: 'teach', args: '--file "two words"', instructions: '固定指示\n\n附加说明' } })])
  })
}

test('目标 Workspace 不存在时失败留在弹窗，不假报成功也不自动跳转', async ({ page }) => {
  server = await startServer({
    herdr: {
      workspaceName: 'review-room',
      workspaces: [{ workspace_id: 'w-other', label: 'other', focused: true }],
    },
  })
  const docks = await prepareDocks(server.baseURL)
  await prepareTask(server.baseURL)
  await page.goto(server.baseURL)

  const dialog = await openAgentDialog(page, docks.normal)
  await expect(dialog.getByTestId('agent-name-preview')).toHaveText(/^\[审查\] normal · [0-9a-f]{6}$/)
  const input = dialog.getByTestId('agent-input')
  const submit = dialog.getByTestId('agent-launch-submit')
  await input.fill('仅在主动重试后提交')
  await submit.click()

  const failure = dialog.getByTestId('agent-launch-failure')
  await expect(failure).toBeVisible()
  await expect(failure).toHaveText(
    '发起失败：找不到名为「review-room」的 Herdr TUI Workspace。请先创建该 Workspace，或修改默认 Workspace 配置后重试。',
  )
  await expect(dialog).not.toContainText(/准备终端|无法确认本机展示位置|请检查宿主配置与终端状态|不会自动重发/)
  await expect(dialog.getByTestId('agent-launch-success')).toHaveCount(0)
  await expect(dialog.getByTestId('agent-result')).toContainText('harness 未启动')
  await expect(input).toHaveValue('仅在主动重试后提交')
  await expect(submit).toBeEnabled()
  await expect(page.getByTestId('tab-files')).toHaveAttribute('aria-selected', 'true')
  expect(server.herdrTabs()).toHaveLength(0)
  expect(server.herdrCalls().map(call => call.kind)).toEqual(['workspace_list'])

  fs.writeFileSync(path.join(path.dirname(server.configPath), 'herdr', 'workspaces.json'), JSON.stringify([
    { workspace_id: 'w-review', label: 'review-room' },
  ]))
  await submit.click()
  await expect(dialog.getByTestId('agent-launch-success')).toHaveText('发起成功，初始指示已提交')
  await expect(failure).toHaveCount(0)
  expect(server.herdrTabs()).toMatchObject([{ workspace: 'w-review' }])
  expect(callsOfKind('connect_input')).toMatchObject([{ input: '仅在主动重试后提交' }])

  await dialog.getByTestId('agent-launch-close').click()
  await expect(page.getByTestId('agent-launch-dialog')).toHaveCount(0)
})

test('AH07 Skill、固定 prompt 与本次 input 经真实页面合成一次原生 Skill 提交', async ({ page }) => {
  server = await startServer({ herdr: { behavior: {} } })
  const docks = await prepareDocks(server.baseURL)

  // 预写完整业务正文：原生 Skill 与正文分开，slash 文本与多行 input 保真；不锁定后附系统指引措辞。
  const prompt =
    '固定指示第一行\n固定指示第二行：保留 /skill:teach 与 /code-review 字面'
  const input = '本次任务第一行\n第二行带引号 "quoted" 与 & 符号'
  const expected =
    /^固定指示第一行\n固定指示第二行：保留 \/skill:teach 与 \/code-review 字面\n\n本次任务第一行\n第二行带引号 "quoted" 与 & 符号(?:\n\n|$)/
  await prepareTask(server.baseURL, {
    ...TASK,
    skill: 'code-review',
    prompt,
  })
  await page.goto(server.baseURL)

  const dialog = await openAgentDialog(page, docks.normal)
  await expect(dialog.getByTestId('agent-name-preview')).toHaveText(/^\[审查\] normal · [0-9a-f]{6}$/)
  await dialog.getByTestId('agent-input').fill(input)
  await dialog.getByTestId('agent-launch-submit').click()

  await expect(dialog.getByTestId('agent-launch-success')).toHaveText(
    '发起成功，初始指示已提交',
    { timeout: 10_000 },
  )
  const prompts = callsOfKind('connect_input')
  expect(prompts).toHaveLength(1)
  expect(prompts[0].input).toEqual({ name: 'code-review', args: '', instructions: expect.stringMatching(expected) })
})
