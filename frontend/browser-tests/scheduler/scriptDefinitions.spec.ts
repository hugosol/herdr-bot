import fs from 'node:fs'
import path from 'node:path'
import os from 'node:os'
import { createHash } from 'node:crypto'
import { expect, test, type Page, type TestInfo } from '@playwright/test'
import { startServer, type E2EServer } from '../support/support'

const environmentKeys = ['HOME', 'USERPROFILE', 'APPDATA', 'LOCALAPPDATA', 'XDG_CONFIG_HOME', 'XDG_DATA_HOME', 'XDG_STATE_HOME', 'PI_CODING_AGENT_DIR', 'OMP_CODING_AGENT_DIR']
let environment: Record<string, string | undefined> = {}
let isolatedHome: string
let server: E2EServer | null = null
test.beforeEach(async ({ browser }) => {
  void browser.version()
  isolatedHome = fs.mkdtempSync(path.join(os.tmpdir(), 'script-definition-home-'))
  environment = Object.fromEntries(environmentKeys.map(key => [key, process.env[key]]))
  for (const key of environmentKeys) {
    const directory = path.join(isolatedHome, key)
    fs.mkdirSync(directory)
    process.env[key] = directory
  }
})
test.afterEach(async ({ browser }, info) => {
  const record: Record<string, unknown> = { isolatedHome, processesExited: false }
  try {
    Object.assign(record, {
      browser: { channel: 'chrome', version: browser.version() },
      baseURL: server?.baseURL, calls: server?.herdrCalls(),
      tabs: server?.herdrTabs(), diagnostics: server?.diagnostics(),
    })
    const root = path.resolve(import.meta.dirname, '../../..')
    const target = process.env.CARGO_TARGET_DIR ?? path.join(root, 'backend/target')
    const files = ['frontend/bun.lock', 'backend/Cargo.lock', 'backend/src/scheduler/mod.rs', 'backend/src/scheduler/maps/mod.rs', 'backend/src/scheduler/bots/mod.rs', 'backend/src/runs/scripts.rs', 'backend/src/runs/preflight.rs', 'frontend/src/scheduler/bots/BotTargetSelect.tsx', 'frontend/src/scheduler/maps/MapNodeDetails.tsx', 'frontend/src/scheduler/maps/NodeSettings.tsx', 'frontend/src/scheduler/SchedulerPanel.tsx', 'frontend/src/controllers/schedulerController.ts', 'backend/src/controllers/scheduler_controller.rs', 'frontend/src/controllers/botController.ts', 'backend/src/controllers/bots_controller.rs', 'frontend/browser-tests/scheduler/scriptDefinitions.spec.ts', 'backend/static/index.html', ...fs.readdirSync(path.join(root, 'backend/static/assets')).map(file => `backend/static/assets/${file}`), path.join(target, 'debug/pi-argonauts.exe')]
    record.files = files.map(file => ({ file, sha256: createHash('sha256').update(fs.readFileSync(path.resolve(root, file))).digest('hex') }))
  } finally {
    try {
      await server?.cleanup()
      record.processesExited = true
      server = null
      fs.rmSync(isolatedHome, { recursive: true, force: true })
    } finally {
      try {
        const evidencePath = info.outputPath('script-definition-process-evidence.json')
        fs.writeFileSync(evidencePath, JSON.stringify(record, null, 2))
        await info.attach('script-definition-process-evidence', { path: evidencePath, contentType: 'application/json' })
      } finally {
        for (const key of environmentKeys) {
          if (environment[key] === undefined) delete process.env[key]
          else process.env[key] = environment[key]
        }
      }
    }
  }
})
const guides = { name: '独占脚本能力', visible: true, when: '', description: '', input_rule: '', output_rule: '' }

async function evidence(page: Page, info: TestInfo, name: string, readback: unknown) {
  const http = info.outputPath(`${name}-http.json`), screenshot = info.outputPath(`${name}-page.png`)
  fs.writeFileSync(http, JSON.stringify(readback, null, 2))
  await page.screenshot({ path: screenshot, fullPage: true })
  await info.attach(`${name}-http`, { path: http, contentType: 'application/json' })
  await info.attach(`${name}-page`, { path: screenshot, contentType: 'image/png' })
}
async function readBot(page: Page) {
  const response = await page.request.post(`${server!.baseURL}/api/scheduler/bots/edit`, { data: { id: 'script-page-only' } })
  expect(response.status()).toBe(200)
  return await response.json()
}
async function reopenBot(page: Page) {
  await page.reload()
  await page.getByTestId('tab-bot').click()
  await page.getByRole('button', { name: '独占脚本能力 · script-page-only', exact: true }).click()
  await page.getByRole('button', { name: '编辑 Bot', exact: true }).click()
}

