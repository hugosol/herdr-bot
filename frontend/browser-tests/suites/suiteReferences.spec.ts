import { execFileSync } from 'node:child_process'
import fs from 'node:fs'
import path from 'node:path'
import { expect, test } from '@playwright/test'
import { startServer, writeSuite, type E2EServer } from '../support/support'
import { expectDialogInsideViewport, jsonPost, openAgentOptions, switchToTaskList, dockRowFor } from '../support/ui'

let server: E2EServer | null = null
test.afterEach(async () => { await server?.cleanup(); server = null })
const ompSuite = { id: 'shared-omp', name: '共享工具', harness: 'omp', skills: [], extensions: [] } as const
const piSuite = { id: 'shared-pi', name: '共享工具', harness: 'pi', skills: [], extensions: [], prompts: [], codemode: 'on' } as const
function definitions(server: E2EServer) {
  const directory = writeSuite(server, { id: ompSuite.id, name: ompSuite.name, harness: 'omp' })
  writeSuite(server, { id: piSuite.id, name: piSuite.name, harness: 'pi' })
  fs.writeFileSync(path.join(directory, 'mcp.json'), '{"mcpServers":{"search":{"command":"controlled-search"}}}')
  return directory
}

// S1/P1: independent literal selectable IDs. A multiple selector, missing empty
// option, incompatible option or silently reset reference must fail this trace.
test('P1 browser offers only one compatible Suite or none and never silently changes it', async ({ page }) => {
  server = await startServer()
  definitions(server)
  await page.goto(server.baseURL)
  await page.getByTestId('tab-tasks').click()
  await page.getByTestId('task-create-open').click()
  await page.getByTestId('task-name').fill('Browser source')
  await page.getByTestId('task-next').click()
  const choice = page.getByTestId('task-suite')
  await expect(choice).toBeVisible()
  expect(await choice.evaluate(element => (element as HTMLSelectElement).multiple)).toBe(false)
  expect(await choice.locator('option:not([disabled])').evaluateAll(options => options.map(option => (option as HTMLOptionElement).value))).toEqual(['', 'shared-omp'])
  await choice.selectOption('shared-omp')
  await page.getByTestId('task-next').click()
  await expect(page.getByTestId('summary-suite')).toHaveText('共享工具 · OMP · shared-omp')
  await page.getByTestId('save-task').click()
  await expect(page.getByTestId('task-dialog')).toBeHidden()
  const { tasks: saved } = await server.getTasks()
  expect(saved).toHaveLength(1)
  expect(saved[0]).toMatchObject({ name: 'Browser source', suite: 'shared-omp' })
  const taskURL = `${server.baseURL}/api/tasks/${saved[0].id}`
  await switchToTaskList(page)
  await page.getByTestId('task-edit').click()
  await page.getByTestId('task-harness').selectOption('pi')
  await page.getByTestId('task-next').click()
  await expect(choice).toHaveValue('shared-omp')
  await expect(choice.locator('option:checked')).toHaveText('共享工具 · OMP · shared-omp（不可用，保留引用）')
  await expect(page.getByTestId('task-suite-issue')).toContainText('不适用于 pi')
  expect(await choice.locator('option:not([disabled])').evaluateAll(options => options.map(option => (option as HTMLOptionElement).value))).toEqual(['', 'shared-pi'])
  await page.getByTestId('task-next').click()
  await expect(page.getByTestId('summary-suite')).toHaveText('共享工具 · OMP · shared-omp')
  await expect(page.getByTestId('save-task')).toBeDisabled()
  expect((await (await page.request.get(taskURL)).json()).task).toEqual(saved[0])
  await page.getByTestId('task-back').click()
  await expect(choice).toHaveValue('shared-omp')
  await choice.selectOption('shared-pi')
  await page.getByTestId('task-next').click()
  await expect(page.getByTestId('save-task')).toBeEnabled()
  await page.getByTestId('save-task').click()
  await expect(page.getByTestId('task-dialog')).toBeHidden()
  expect((await (await page.request.get(taskURL)).json()).task).toMatchObject({ harness: 'pi', suite: 'shared-pi' })

  await page.getByTestId('task-edit').click()
  await page.getByTestId('task-harness').selectOption('omp')
  await page.getByTestId('task-next').click()
  await expect(choice).toHaveValue('shared-pi')
  await choice.selectOption('')
  await page.getByTestId('task-next').click()
  await page.getByTestId('save-task').click()
  await expect(page.getByTestId('task-dialog')).toBeHidden()
  const read = await page.request.get(taskURL)
  expect(read.status()).toBe(200)
  const { task } = await read.json()
  expect(task.harness).toBe('omp')
  expect(task.suite ?? null).toBeNull()
})

