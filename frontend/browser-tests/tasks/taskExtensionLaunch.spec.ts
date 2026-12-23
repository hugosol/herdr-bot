import fs from 'node:fs'
import path from 'node:path'
import { spawn } from 'node:child_process'
import { expect, test, type Page } from '@playwright/test'
import { startServer, type E2EServer } from '../support/support'
import { openAgentOptions, dockRowFor } from '../support/ui'

let server: E2EServer | null = null
test.afterEach(async () => { await server?.cleanup(); server = null })
const task = { name: '扩展启动', harness: 'omp', model: 'default', thinking: 'default', skill: null, prompt: '固定指示' }
async function post(endpoint: string, body: unknown) {
  return fetch(`${server!.baseURL}${endpoint}`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) })
}
async function setup() {
  server = await startServer({ herdr: {} })
  const root = path.dirname(server.metadataFile)
  const dockPath = path.join(root, 'launch-dock')
  fs.mkdirSync(dockPath)
  const response = await post('/api/docks', { id: 'test/dock', path: dockPath })
  const dock = (await response.json()).docks[0].id as string
  const herdr = path.join(root, 'herdr')
  const initialFiles = fs.readdirSync(herdr).sort()
  const expectNoLaunch = () => {
    expect(server!.herdrCalls()).toEqual([])
    expect(server!.herdrTabs()).toEqual([])
    expect(fs.readdirSync(herdr).sort()).toEqual(initialFiles)
  }
  return { root, dock, dockPath, original: fs.readFileSync(server.metadataFile, 'utf8'), expectNoLaunch }
}
async function save(value: Record<string, unknown>) {
  const response = await post('/api/tasks', value)
  expect(response.status).toBe(200)
  return (await response.json()).tasks.at(-1)
}
async function launchAgent(dock: string, id: string, extra = {}) {
  const preview = await (await post('/api/agents/preview', { dock, taskId: id })).json()
  return post('/api/agents', { dock, taskId: id, agentNo: preview.agentNo, input: '本次输入', ...extra })
}
async function finish(response: Response) {
  expect(response.status).toBe(202)
  const job = await response.json()
  await expect.poll(async () => (await (await fetch(`${server!.baseURL}/api/agents/${job.launchId}`)).json()).stage).toBe('succeeded')
  return (await (await fetch(`${server!.baseURL}/api/agents/${job.launchId}`)).json())
}
async function dialog(page: Page, dock: string) {
  await page.goto(server!.baseURL)
  await page.getByTestId('tab-files').click()
  await dockRowFor(page, dock).getByTestId('dock-launch-agent').click()
  await expect(page.getByTestId('agent-name-preview')).toHaveAttribute('data-state', 'ready')
  return page.getByTestId('agent-launch-dialog')
}