// Approved S3 actual bundled Bot/scheduler page + S1 HTTP/file interface.
// P30: JSON-bound script must survive create/edit/save/leave/reload with empty
// guides. Plausible violation: JSON saves a target but picker/preview omits it,
// or changing back to Task/Map leaves script bound. Literal objects below
// are independent expectations; the real backend remains in the exercised path.
for (const capability of ['create-blank-bot.ts', 'save-bot-guides.ts', 'custom/delegated.ts'] as const) {
test(`P30 ${capability} is maintained and reloaded without copying Task or Map configuration`, async ({ page }, info) => {
  server = await startServer({ separateCwd: true, herdr: {} })
  fs.cpSync(path.resolve('../meta-data/scripts'), path.join(server.cwd, 'meta-data/scripts'), { recursive: true })
  const taskResponse = await page.request.post(`${server.baseURL}/api/tasks`, { data: { name: '页面普通 Task', taskType: 'normal', harness: 'omp', model: 'default', thinking: 'default', skill: null, prompt: '' } })
  expect(taskResponse.status()).toBe(200)
  const tasksBefore = await taskResponse.json()
  const task = tasksBefore.tasks.find((item: { name: string }) => item.name === '页面普通 Task')
  const maps = path.join(server.cwd, 'meta-data/workflow-maps')
  fs.mkdirSync(maps, { recursive: true })
  const child = { title: '页面 Map 目标', description: '', variables: [], nodes: {} }
  fs.writeFileSync(path.join(maps, 'page-child.json'), JSON.stringify(child))
  await page.goto(server.baseURL)
  await page.getByTestId('tab-bot').click()
  await page.getByRole('button', { name: '新增 Bot', exact: true }).click()
  await page.getByLabel('Bot ID', { exact: true }).fill('script-page-only')
  const json = page.getByLabel('Bot 内容 JSON', { exact: true })
  await json.fill(JSON.stringify({ ...guides, script: capability }))
  expect(JSON.parse(await json.inputValue())).toEqual({ ...guides, script: capability })
  await page.getByRole('button', { name: '保存 Bot', exact: true }).click()
  const preview = page.getByRole('region', { name: 'Bot 预览', exact: true })
  await expect(preview).toContainText(capability)
  for (const section of ['when', 'description', 'input_rule', 'output_rule']) {
    await expect(preview.getByRole('region', { name: section, exact: true })).toBeEmpty()
    const message = `当前 ${section}：空文本`
    const status = preview.getByRole('status').filter({ hasText: message })
    await expect(status).toBeVisible()
    await expect(status).toHaveText(message)
  }
  const first = await readBot(page)
  expect(first.content).toEqual({ ...guides, script: capability })
  await evidence(page, info, 'created-empty-guides', first)
  await page.getByTestId('tab-agent').click()
  await reopenBot(page)
  expect(JSON.parse(await json.inputValue())).toEqual(first.content)

  for (const invalid of [
    { ...guides, script: '../escape.ts' },
    { ...guides, script: '/absolute.ts' },
    { ...guides, script: 'wrong.js' },
    { ...guides, script: capability, task_id: task.id },
    { ...guides, script: capability, map_file: 'page-child.json' },
    { ...guides, script: { command: 'anything' } },
  ]) {
    const raw = JSON.stringify(invalid, null, 2)
    await json.fill(raw)
    await page.getByRole('button', { name: '保存 Bot', exact: true }).click()
    await expect(page.getByRole('alert')).toBeVisible()
    await expect(json).toHaveValue(raw)
    expect(await readBot(page)).toEqual(first)
  }
  await evidence(page, info, 'rejected-draft-preserved', await readBot(page))
  await json.fill(JSON.stringify(first.content))
  for (const target of ['task', 'script', 'map', 'script'] as const) {
    if (target === 'task') await page.getByRole('combobox', { name: 'Task', exact: true }).selectOption(`task:${task.id}`)
    if (target === 'map') await page.getByRole('combobox', { name: 'Map', exact: true }).selectOption('page-child.json')
    if (target === 'script') await json.fill(JSON.stringify({ ...guides, script: capability }))
    const expected = { ...guides, ...(target === 'task' ? { task_id: task.id } : target === 'map' ? { map_file: 'page-child.json' } : { script: capability }) }
    expect(JSON.parse(await json.inputValue())).toEqual(expected)
    await page.getByRole('button', { name: '保存 Bot', exact: true }).click()
    await expect(preview).toBeVisible()
    expect((await readBot(page)).content).toEqual(expected)
    await reopenBot(page)
    expect(JSON.parse(await json.inputValue())).toEqual(expected)
  }
  await page.getByRole('button', { name: '取消编辑', exact: true }).click()
  expect(await (await page.request.get(`${server.baseURL}/api/tasks`)).json()).toEqual(tasksBefore)
  expect(await (await page.request.get(`${server.baseURL}/api/scheduler/maps/page-child.json`)).json()).toMatchObject(child)
  expect(fs.readFileSync(path.join(maps, 'page-child.json'), 'utf8')).toBe(JSON.stringify(child))
  expect(server.herdrCalls()).toEqual([])
  await evidence(page, info, 'reloaded-rust-target', { definition: await readBot(page), hostCalls: server.herdrCalls() })
})

}