// pstack P1, approved S2: the built Task/dock page, public HTTP and the
// external Herdr CLI. The shipped authority must offer pstack to OMP, not Pi.
// A save-only compatibility check would let the same preview start a Pi Agent
// after an offline Task edit; compare actual CLI calls and created Tabs.
test('pstack P1: only OMP can select, save and launch the shipped pstack Suite', async ({ page }, info) => {
  server = await startServer({ herdr: {} })
  const root = path.dirname(server.configPath)
  const suiteId = 'pstack-grilling-suite-omp'
  fs.cpSync(new URL(`../../../meta-data/suites/${suiteId}`, import.meta.url),
    path.join(root, 'meta-data', 'suites', suiteId), { recursive: true })
  // Isolate the CLI boundary: P1 exercises host compatibility, not native
  // consumption of the delivered toolkit (which has separate acceptance).
  const toolkit = path.join(root, 'toolkit')
  const suite = path.join(toolkit, 'pstack-suite')
  fs.mkdirSync(path.join(suite, 'generated', 'skills'), { recursive: true })
  fs.writeFileSync(path.join(suite, 'omp.ts'), '// Controlled CLI does not execute extensions.\n')
  const autoExtensions = path.join(toolkit, 'entrypoints', 'omp-auto')
  fs.mkdirSync(autoExtensions, { recursive: true })
  fs.writeFileSync(path.join(autoExtensions, 'codebase-tools.ts'), '// Controlled CLI does not execute extensions.\n')
  // Native commands are projected, not executed by this controlled host.
  fs.appendFileSync(server.localConfigPath, `
[core.agent]
toolkit = '${toolkit}'
[features.suite.skills]
matt_pocock_skills = '${path.join(root, 'matt-pocock')}'
wayfinder = '${path.join(root, 'wayfinder')}'
[features.suite.mcp]
codebase_memory_mcp = '${path.join(root, 'codebase-memory')}'
[features.suite.lsp]
jdtls = '${path.join(root, 'jdtls.cmd')}'
pyright = '${path.join(root, 'pyright-langserver.cmd')}'
typescript_language_server = '${path.join(root, 'typescript-language-server.cmd')}'
[features.suite.dap]
codelldb = '${path.join(root, 'codelldb')}'
`)
  const dockPath = path.join(root, 'pstack-dock')
  fs.mkdirSync(dockPath)
  execFileSync('git', ['init', '--quiet', dockPath])
  await server.restart()
  const baseURL = server.baseURL
  const dock = 'pstack-p1'
  const registered = await page.request.post(`${baseURL}/api/docks`, { data: { id: dock, path: dockPath } })
  expect(registered.ok(), await registered.text()).toBe(true)

  await page.goto(baseURL)
  await page.getByTestId('tab-tasks').click()
  await page.getByTestId('task-create-open').click()
  await page.getByTestId('task-name').fill('P1 pstack Task')
  await page.getByTestId('task-next').click()
  const choice = page.getByTestId('task-suite')
  const pstack = choice.locator(`option[value="${suiteId}"]`)
  await expect(pstack).toBeEnabled()
  await choice.selectOption(suiteId)
  await page.screenshot({ path: info.outputPath('omp-selects-pstack.png') })
  await page.getByTestId('task-next').click()
  await page.getByTestId('save-task').click()
  await expect(page.getByTestId('task-dialog')).toBeHidden()
  const { tasks } = await server.getTasks()
  expect(tasks).toHaveLength(1)
  const [saved] = tasks
  expect(saved).toMatchObject({ harness: 'omp', suite: suiteId })
  const { id, ...input } = saved
  const taskURL = `${baseURL}/api/tasks/${id}`
  const persisted = fs.readFileSync(server.storageFile, 'utf8')

  await switchToTaskList(page)
  await page.getByTestId('task-edit').click()
  await page.getByTestId('task-harness').selectOption('pi')
  await page.getByTestId('task-next').click()
  await expect(choice).toHaveValue(suiteId)
  await expect(pstack).toBeDisabled()
  const issue = `Suite「${suiteId}」不适用于 pi`
  await expect(page.getByTestId('task-suite-issue')).toContainText(issue)
  await page.screenshot({ path: info.outputPath('pi-rejects-pstack.png') })
  await page.getByTestId('task-cancel').click()

  const incompatibility = { code: 'task-suite-invalid', message: expect.stringContaining(issue) }
  const piInput = { ...input, harness: 'pi' }
  const rejected = []
  for (const [method, url] of [['POST', `${baseURL}/api/tasks`], ['PUT', taskURL]]) {
    const response = await page.request.fetch(url, { method, data: piInput })
    expect(response.status(), await response.text()).toBe(400)
    const error = await response.json()
    expect(error).toMatchObject(incompatibility)
    rejected.push({ method, error })
  }
  expect((await (await page.request.get(taskURL)).json()).task).toEqual(saved)
  expect(fs.readFileSync(server.storageFile, 'utf8')).toBe(persisted)

  await page.getByTestId('tab-files').click()
  await dockRowFor(page, dock).getByTestId('dock-launch-agent').click()
  const dialog = page.getByTestId('agent-launch-dialog')
  await dialog.getByTestId('agent-input').fill('P1 owned input')
  await dialog.getByTestId('agent-launch-submit').click()
  await expect(dialog.getByTestId('agent-launch-success')).toHaveText('发起成功，初始指示已提交')
  const calls = server.herdrCalls()
  const tabs = server.herdrTabs()
  expect(tabs).toHaveLength(1)
  expect(calls.filter(call => call.kind === 'agent_start')).toEqual([
    expect.objectContaining({ agent_kind: 'omp', pane: tabs[0].pane_id }),
  ])

  const previewURL = `${baseURL}/api/agents/preview`
  const selection = { dock, taskId: id }
  const preview = await page.request.post(previewURL, { data: selection })
  expect(preview.ok(), await preview.text()).toBe(true)
  const { agentNo, name } = await preview.json()
  // Model an already persisted incompatible Task, bypassing save deliberately.
  const stale = JSON.stringify({ tasks: [{ ...saved, harness: 'pi' }] })
  fs.writeFileSync(server.storageFile, stale)
  expect((await (await page.request.get(taskURL)).json()).task).toMatchObject({ harness: 'pi', suite: suiteId })
  const refusedPreview = await page.request.post(previewURL, { data: selection })
  expect(refusedPreview.status(), await refusedPreview.text()).toBe(400)
  expect(await refusedPreview.json()).toMatchObject(incompatibility)
  const refused = await page.request.post(`${baseURL}/api/agents`, {
    data: { ...selection, agentNo, expectedName: name, input: 'Must not start' },
  })
  expect(refused.status(), await refused.text()).toBe(400)
  const launchError = await refused.json()
  expect(launchError).toMatchObject(incompatibility)
  expect(server.herdrCalls()).toEqual(calls)
  expect(server.herdrTabs()).toEqual(tabs)
  expect(fs.readFileSync(server.storageFile, 'utf8')).toBe(stale)
  await info.attach('pstack-p1-http-and-herdr', {
    body: JSON.stringify({ saved, rejected, previewError: await refusedPreview.json(), launchError, calls, tabs }, null, 2),
    contentType: 'application/json',
  })
})