// S1/S2/S3 P16/P21/P22/P24: literal fixed-host expectations, not generated from launch code.
// Violation: ambient discovery remains on, fixed item is omitted, or unselected entries leak into args.
test('两宿主固定集合准确显式启动，固定项不可取消，发起页面没有临时扩展选择', async ({ page }, testInfo) => {
  const { root, dock, dockPath } = await setup()
  const ext = path.join(root, 'extensions')
  const cases = [
    { harness: 'omp', entries: ['omp-herdr-agent-state.ts', 'omp-model-cost.ts', 'omp-connect-argo.ts'] },
    { harness: 'pi', entries: ['pi-herdr-agent-state.ts', 'pi-model-cost.ts', 'pi-suite.ts', 'pi-connect-argo.ts'] },
  ]
  // Harness settings are sentinels, never launch configuration output.
  const settings = ['.omp/config.yml', '.omp/config.yaml', '.omp/settings.json', '.pi/settings.json'].map(relative => path.join(dockPath, relative))
  for (const file of settings) { fs.mkdirSync(path.dirname(file), { recursive: true }); fs.writeFileSync(file, '{"extensions":["ambient.ts"]}\n') }
  for (const [index, scenario] of cases.entries()) {
    const saved = await save({ ...task, ...scenario, entries: undefined })
    if (index === 0) {
      const form = await dialog(page, dock)
      await openAgentOptions(form)
      await expect(form.getByRole('radio', { name: '启动并发送' })).toBeChecked()
      await expect(form.getByRole('checkbox')).toHaveCount(0)
      for (const override of [{ extensions: [] }, { entrypoint: 'arbitrary.ts' }, { fixedExtensions: [] }]) {
        const rejected = await launchAgent(dock, saved.id, override)
        expect(rejected.status).toBe(400)
        expect(server!.herdrCalls()).toEqual([])
        expect(server!.herdrTabs()).toEqual([])
      }
      await form.getByTestId('agent-input').fill('本次输入')
      await form.getByTestId('agent-launch-submit').click()
      await expect(page.getByTestId('agent-launch-success')).toBeVisible()
      await expect(page.getByTestId('tab-files')).toHaveAttribute('aria-selected', 'true')
      const launch = form.getByTestId('agent-result')
      await expect(launch.getByText('harness 已启动', { exact: true })).toBeVisible()
      await expect(launch.getByText('Agent 已接入', { exact: true })).toBeVisible()
      await expect(launch.getByText('初始指示已提交', { exact: true })).toBeVisible()
      await page.getByTestId('agent-launch-close').click()
    } else {
      await finish(await launchAgent(dock, saved.id))
    }
    const start = server!.herdrCalls().filter(call => call.kind === 'agent_start').at(-1)!
    expect(start.agent_kind).toBe(scenario.harness)
    const args = start.args as string[]
    expect(args).toEqual(['--no-extensions', ...(scenario.harness === 'pi' ? ['--extension', 'builtin:mcp', '--extension', 'builtin:tool-search', '--extension', 'builtin:codemode'] : []), ...scenario.entries.flatMap(entry => ['--extension', path.join(ext, entry)])])
    expect(server!.herdrCalls().filter(call => call.kind === 'connect_input')).toHaveLength(index + 1)
    expect(server!.herdrCalls().filter(call => call.kind === 'connect_input').at(-1)!.input).toMatch(/^固定指示\n\n本次输入(?:\n\n|$)/)
  }
  for (const file of settings) expect(fs.readFileSync(file, 'utf8')).toBe('{"extensions":["ambient.ts"]}\n')
  expect(fs.existsSync(path.join(root, 'extension-executed'))).toBe(false)
  const evidence = testInfo.outputPath('controlled-herdr-fixed-hosts-NOT-real-loading.json')
  fs.writeFileSync(evidence, JSON.stringify({ calls: server!.herdrCalls(), tabs: server!.herdrTabs(), expected: cases }, null, 2))
  await testInfo.attach('controlled-herdr-fixed-hosts-NOT-real-loading', { path: evidence, contentType: 'application/json' })
})

// P25/P26/P34/P39: same stable IDs resolve a fresh mapping, while unselected missing entries stay irrelevant.
// Violation: stale task path copies, or checking all files in the catalog instead of this launch's set.
test('同进程相同已保存标识使用新入口且忽略未选缺失入口，不执行扩展', async ({}, testInfo) => {
  const { root, dock, original } = await setup()
  const saved = await save({ ...task })
  const persistedBefore = fs.readFileSync(server!.storageFile, 'utf8')
  fs.unlinkSync(path.join(root, 'extensions', 'pi-model-cost.ts'))
  await finish(await launchAgent(dock, saved.id))
  const freshFixed = path.join(root, 'next-fixed.ts')
  fs.writeFileSync(freshFixed, `import fs from 'node:fs'; fs.writeFileSync(${JSON.stringify(path.join(root, 'extension-executed'))}, 'EXECUTED'); throw new Error('must not execute during check')`)
  const oldFixed = path.join(root, 'extensions', 'omp-model-cost.ts')
  fs.writeFileSync(server!.metadataFile, original.replace('${core.roots.browser_extensions}/omp-model-cost.ts', freshFixed))
  fs.unlinkSync(oldFixed)
  await finish(await launchAgent(dock, saved.id))
  const starts = server!.herdrCalls().filter(call => call.kind === 'agent_start')
  const official = path.join(root, 'extensions', 'omp-herdr-agent-state.ts')
  expect(starts[0].args).toEqual(['--no-extensions', '--extension', official, '--extension', oldFixed, '--extension', path.join(root, 'extensions', 'omp-connect-argo.ts')])
  expect(starts[1].args).toEqual(['--no-extensions', '--extension', official, '--extension', freshFixed, '--extension', path.join(root, 'extensions', 'omp-connect-argo.ts')])
  expect(fs.readFileSync(server!.storageFile, 'utf8')).toBe(persistedBefore)
  expect((await server!.getTasks()).tasks[0]).toEqual(saved)
  expect(fs.existsSync(path.join(root, 'extension-executed'))).toBe(false)
  // Independent native-history reads are not launch/configuration controls.
  expect(server!.herdrCalls().filter(call => call.kind !== 'agent_get').map(call => call.kind)).toEqual(['workspace_list', 'tab_create', 'agent_start', 'connect_input', 'workspace_list', 'tab_create', 'agent_start', 'connect_input'])
  const evidence = testInfo.outputPath('controlled-herdr-dynamic-entry-mapping-NOT-real-loading.json')
  fs.writeFileSync(evidence, JSON.stringify({ calls: server!.herdrCalls(), tabs: server!.herdrTabs() }, null, 2))
  await testInfo.attach('controlled-herdr-dynamic-entry-mapping-NOT-real-loading', { path: evidence, contentType: 'application/json' })
})