test('P30 P32 scheduler saves script nodes and reports Agent-only policy on explicit check', async ({ page }, info) => {
  server = await startServer({ separateCwd: true, herdr: {} })
  fs.cpSync(path.resolve('../meta-data/scripts'), path.join(server.cwd, 'meta-data/scripts'), { recursive: true })
  const bots = path.join(server.cwd, 'meta-data/bots'), maps = path.join(server.cwd, 'meta-data/workflow-maps')
  fs.mkdirSync(bots, { recursive: true }); fs.mkdirSync(maps, { recursive: true })
  fs.writeFileSync(path.join(bots, 'only-script.json'), JSON.stringify({ id: 'script-page-only', ...guides, script: 'create-blank-bot.ts' }))
  const mapFile = path.join(maps, 'script-page.json')
  fs.writeFileSync(mapFile, JSON.stringify({ title: '独占脚本 Map', description: '', variables: [], nodes: { script: { title: '文件业务', bot_id: 'draft-unbound', input_message: '', dock: 'test/script', blocked_by: [] } } }))
  await page.goto(server.baseURL)
  await page.getByTestId('tab-scheduler').click()
  await page.getByRole('button', { name: '独占脚本 Map', exact: true }).click()
  await page.getByRole('region', { name: '节点列表', exact: true }).getByRole('button', { name: '文件业务 script', exact: true }).click()
  await page.getByRole('button', { name: '修改 node', exact: true }).click()
  await page.getByRole('combobox', { name: '选择已有 Bot', exact: true }).selectOption('script-page-only')
  const detail = page.getByRole('region', { name: 'node 详情', exact: true })
  await expect(detail).toContainText('create-blank-bot.ts')
  await expect(detail.getByRole('region', { name: 'Task.prompt', exact: true })).toHaveCount(0)
  await expect(detail.getByRole('region', { name: 'TypeScript 脚本', exact: true })).toContainText('create-blank-bot.ts')
  await expect(detail.getByRole('radio', { name: 'manual', exact: true })).toHaveCount(0)
  await expect(detail.getByRole('checkbox', { name: 'auto_close', exact: true })).toHaveCount(0)
  await expect(detail.getByRole('combobox', { name: 'manager Task', exact: true })).toHaveCount(0)
  await expect(detail.getByLabel('输入内容', { exact: true })).toHaveValue('')
  await page.getByRole('button', { name: '保存 node', exact: true }).click()
  await expect(page.getByRole('form', { name: 'node 编辑', exact: true })).toHaveCount(0)
  const before = await (await page.request.get(`${server.baseURL}/api/scheduler/maps/script-page.json`)).json()
  expect(before.nodes.script).toEqual({ title: '文件业务', bot_id: 'script-page-only', input_message: '', inputs: {}, outputs: {}, auto_approved: true, auto_close: false, end_node: false, dock: 'test/script', blocked_by: [] })
  await page.reload()
  await page.getByTestId('tab-scheduler').click()
  await page.getByRole('button', { name: '独占脚本 Map', exact: true }).click()
  await page.getByRole('region', { name: '节点列表', exact: true }).getByRole('button', { name: '文件业务 script', exact: true }).click()
  await expect(detail).toContainText('create-blank-bot.ts')
  await evidence(page, info, 'scheduler-script-reloaded', before)
  const api = server.baseURL + '/api/scheduler/maps/script-page.json'
  const reports = []
  for (const patch of [{ auto_approved: false }, { auto_close: true }, { manager_task_id: 'forbidden-manager' }]) {
    const edit = await (await page.request.post(api + '/nodes/edit', { data: { id: 'script' } })).json()
    const content = { ...before.nodes.script, ...patch }
    const response = await page.request.post(api + '/nodes/save', { data: { id: edit.id, revision: edit.revision, create: false, content: JSON.stringify(content) } })
    expect(response.ok()).toBe(true)
    expect((await response.json()).nodes.script).toEqual(content)
    const bytes = fs.readFileSync(mapFile, 'utf8')
    const report = await (await page.request.post(api + '/check')).json()
    expect(report.valid).toBe(false)
    expect(report.issues).toContainEqual(expect.objectContaining({ code: 'node-target-invalid', nodeId: 'script', severity: 'error',
      message: expect.stringContaining('manager_task_id' in patch ? 'manager_task_id' : 'auto_approved') }))
    reports.push({ patch, report })
    expect((await (await page.request.get(api)).json()).nodes.script).toEqual(content)
    expect(fs.readFileSync(mapFile, 'utf8')).toBe(bytes)
  }
  expect(server.herdrCalls()).toEqual([])
  await evidence(page, info, 'script-policy-diagnostics', { reports, definition: before, hostCalls: server.herdrCalls() })
})