test('P33 previews 20 external references once, cancels without writes and removes only bundled Tasks', async ({ page }, testInfo) => {
  server = await startServer({ herdr: {} })
  const { baseURL, storageFile, localConfigPath, configPath } = server
  const directory = definitions(server)
  const bundled = path.join(directory, 'tasks.json')
  const sibling = path.join(path.dirname(directory), 'shared-pi', 'tasks.json')
  const corrupt = path.join(writeSuite(server, { id: 'broken', name: '损坏的来源', harness: 'omp' }), 'tasks.json')
  const task = {
    harness: 'omp', taskType: 'normal', model: 'default', thinking: 'default',
    skill: null, prompt: '', suite: 'shared-omp',
  }
  const root = Array.from({ length: 19 }, (_, i) => ({ ...task, id: `root-${i + 1}`, name: `外部任务 ${i + 1}` }))
  const other = { ...task, id: 'other', name: '另一包的任务' }
  const unrelated = { ...task, id: 'unrelated', name: '无关任务', harness: 'pi', suite: 'shared-pi' }
  const inside = [
    { ...task, id: 'both', name: '随包且引用本包' },
    { ...unrelated, id: 'other', name: '使用另一 Suite' },
    { ...task, id: 'other', name: '同文件重号' },
  ]
  fs.writeFileSync(storageFile, JSON.stringify({ tasks: root }))
  fs.writeFileSync(sibling, JSON.stringify({ tasks: [unrelated, other] }))
  fs.writeFileSync(bundled, JSON.stringify({ tasks: inside }))
  fs.writeFileSync(corrupt, '{"tasks":[')
  fs.writeFileSync(path.join(directory, 'setup.toml'), '[features.example.config]\nfeatures.example.value = "sample"\n')
  fs.writeFileSync(path.join(directory, 'setup.md'), '安装说明')
  fs.writeFileSync(path.join(directory, 'entry.ts'), 'user-owned extension')
  const dock = 'removal'
  const dockPath = path.join(server.cwd, dock)
  fs.mkdirSync(dockPath)
  await jsonPost(baseURL, '/api/docks', { id: dock, path: dockPath })
  const selection = { dock, taskId: root[0].id }
  const { agentNo, name } = await jsonPost(baseURL, '/api/agents/preview', selection)
  await page.goto(baseURL)
  await page.getByTestId('tab-suite').click()
  const suite = page.getByRole('button', { name: '共享工具 · shared-omp', exact: true })
  await suite.click()
  await page.getByRole('button', { name: '编辑 Suite', exact: true }).click()
  const draft = page.getByLabel('Suite 名称', { exact: true })
  await draft.fill('未保存的名称')
  const remove = page.getByRole('button', { name: '删除 Suite', exact: true })
  await expect(remove).toHaveCount(0)
  const discard = page.getByRole('button', { name: '取消编辑', exact: true })
  page.once('dialog', dialog => dialog.dismiss())
  await discard.click()
  await expect(draft).toHaveValue('未保存的名称')
  page.once('dialog', dialog => dialog.accept())
  await discard.click()
  await expect(remove).toBeEnabled()
  await expect(suite).toBeVisible()
  const dialog = page.getByRole('dialog', { name: '删除 Suite「shared-omp」？' })
  const cancel = dialog.getByRole('button', { name: '取消' })
  const confirm = dialog.getByRole('button', { name: '确认删除' })
  const files = () => Object.fromEntries([storageFile, configPath, localConfigPath, sibling, corrupt,
    ...fs.readdirSync(directory).map(file => path.join(directory, file)),
  ].map(file => [file, fs.readFileSync(file)]))
  const before = files()
  const requests: string[] = []
  page.on('request', request => {
    const { pathname } = new URL(request.url())
    if (/^\/api\/(suites|tasks)(\/|$)/.test(pathname)) requests.push(`${request.method()} ${pathname}`)
  })
  const writes: string[] = []
  const watcher = fs.watch(path.dirname(configPath), { recursive: true }, (_, file) => {
    if (file && (file.startsWith('meta-data') || [storageFile, localConfigPath, configPath].includes(path.resolve(path.dirname(configPath), file)))) writes.push(file)
  })
  try {
    await remove.click()
    await expect(confirm).toBeEnabled()
    await expect(cancel).toBeFocused()
    await expect(dialog).not.toContainText('未保存的修改将丢失')
    await expect(dialog.getByRole('alert')).toContainText('清单可能不完整')
    await expect(dialog.getByRole('alert')).toContainText(corrupt)
    const removed = dialog.getByRole('list', { name: /包内 Task.*随包删除/ })
    const retained = dialog.getByRole('list', { name: /包外 Task.*保留原引用.*报错/ })
    await expect(removed.getByRole('listitem')).toHaveCount(inside.length)
    await expect(retained.getByRole('listitem')).toHaveCount(20)
    for (const [list, path, tasks, start] of [[removed, bundled, inside, 1], [retained, storageFile, root, 1], [retained, sibling, [other], 2]] as const) {
      for (const [i, item] of tasks.entries()) {
        const row = list.getByRole('listitem').filter({ has: page.getByText(item.name, { exact: true }) })
        await expect(row.getByText(item.id, { exact: true })).toHaveCount(1)
        await expect(row.getByText(path, { exact: true })).toHaveCount(1)
        await expect(row).toContainText(`第 ${start + i} 项`)
      }
    }
    await expect(dialog).not.toContainText(unrelated.name)
    await expectDialogInsideViewport(dialog)
    await page.screenshot({ path: testInfo.outputPath('suite-removal-preview.png') })
    await page.setViewportSize({ width: 390, height: 844 })
    await retained.getByText(other.name, { exact: true }).scrollIntoViewIfNeeded()
    await expectDialogInsideViewport(dialog)
    await expect(confirm).toBeInViewport()
    await expect(cancel).toBeInViewport()
    await page.screenshot({ path: testInfo.outputPath('suite-removal-external.png') })
    await cancel.click()
    await expect(dialog).toBeHidden()
    await expect(remove).toBeFocused()
    await expect(draft).toHaveCount(0)
    expect(files()).toEqual(before)
  } finally {
    watcher.close()
  }
  const preview = 'GET /api/suites/shared-omp/removal'
  expect(requests).toEqual([preview])
  expect(writes).toEqual([])
  await testInfo.attach('suite-removal-cancel', { body: JSON.stringify({ requests, writes }), contentType: 'application/json' })

  await page.setViewportSize({ width: 1440, height: 900 })
  await remove.click()
  await confirm.click()
  await expect(page.getByText('Suite 已删除。')).toBeVisible()
  const list = page.getByRole('region', { name: 'Suite 列表', exact: true })
  await expect(list.getByRole('button', { name: '共享工具 · shared-pi', exact: true })).toBeVisible()
  await expect(suite).toHaveCount(0)
  await expect(remove).toHaveCount(0)
  expect(requests).toEqual([preview, preview, 'DELETE /api/suites/shared-omp'])
  expect(fs.readdirSync(directory)).toEqual(['entry.ts'])
  for (const file of [storageFile, configPath, localConfigPath, sibling, corrupt, path.join(directory, 'entry.ts')]) {
    expect(fs.readFileSync(file)).toEqual(before[file])
  }
  expect((await server.getTasks()).tasks).toEqual([...root, unrelated, other])
  const failed = await page.request.post(`${baseURL}/api/agents`, { data: { ...selection, agentNo, expectedName: name, input: 'Must not start' } })
  expect(failed.status(), await failed.text()).toBe(400)
  expect(await failed.json()).toMatchObject({ code: 'task-suite-invalid', message: expect.stringContaining('shared-omp') })
  expect(server.herdrTabs()).toEqual([])
  await page.getByTestId('tab-tasks').click()
  await page.getByTestId('task-item').filter({ has: page.getByRole('heading', { name: root[0].name, exact: true }) }).getByTestId('task-launch-agent').click()
  const launch = page.getByTestId('agent-launch-dialog')
  await openAgentOptions(launch)
  await expect(launch.getByTestId('agent-suite')).toHaveValue('shared-omp')
  await expect(launch.getByTestId('agent-suite-issue')).toContainText('Suite「shared-omp」不存在')
  await expect(launch.getByTestId('agent-launch-submit')).toBeDisabled()
  await page.screenshot({ path: testInfo.outputPath('suite-removal-missing-reference.png') })
})