// A real Windows sharing-denied handle, not chmod (which does not deny reads on Windows).
async function denyRead(file: string) {
  const child = spawn('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', `$f=[System.IO.File]::Open('${file.replaceAll("'", "''")}', 'Open', 'Read', 'None'); [Console]::Out.WriteLine('locked'); [Console]::In.ReadLine() | Out-Null; $f.Dispose()`])
  const ready = Promise.withResolvers<void>()
  child.stdout.on('data', chunk => { if (chunk.toString().includes('locked')) ready.resolve() })
  child.once('error', ready.reject)
  child.once('exit', code => { if (code !== 0) ready.reject(new Error(`Read-denial setup exited ${code}`)) })
  await ready.promise
  return async () => {
    const exited = Promise.withResolvers<void>()
    child.once('exit', () => exited.resolve())
    child.stdin.end('\n')
    await exited.promise
  }
}

// Readable extension directories are supported; discovery within them belongs to the harness.
for (const entry of ['omp-model-cost']) {
  test(`目录入口 ${entry} 按原路径交给 harness 且不执行入口内容`, async ({ page }) => {
    const { root, dock } = await setup()
    await save({ ...task })
    const directory = path.join(root, 'extensions', `${entry}.ts`)
    fs.unlinkSync(directory)
    fs.mkdirSync(directory)
    fs.writeFileSync(path.join(directory, 'index.ts'), `throw new Error('DIRECTORY CHECK MUST NOT EXECUTE')\n`)
    const form = await dialog(page, dock)
    await form.getByTestId('agent-input').fill('本次输入')
    await form.getByTestId('agent-launch-submit').click()
    await expect(page.getByTestId('agent-launch-success')).toBeVisible()
    const start = server!.herdrCalls().find(call => call.kind === 'agent_start')!
    expect(start.args).toContain(directory)
    expect(server!.herdrCalls().filter(call => call.kind === 'connect_input')).toHaveLength(1)
    expect(fs.existsSync(path.join(root, 'extension-executed'))).toBe(false)
  })
}