// P32: switching an existing definition to a script must not silently coerce
// manual/close/manager values, nor trap the user with uneditable bad settings.
// Keep the conflicting policy visible and let the user explicitly repair it
// using page actions and independently read the saved definition.
test('P32 existing script policy conflict retains original values until the user explicitly corrects the draft', async ({ page }, info) => {
  server = await startServer({ separateCwd: true, herdr: {} })
  fs.cpSync(path.resolve('../meta-data/scripts'), path.join(server.cwd, 'meta-data/scripts'), { recursive: true })
  const bots = path.join(server.cwd, 'meta-data/bots'), maps = path.join(server.cwd, 'meta-data/workflow-maps')
  fs.mkdirSync(bots, { recursive: true }); fs.mkdirSync(maps, { recursive: true })
  fs.writeFileSync(path.join(bots, 'repair-script.json'), JSON.stringify({ id: 'repair-script', ...guides, script: 'create-blank-bot.ts' }))
  const node = { title: '修正策略', bot_id: 'repair-script', input_message: '', dock: 'test/script', blocked_by: [], auto_approved: false, auto_close: true, manager_task_id: 'old-manager' }
  const mapFile = path.join(maps, 'repair-script.json'), original = JSON.stringify({ title: '显式修正脚本策略', description: '', variables: [], nodes: { script: node } })
  fs.writeFileSync(mapFile, original)
  await page.goto(server.baseURL)
  await page.getByTestId('tab-scheduler').click()
  await page.getByRole('button', { name: '显式修正脚本策略', exact: true }).click()
  await page.getByRole('region', { name: '节点列表', exact: true }).getByRole('button', { name: '修正策略 script', exact: true }).click()
  await page.getByRole('button', { name: '修改 node', exact: true }).click()
  const detail = page.getByRole('region', { name: 'node 详情', exact: true })
  await expect(detail.getByRole('region', { name: 'node 配置概览', exact: true })).toContainText('人工批准')
  await expect(detail.getByRole('region', { name: 'node 配置概览', exact: true })).toContainText('true')
  expect(fs.readFileSync(mapFile, 'utf8')).toBe(original)
  await page.getByRole('button', { name: '保存 node', exact: true }).click()
  await expect(page.getByRole('form', { name: 'node 编辑', exact: true })).toHaveCount(0)
  const conflicted = JSON.parse(fs.readFileSync(mapFile, 'utf8'))
  expect(conflicted.nodes.script).toMatchObject(node)
  await page.getByRole('button', { name: '检查', exact: true }).click()
  await expect(page.getByRole('region', { name: 'Map 检查结果' })).toContainText('node-target-invalid')
  await page.getByRole('button', { name: '修改 node', exact: true }).click()
  await expect(detail.getByRole('combobox', { name: 'manager Task', exact: true })).toHaveCount(0)
  await evidence(page, info, 'script-conflicting-draft', await (await page.request.get(`${server.baseURL}/api/scheduler/maps/repair-script.json`)).json())
  await detail.getByRole('button', { name: '改为自动批准且不关闭会话', exact: true }).click()
  await detail.getByRole('button', { name: '移除 manager_task_id', exact: true }).click()
  await page.getByRole('button', { name: '保存 node', exact: true }).click()
  await expect(page.getByRole('form', { name: 'node 编辑', exact: true })).toHaveCount(0)
  const saved = await (await page.request.get(`${server.baseURL}/api/scheduler/maps/repair-script.json`)).json()
  expect(saved.nodes.script).toEqual({ title: '修正策略', bot_id: 'repair-script', input_message: '', dock: 'test/script', blocked_by: [], auto_approved: true, auto_close: false, end_node: false, inputs: {}, outputs: {} })
  expect(server.herdrCalls()).toEqual([])
  await evidence(page, info, 'script-explicitly-repaired', saved)
})