test('P18 malformed suite.json isolates one package and raw repair restores the existing Task reference', async ({ page }) => {
  server = await startServer()
  const directory = definitions(server)
  const input = { name: '保留引用', harness: 'omp', model: 'default', thinking: 'default', skill: null, prompt: 'Keep trigger', suite: 'shared-omp' }
  const created = await page.request.post(`${server.baseURL}/api/tasks`, { data: input })
  expect(created.status()).toBe(200)
  const saved = (await created.json()).tasks[0]
  const manifest = path.join(directory, 'suite.json')
  const original = fs.readFileSync(manifest, 'utf8')
  const mcp = fs.readFileSync(path.join(directory, 'mcp.json'))
  const broken = '{"harness":"omp", "name":'
  fs.writeFileSync(manifest, broken)
  const { options } = await server.getTasks()
  expect(options).toMatchObject({ suites: [piSuite] })
  expect(options).not.toHaveProperty('mcp')
  await page.goto(server.baseURL)
  await page.getByTestId('tab-tasks').click()
  await switchToTaskList(page)
  await page.getByTestId('task-edit').click()
  await page.getByTestId('task-next').click()
  const picker = page.getByTestId('task-suite')
  await expect(picker).toHaveValue('shared-omp')
  await expect(picker.locator('option:checked')).toBeDisabled()
  await expect(page.getByTestId('task-suite-issue')).toContainText('shared-omp')
  await page.getByTestId('task-next').click()
  await page.getByTestId('save-task').click()
  await expect(page.getByTestId('task-form-error')).toContainText('shared-omp')
  expect((await server.getTasks()).tasks).toEqual([saved])
  await page.getByTestId('task-cancel').click()

  await page.getByTestId('tab-suite').click()
  await expect(page.getByRole('button', { name: '共享工具 · shared-pi', exact: true })).toBeVisible()
  await page.locator('summary').filter({ hasText: '配置错误' }).click()
  await page.getByRole('button', { name: '修复 shared-omp', exact: true }).click()
  const editor = page.getByLabel('suite.json', { exact: true })
  await expect(editor).toHaveValue(broken)
  await expect(page.getByLabel('mcp.json', { exact: true })).toHaveValue(mcp.toString('utf8'))
  await expect(page.getByRole('button', { name: 'Skills', exact: true })).toHaveCount(0)
  await editor.fill(original)
  await page.getByRole('button', { name: '保存 Suite', exact: true }).click()
  await expect(page.getByRole('button', { name: '共享工具 · shared-omp', exact: true })).toBeVisible()
  expect(fs.readFileSync(manifest, 'utf8')).toBe(original)
  expect(fs.readFileSync(path.join(directory, 'mcp.json'))).toEqual(mcp)
  const restored = await server.getTasks()
  expect(restored.tasks).toEqual([saved])
  expect(restored.options).toMatchObject({ suites: expect.arrayContaining([ompSuite, piSuite]) })
  await page.getByTestId('tab-tasks').click()
  await page.getByTestId('task-edit').click()
  await page.getByTestId('task-next').click()
  await expect(picker).toHaveValue('shared-omp')
  await expect(picker.locator('option:checked')).toBeEnabled()
  await expect(page.getByTestId('task-suite-issue')).toHaveCount(0)
})