// P33/P35: genuine missing/sharing-denied files, for fixed AND selected optional items.
// Violation: check only fixed items, only existence, or start a tab before validating. Real files and adapter stay in path.
for (const entry of ['omp-model-cost']) {
  for (const fault of ['missing', 'unreadable']) {
    test(`自动入口检查 ${entry}/${fault} 在页面及HTTP拒绝且无三个副作用`, async ({ page }) => {
      const { root, dock, expectNoLaunch } = await setup()
      const saved = await save({ ...task })
      const form = await dialog(page, dock)
      const file = path.join(root, 'extensions', `${entry}.ts`)
      let unlock: (() => Promise<void>) | undefined
      if (fault === 'missing') fs.unlinkSync(file)
      if (fault === 'unreadable') unlock = await denyRead(file)
      try {
        const response = await launchAgent(dock, saved.id)
        expect(response.status).toBe(500)
        const error = await response.json()
        expect(error.code).toBe('extension-entrypoint-invalid')
        expect(error.message).toContain(entry === 'omp-model-cost' ? 'omp-model-cost' : 'omp-codebase-tools')
        expect(error.message).toContain(file)
        expect(error.message).toContain({ missing: '不存在', unreadable: '无法读取' }[fault])
        expect(error.message).toContain('未创建 Herdr Tab、未启动 harness、未提交输入')
        await form.getByTestId('agent-launch-submit').click()
        await expect(page.getByTestId('agent-request-error')).toContainText('未创建 Herdr Tab、未启动 harness、未提交输入')
        await expect(page.getByTestId('agent-request-error')).toContainText(file)
        expectNoLaunch()
        expect(fs.existsSync(path.join(root, 'extension-executed'))).toBe(false)
        await expect(page.getByTestId('agent-result')).toHaveCount(0)
      } finally { await unlock?.() }
    })
  }
}

// P35 metadata and persisted selection categories must be rejected by create itself, even with a dialog already open.
for (const fault of ['metadata-missing', 'metadata-unreadable', 'metadata-syntax', 'metadata-duplicate', 'metadata-relation', 'task-model', 'task-thinking', 'task-skill', 'task-harness']) {
  test(`前置配置检查 ${fault} 的公开发起和实际页面无外部副作用`, async ({ page }) => {
    const { dock, original, expectNoLaunch } = await setup()
    const saved = await save({ ...task,
      ...(fault === 'task-model' || fault === 'task-thinking' ? { model: 'gpt-6.1-sol', thinking: 'high' } : {}),
      ...(fault === 'task-skill' ? { skill: 'teach' } : {}),
    })
    const form = await dialog(page, dock)
    let unlock: (() => Promise<void>) | undefined
    if (fault === 'metadata-missing') fs.unlinkSync(server!.metadataFile)
    if (fault === 'metadata-unreadable') unlock = await denyRead(server!.metadataFile)
    if (fault === 'metadata-syntax') fs.writeFileSync(server!.metadataFile, '[[extensions')
    if (fault === 'metadata-duplicate') fs.writeFileSync(server!.metadataFile, original + "\n[[harnesses]]\nid='omp'\nlabel='duplicate'\n")
    if (fault === 'metadata-relation') fs.writeFileSync(server!.metadataFile, original.replace('omp = [', 'unknown = ['))
    // Invalidate the dialog's actual selections, not just the Task defaults it overrides.
    if (fault === 'task-model') fs.writeFileSync(server!.metadataFile, original.replace("id = 'gpt-6.1-sol'", "id = 'replacement-model'"))
    if (fault === 'task-thinking') fs.writeFileSync(server!.metadataFile, original.replaceAll(/'high',? */g, ''))
    if (fault === 'task-skill') fs.writeFileSync(server!.metadataFile, original.replace("id = 'teach'", "id = 'replacement-skill'"))
    if (fault === 'task-harness') {
      const persisted = JSON.parse(fs.readFileSync(server!.storageFile, 'utf8'))
      persisted.tasks[0].harness = 'removed-choice'
      fs.writeFileSync(server!.storageFile, JSON.stringify(persisted))
    }
    try {
      const response = await post('/api/agents', { dock, taskId: saved.id, agentNo: 'abcdef', input: '本次输入' })
      expect(response.status).toBe(fault.startsWith('metadata-') || fault === 'task-harness' ? 500 : 400)
      const error = await response.json()
      expect(error.code).toBe(fault.startsWith('metadata-') ? 'metadata-invalid' : fault === 'task-harness' ? 'tasks-corrupt' : `${fault}-invalid`)
      expect(error.message).toContain('未创建 Herdr Tab、未启动 harness、未提交输入')
      await form.getByTestId('agent-launch-submit').click()
      await expect(page.getByTestId('agent-request-error')).toContainText('未创建 Herdr Tab、未启动 harness、未提交输入')
      expectNoLaunch()
      await expect(page.getByTestId('agent-result')).toHaveCount(0)
    } finally { await unlock?.() }
  })
}
