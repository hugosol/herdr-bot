import fs from 'node:fs'
import { clickMainTab, expectNoHorizontalOverflow, openNodeJson, showMapDirectory, showMapNodes } from '../../support/ui'
import path from 'node:path'
import { execFileSync } from 'node:child_process'
import { expect, test, type Page } from '@playwright/test'
import { startServer, type E2EServer } from '../../support/support'

let server: E2EServer | null = null
test.afterEach(async () => { await server?.cleanup(); server = null })
const audit = { title: '独立审计', bot_id: 'missing-audit-template', input_message: JSON.stringify({ id: 'business-id', extra: { list: [1, null, { approved: false }] }, dock: 'unregistered-dock', bot: 'unregistered-bot' }), dock: 'unregistered-dock', blocked_by: [] as string[] }
const original = { title: '保留 Map 标题', description: '保留 Map 说明', variables: [], nodes: {
  B: { title: '保留的工作', bot_id: 'other', input_message: JSON.stringify({ nested: { order: ['keep', null, 7], enabled: true } }), dock: 'unregistered-dock', blocked_by: [] as string[] },
  C: { title: '保留的后继', bot_id: 'summary', input_message: JSON.stringify({ untouched: [{ count: 9 }, null] }), dock: 'unregistered-dock', blocked_by: ['B'] },
  D: { title: '保留的独立工作', bot_id: 'independent', input_message: JSON.stringify({}), dock: 'unregistered-dock', blocked_by: [] as string[] },
} }
const nodeContent = (node: Record<string, unknown>) => Object.fromEntries(Object.entries({ inputs: {}, outputs: {}, ...node }).filter(([key]) => !['dock', 'auto_approved', 'auto_close', 'end_node'].includes(key)))
const inventory = (root: string) => Object.fromEntries(fs.readdirSync(root).sort().map(name => [name, fs.readFileSync(path.join(root, name), 'utf8')]))
async function setup(page: Page, source: unknown = original) {
  server = await startServer({ herdr: {}, separateCwd: true })
  const root = path.join(server.cwd, 'meta-data/workflow-maps')
  fs.mkdirSync(root, { recursive: true })
  fs.writeFileSync(path.join(root, 'work.JSON'), JSON.stringify(source))
  fs.writeFileSync(path.join(root, 'untouched.json'), '  ' + JSON.stringify(original) + '\n')
  await page.goto(server.baseURL)
  await page.getByTestId('tab-scheduler').click()
  await page.locator('[data-map-file="work.JSON"]').click()
  await expect(page.getByRole('region', { name: 'Map 预览', exact: true })).toBeVisible()
  return root
}
async function readMap(page: Page, name = 'work.JSON') {
  const response = await page.request.get(`${server!.baseURL}/api/scheduler/maps/${name}`)
  expect(response.ok()).toBe(true)
  return response.json()
}
async function draft(page: Page, id: string | null = null, name = 'work.JSON') {
  const response = id === null
    ? await page.request.get(`${server!.baseURL}/api/scheduler/maps/${name}/nodes/new`)
    : await page.request.post(`${server!.baseURL}/api/scheduler/maps/${name}/nodes/edit`, { data: { id } })
  expect(response.ok()).toBe(true)
  return response.json()
}
async function save(page: Page, id: string, content: unknown, revision: unknown, create = true, name = 'work.JSON') {
  return page.request.post(`${server!.baseURL}/api/scheduler/maps/${name}/nodes/save`, { data: { id, content: typeof content === 'string' ? content : JSON.stringify(content), revision, create } })
}

test('public Map variables, defaults and in-place delivery survive save and reload', async ({ page }) => {
  const base = { title: '公开规则样例', description: '保留用途原文', variables: [], inputs: {}, outputs: {}, nodes: {} }
  const root = await setup(page, base)
  const untouched = inventory(root)['untouched.json']
  const reopen = async () => {
    await page.reload()
    await page.getByTestId('tab-scheduler').click()
    await page.locator('[data-map-file="work.JSON"]').click()
  }
  const openRules = () => page.getByRole('button', { name: '编辑 Map 公开规则', exact: true }).click()
  const form = page.getByRole('form', { name: 'Map 公开规则', exact: true })
  const variables = form.getByRole('textbox', { name: 'variables JSON', exact: true })
  const inputs = form.getByRole('textbox', { name: 'inputs JSON', exact: true })
  const outputs = form.getByRole('textbox', { name: 'outputs JSON', exact: true })
  const commitRules = async (expected: object) => {
    await form.getByRole('button', { name: '保存公开规则', exact: true }).click()
    await expect(form).toHaveCount(0)
    expect(await readMap(page)).toEqual(expected)
    expect(JSON.parse(inventory(root)['work.JSON'])).toEqual(expected)
    expect(inventory(root)['untouched.json']).toBe(untouched)
  }

  await openRules()
  await expect(variables).toHaveValue('[]')
  await expect(inputs).toHaveValue('{}')
  await expect(outputs).toHaveValue('{}')
  const configured = { ...base,
    variables: [{ id: 'document', description: '待核对材料' }, { id: 'focus', default: { text: '保留尾随空格。  \n' } }],
    inputs: { brief: { variable: 'document', mode: 'file', required: true }, direction: { variable: 'focus', mode: 'text', required: false } },
    outputs: { result: 'document' },
  }
  await variables.fill(JSON.stringify(configured.variables))
  await inputs.fill(JSON.stringify(configured.inputs))
  await outputs.fill(JSON.stringify(configured.outputs))
  await commitRules(configured)
  await reopen()
  const files = page.getByRole('tab', { name: '文件流转', exact: true })
  const nodes = page.getByRole('tab', { name: '节点视图', exact: true })
  const document = page.getByRole('button', { name: '文件 document', exact: true })
  const detail = page.getByRole('complementary', { name: '文件详情', exact: true })
  await files.click()
  await document.click()
  await expect(detail).toContainText('待核对材料')
  await expect(detail).toContainText('document → 流程交付 result')
  await page.getByRole('button', { name: '文件 focus', exact: true }).click()
  await expect(detail).toContainText('流程输入 direction（可选 · 文本）')
  await nodes.click()
  await openRules()
  await expect(variables).toBeEnabled()
  expect(JSON.parse(await variables.inputValue())).toEqual(configured.variables)
  expect(JSON.parse(await inputs.inputValue())).toEqual(configured.inputs)
  expect(JSON.parse(await outputs.inputValue())).toEqual(configured.outputs)
  await outputs.fill('{}')
  await commitRules({ ...configured, outputs: {} })
  await reopen()
  await files.click()
  await document.click()
  await expect(detail).toContainText('待核对材料')
  await expect(detail).not.toContainText('流程交付 result')
  await nodes.click()
  await openRules()
  await variables.fill('[]')
  await inputs.fill('{}')
  await commitRules(base)
  expect(server!.herdrCalls()).toEqual([])
})

test('quick policy changes stay local until saved and leave the node definition intact', async ({ page }) => {
  const configured = { ...audit, auto_approved: false, auto_close: true, end_node: false,
    dock: { type: 'dynamic', input_id: 'source' }, inputs: { source: 'document' }, outputs: { result: 'summary' } }
  const root = await setup(page, { ...original, variables: [{ id: 'document' }, { id: 'summary' }], nodes: { ...original.nodes, A: configured } })
  const before = inventory(root)
  const list = page.getByRole('region', { name: '节点列表', exact: true })
  const selected = list.getByRole('button', { name: '独立审计 A', exact: true })
  const details = page.getByRole('region', { name: 'node 详情', exact: true })
  const policy = (name: string) => details.getByRole('button', { name, exact: true })
  await selected.click()
  await policy('人工批准').click()
  await expect(policy('自动批准')).toBeVisible()
  await expect(policy('人工批准')).toHaveCount(0)
  await expect(details.getByTestId('node-input')).toHaveText(audit.input_message)
  await expect(selected).toHaveAccessibleDescription('人工批准 · 自动关闭')
  await policy('取消').click()
  await expect(policy('保存')).toHaveCount(0)
  await policy('人工批准').click()
  await expect(policy('自动批准')).toBeEnabled()
  await policy('自动关闭').click()
  await expect(policy('保持打开')).toBeVisible()
  page.once('dialog', dialog => dialog.dismiss())
  await list.getByRole('button', { name: '保留的工作 B', exact: true }).click()
  await expect(selected).toHaveAttribute('aria-pressed', 'true')
  expect(inventory(root)).toEqual(before)
  await policy('保存').click()
  await expect(selected).toHaveAccessibleDescription('自动批准 · 保持打开')
  await expect(policy('保存')).toHaveCount(0)
  const persisted = await readMap(page)
  expect(persisted.nodes.A).toEqual({ ...configured, auto_approved: true, auto_close: false })
  expect(JSON.parse(inventory(root)['work.JSON']).nodes.A).toEqual(persisted.nodes.A)
  expect(inventory(root)['untouched.json']).toBe(before['untouched.json'])
})

test('dynamic dock editor saves no preset and reloads all unrelated node fields', async ({ page }) => {
  const configured = { ...audit, end_node: false, auto_approved: false, auto_close: true, inputs: { source: 'document' }, outputs: { result: 'summary' } }
  const variables = [{ id: 'document', default: { path: 'input.txt', dock_id: 'materials-dock' } }, { id: 'summary' }]
  const root = await setup(page, { ...original, variables, nodes: { ...original.nodes, A: configured } })
  const before = inventory(root)
  await page.getByRole('region', { name: '节点列表', exact: true }).getByRole('button', { name: '独立审计 A', exact: true }).click()
  await page.getByRole('button', { name: '修改 node', exact: true }).click()
  await expect(page.getByRole('radio', { name: '固定 Dock', exact: true })).toBeChecked()
  await expect(page.getByRole('textbox', { name: 'Dock', exact: true })).toHaveValue(configured.dock)
  await page.getByRole('radio', { name: '手动动态 Dock', exact: true }).check()
  await expect(page.getByRole('textbox', { name: 'Dock', exact: true })).toHaveCount(0)
  const savedRequest = page.waitForRequest(request => request.url().endsWith('/nodes/save') && request.method() === 'POST')
  await page.getByRole('button', { name: '保存 node', exact: true }).click()
  expect(JSON.parse((await savedRequest).postDataJSON().content)).toEqual({ ...configured, dock: { type: 'dynamic' } })
  await expect(page.getByRole('form', { name: 'node 编辑', exact: true })).toHaveCount(0)
  const saved = await readMap(page)
  expect(saved.nodes.A).toEqual({ ...configured, dock: { type: 'dynamic' } })
  expect(saved.nodes.B).toMatchObject(original.nodes.B)
  expect(inventory(root)['untouched.json']).toBe(before['untouched.json'])
  expect(JSON.parse(fs.readFileSync(path.join(root, 'work.JSON'), 'utf8')).nodes.A.dock).toEqual({ type: 'dynamic' })
  await page.reload()
  await page.getByTestId('tab-scheduler').click()
  await page.locator('[data-map-file="work.JSON"]').click()
  await page.getByRole('region', { name: '节点列表', exact: true }).getByRole('button', { name: '独立审计 A', exact: true }).click()
  await expect(page.getByRole('region', { name: 'node 配置概览', exact: true })).toContainText('Dock：执行时指定')
  await page.getByRole('button', { name: '修改 node', exact: true }).click()
  await expect(page.getByRole('radio', { name: '手动动态 Dock', exact: true })).toBeChecked()
  await expect(page.getByRole('textbox', { name: 'Dock', exact: true })).toHaveCount(0)
  expect(JSON.parse(await (await openNodeJson(page)).inputValue())).toEqual(nodeContent(configured))
  await page.getByRole('radio', { name: '固定 Dock', exact: true }).check()
  await expect(page.getByRole('textbox', { name: 'Dock', exact: true })).toHaveValue('')
  expect(server!.herdrCalls()).toEqual([])
})

test('input-driven dynamic dock accepts unresolved names for checking and lets the user repair them', async ({ page }, info) => {
  const configured = { ...audit, end_node: false, auto_approved: false, auto_close: true,
    inputs: { 'registered-repo': 'registration', 'second-registration': 'alternate' }, outputs: { result: 'summary' },
  }
  const variables = [
    { id: 'registration', default: { path: 'registered-dock.json', dock_id: 'materials-dock' } },
    { id: 'alternate', default: { path: 'second-dock.json', dock_id: 'materials-dock' } },
    { id: 'summary' },
  ]
  const root = await setup(page, { ...original, variables, nodes: { ...original.nodes, A: configured } })
  const before = inventory(root)
  const selectNode = () => page.getByRole('region', { name: '节点列表', exact: true }).getByRole('button', { name: '独立审计 A', exact: true }).click()
  const edit = page.getByRole('button', { name: '修改 node', exact: true })
  const form = page.getByRole('form', { name: 'node 编辑', exact: true })
  const saveButton = form.getByRole('button', { name: '保存 node', exact: true })
  const mode = form.getByRole('radio', { name: '输入驱动的动态 Dock', exact: true })
  const source = form.getByRole('textbox', { name: '节点输入 ID', exact: true })
  const requests: { content: string }[] = []
  page.on('request', request => {
    if (request.url().endsWith('/nodes/save') && request.method() === 'POST') requests.push(request.postDataJSON())
  })

  await selectNode()
  await edit.click()
  await mode.check()
  await saveButton.click()
  await expect(page.getByRole('alert').filter({ hasText: '请填写动态 Dock 的节点输入 ID' })).toBeVisible()
  expect(requests).toEqual([])
  expect(inventory(root)).toEqual(before)
  await source.fill('registration')
  await saveButton.click()
  await expect(form).toHaveCount(0)
  expect((await readMap(page)).nodes.A.dock).toEqual({ type: 'dynamic', input_id: 'registration' })
  await page.getByRole('button', { name: '检查', exact: true }).click()
  const diagnostics = page.getByRole('region', { name: 'Map 检查结果' })
  await expect(diagnostics.getByRole('listitem').filter({ hasText: 'node-dock-input-invalid' })).toContainText('registration')
  await edit.click()
  await expect(source).toHaveValue('registration')
  await source.fill('registered-repo')
  const dock = { type: 'dynamic', input_id: 'registered-repo' }
  const dockEditor = form.locator('.scheduler-dock-setting')
  await dockEditor.screenshot({ path: info.outputPath('input-driven-dock-editor.png') })
  const desktop = page.viewportSize()!
  await page.setViewportSize({ width: 390, height: 844 })
  await expect(source).toHaveValue('registered-repo')
  await source.fill('second-registration')
  await source.fill('registered-repo')
  await source.click()
  await expectNoHorizontalOverflow(page)
  await page.screenshot({ path: info.outputPath('input-driven-dock-editor-phone.png') })
  await page.setViewportSize(desktop)
  await saveButton.click()
  await expect(form).toHaveCount(0)
  expect(requests).toHaveLength(2)
  expect(JSON.parse(requests[1].content)).toEqual({ ...configured, dock })
  expect((await readMap(page)).nodes.A).toEqual({ ...configured, dock })
  expect(JSON.parse(inventory(root)['work.JSON']).nodes.A).toEqual({ ...configured, dock })
  expect(inventory(root)['untouched.json']).toBe(before['untouched.json'])

  await page.reload()
  await page.getByTestId('tab-scheduler').click()
  await page.locator('[data-map-file="work.JSON"]').click()
  await selectNode()
  const declaration = page.getByRole('region', { name: 'node 配置概览', exact: true })
  await expect(declaration).toContainText('Dock：来自节点输入 registered-repo')
  await expect(declaration).not.toContainText('执行时指定')
  await declaration.locator('.scheduler-dock-setting').screenshot({ path: info.outputPath('input-driven-dock-declaration.png') })
  await edit.click()
  await expect(mode).toBeChecked()
  await expect(source).toHaveValue('registered-repo')
  await source.fill('second-registration')
  let prompted = false
  page.once('dialog', async dialog => { prompted = true; await dialog.dismiss() })
  await form.getByRole('button', { name: '放弃编辑', exact: true }).click()
  expect(prompted).toBe(true)
  await expect(source).toHaveValue('second-registration')
  expect(server!.herdrCalls()).toEqual([])
})

// Approved seams: S1 delivered browser, S2 production HTTP. Plausible violations:
// eager installation on opening, ignored edits, or updating only details not the graph.
test('node creation starts with a disposable draft and saves changed content into the current Map immediately', async ({ page }) => {
  const root = await setup(page), before = inventory(root)
  const bots = path.join(server!.cwd, 'meta-data/bots'), botsBefore = inventory(bots)
  await page.getByRole('button', { name: '新增 node', exact: true }).click()
  const id = page.getByLabel('node_id', { exact: true }), json = (await openNodeJson(page))
  await expect(id).toHaveValue('')
  expect(inventory(root)).toEqual(before)
  expect(inventory(bots)).toEqual(botsBefore)
  await page.getByRole('button', { name: '放弃编辑', exact: true }).click()
  expect(inventory(root)).toEqual(before)
  expect(inventory(bots)).toEqual(botsBefore)
  await page.getByRole('button', { name: '新增 node', exact: true }).click()
  await id.fill('A/independent:id')
  await page.getByRole('textbox', { name: 'Dock', exact: true }).fill(audit.dock)
  await (await openNodeJson(page)).fill(JSON.stringify({ ...nodeContent(audit), blocked_by: ['B'] }))
  await page.getByRole('button', { name: '保存 node', exact: true }).click()
  await expect(page.getByRole('form', { name: 'node 编辑', exact: true })).toHaveCount(0)
  await expect(page.locator('[data-map-file="work.JSON"]')).toHaveAttribute('aria-pressed', 'true')
  await expect(page.getByRole('region', { name: '节点列表', exact: true }).getByRole('button', { name: '独立审计 A/independent:id', exact: true })).toHaveAttribute('aria-pressed', 'true')
  await expect(page.getByRole('complementary', { name: '节点检查器', exact: true })).toContainText('business-id')
  await expect(page.getByRole('region', { name: 'node 详情', exact: true }).getByRole('alert')).toHaveText('缺失共享 Bot：missing-audit-template')
  await expect(page.getByRole('group', { name: 'Map 依赖图', exact: true })).toContainText('独立审计')
  await expect(page.getByRole('img', { name: 'B → A/independent:id', exact: true })).toHaveCount(1)
  const created = await readMap(page)
  expect(created).toMatchObject({ ...original, nodes: { ...original.nodes, 'A/independent:id': { ...audit, blocked_by: ['B'] } } })
  expect(Object.keys(created.nodes).sort()).toEqual(['A/independent:id', 'B', 'C', 'D'])
  expect(inventory(root)['untouched.json']).toBe(before['untouched.json'])
  expect(inventory(bots)).toEqual(botsBefore)
  expect(server!.herdrCalls()).toEqual([])
})

// P6 P7 P10 P16 P26 P31: a real non-weather node must not inherit any
// starter field. A stale graph or accidental replacement of adjacent definitions
// disagrees with these independent HTTP and visible edge observations.
test('editing a real node keeps identity, open parameters and all non-target definitions while updating every current view', async ({ page }) => {
  const root = await setup(page, { ...original, nodes: { ...original.nodes, A: audit } }), before = inventory(root)
  await page.getByRole('region', { name: '节点列表', exact: true }).getByRole('button', { name: '独立审计 A', exact: true }).click()
  await page.getByRole('button', { name: '修改 node', exact: true }).click()
  const id = page.getByLabel('node_id', { exact: true }), json = (await openNodeJson(page))
  await expect(id).toHaveValue('A')
  await expect(id).toHaveAttribute('readonly', '')
  expect(JSON.parse(await (await openNodeJson(page)).inputValue())).toEqual(nodeContent(audit))
  await expect(page.getByRole('textbox', { name: 'Dock', exact: true })).toHaveValue(audit.dock)
  const changed = { title: '审计新版本', bot_id: '', input_message: JSON.stringify({ id: 'edited-business-id', undeclared: { children: [null, true, { amount: 13 }] }, dock: 'unknown', bot: 'absent' }), dock: 'unregistered-dock', blocked_by: ['C'] }
  await (await openNodeJson(page)).fill(JSON.stringify(nodeContent(changed), null, 3))
  await page.getByRole('button', { name: '保存 node', exact: true }).click()
  await expect(page.getByRole('form', { name: 'node 编辑', exact: true })).toHaveCount(0)
  await expect(page.locator('[data-map-file="work.JSON"]')).toHaveAttribute('aria-pressed', 'true')
  await expect(page.getByRole('region', { name: '节点列表', exact: true }).getByRole('button', { name: '审计新版本 A', exact: true })).toHaveAttribute('aria-pressed', 'true')
  await expect(page.getByRole('region', { name: 'node 详情', exact: true })).toContainText('edited-business-id')
  await expect(page.getByRole('group', { name: 'Map 依赖图', exact: true }).getByRole('button', { name: '审计新版本 A', exact: true })).toHaveAttribute('aria-pressed', 'true')
  await expect(page.getByRole('img', { name: 'C → A', exact: true })).toHaveCount(1)
  await expect(page.getByRole('img', { name: 'B → C', exact: true })).toHaveCount(1)
  const edited = await readMap(page)
  expect(edited).toMatchObject({ ...original, nodes: { ...original.nodes, A: changed } })
  expect(Object.keys(edited.nodes).sort()).toEqual(['A', 'B', 'C', 'D'])
  expect(await draft(page, 'A')).toMatchObject({ id: 'A', content: changed, create: false })
  expect(inventory(root)['untouched.json']).toBe(before['untouched.json'])
  expect(server!.herdrCalls()).toEqual([])
})

// P16: a registered bot declares an input the node deliberately omits.
// A conditional inputs validator could pass the missing-bot cases above,
// but must fail this literal expectation. No parameter defaults may appear.
test('registered Bot Markdown guidance does not constrain, complete or validate node input', async ({ page }) => {
  const root = await setup(page), before = inventory(root)
  const bots = path.join(server!.cwd, 'meta-data/bots')
  fs.writeFileSync(path.join(bots, 'known.json'), JSON.stringify({ id: 'declared-inputs', name: '已登记能力', when: '', description: '说明不是校验规则', input_rule: '# 必须填写城市\n这是工作指引，不是必填规则。', output_rule: '' }))
  const botsBefore = inventory(bots)
  await page.getByRole('button', { name: '刷新全部', exact: true }).click()
  await page.getByRole('button', { name: '新增 node', exact: true }).click()
  const content = { ...audit, bot_id: 'declared-inputs', input_message: '' }
  await page.getByLabel('node_id', { exact: true }).fill('open-parameters')
  await page.getByRole('textbox', { name: 'Dock', exact: true }).fill(content.dock)
  await (await openNodeJson(page)).fill(JSON.stringify(nodeContent(content)))
  await page.getByRole('button', { name: '保存 node', exact: true }).click()
  await expect(page.getByRole('form', { name: 'node 编辑', exact: true })).toHaveCount(0)
  await expect(page.getByRole('region', { name: 'node 详情', exact: true }).getByRole('alert')).toHaveCount(0)
  const created = await readMap(page)
  expect(created).toMatchObject({ ...original, nodes: { ...original.nodes, 'open-parameters': content } })
  expect(Object.keys(created.nodes).sort()).toEqual(['B', 'C', 'D', 'open-parameters'])
  const edit = await draft(page, 'open-parameters')
  expect((await save(page, 'open-parameters', { ...content, input_message: JSON.stringify({}) }, edit.revision, false)).ok()).toBe(true)
  const edited = await readMap(page)
  expect(edited).toMatchObject({ ...original, nodes: { ...original.nodes, 'open-parameters': { ...content, input_message: JSON.stringify({}) } } })
  expect(Object.keys(edited.nodes).sort()).toEqual(['B', 'C', 'D', 'open-parameters'])
  expect(inventory(root)['untouched.json']).toBe(before['untouched.json'])
  expect(inventory(bots)).toEqual(botsBefore)
})

// P7 P14 P17: independent malformed inputs must fail for both creation and
// modification, without a single definition byte changing. The page preserves
// raw whitespace rather than replacing a failed draft with parsed JSON.
test('strict node JSON rejects top-level identity, missing fields, wrong types and unknown fields without losing drafts', async ({ page }) => {
  const root = await setup(page, { ...original, nodes: { ...original.nodes, A: audit } }), before = inventory(root)
  const edit = await draft(page, 'A')
  await page.getByRole('region', { name: '节点列表', exact: true }).getByRole('button', { name: '独立审计 A', exact: true }).click()
  await page.getByRole('button', { name: '修改 node', exact: true }).click()
  const id = page.getByLabel('node_id', { exact: true }), json = (await openNodeJson(page))
  const cases = [
    { raw: '  { "title": ', diagnostic: 'JSON' },
    { raw: JSON.stringify({ ...audit, id: 'do-not-override' }), diagnostic: '移除' },
    { raw: JSON.stringify({ ...audit, typo: true }), diagnostic: 'typo' },
    { raw: JSON.stringify({ ...audit, implementation: { type: 'agent' } }), diagnostic: 'implementation' },
    { raw: '[]', diagnostic: '对象' },
    { raw: 'null', diagnostic: '对象' },
  ]
  for (const key of Object.keys(audit)) {
    const missing: Record<string, unknown> = { ...audit }; delete missing[key]
    cases.push({ raw: JSON.stringify(missing), diagnostic: key })
  }
  for (const [key, value] of [['title', null], ['title', 5], ['bot_id', []], ['input_message', []], ['input_message', null], ['dock', 7], ['dock', null], ['blocked_by', null], ['blocked_by', {}], ['blocked_by', [7]]] as const) {
    cases.push({ raw: JSON.stringify({ ...audit, [key]: value }), diagnostic: key })
  }
  for (const item of cases) {
    // Dock validation belongs to its dedicated control; the HTTP contract still
    // rejects malformed full-node dock fields below.
    if (item.diagnostic !== 'dock') {
      let raw = item.raw
      try {
        const value: unknown = JSON.parse(raw)
        if (value !== null && typeof value === 'object' && !Array.isArray(value)) raw = JSON.stringify(nodeContent(value as Record<string, unknown>))
      } catch { /* Keep malformed JSON verbatim. */ }
      await (await openNodeJson(page)).fill(raw)
      await page.getByRole('button', { name: '保存 node', exact: true }).click()
      await expect(page.getByRole('alert').filter({ hasText: item.diagnostic }).first()).toBeVisible()
      await expect(id).toHaveValue('A')
      await expect(json).toHaveValue(raw)
      await expect(page.getByRole('form', { name: 'node 编辑', exact: true })).toBeVisible()
    }
    for (const create of [true, false]) {
      const response = await save(page, create ? 'new-invalid' : 'A', item.raw, edit.revision, create)
      expect(response.ok(), item.raw).toBe(false)
      expect((await response.json()).message).toContain(item.diagnostic)
      expect(inventory(root)).toEqual(before)
    }
  }
  const validEmpty = { title: '', bot_id: '', input_message: JSON.stringify({}), dock: 'unregistered-dock', blocked_by: [] }
  await (await openNodeJson(page)).fill(JSON.stringify(nodeContent(validEmpty)))
  await page.getByRole('button', { name: '保存 node', exact: true }).click()
  await expect(page.getByRole('form', { name: 'node 编辑', exact: true })).toHaveCount(0)
  const edited = await readMap(page)
  expect(edited).toMatchObject({ ...original, nodes: { ...original.nodes, A: validEmpty } })
  expect(Object.keys(edited.nodes).sort()).toEqual(['A', 'B', 'C', 'D'])
})

// P13 P17: overlapping production requests share one actual Map version. A
// check-then-write race would overwrite a winner; global-ID enforcement would
// reject the same ID in a second Map. Neither is an acceptable substitute.
test('same-Map duplicates and concurrent creates are rejected without overwrite while another Map can reuse the ID', async ({ page }) => {
  const root = await setup(page), before = inventory(root)
  await page.getByRole('button', { name: '新增 node', exact: true }).click()
  const raw = '  ' + JSON.stringify(nodeContent(audit), null, 4) + '\n'
  const apiRaw = '  ' + JSON.stringify(audit, null, 4) + '\n'
  await page.getByRole('textbox', { name: 'Dock', exact: true }).fill(audit.dock)
  await (await openNodeJson(page)).fill(raw)
  const initial = await draft(page)
  await page.getByRole('button', { name: '保存 node', exact: true }).click()
  await expect(page.getByRole('alert').filter({ hasText: 'ID 不能为空' })).toBeVisible()
  expect((await save(page, '', apiRaw, initial.revision)).ok()).toBe(false)
  await page.getByLabel('node_id', { exact: true }).fill('B')
  await page.getByRole('button', { name: '保存 node', exact: true }).click()
  await expect(page.getByRole('alert').filter({ hasText: 'ID 已存在' })).toBeVisible()
  await expect(page.getByLabel('node_id', { exact: true })).toHaveValue('B')
  await expect((await openNodeJson(page))).toHaveValue(raw)
  const duplicate = await save(page, 'B', audit, initial.revision)
  expect(duplicate.ok()).toBe(false)
  expect((await duplicate.json()).message).toContain('ID 已存在')
  expect(inventory(root)).toEqual(before)
  page.once('dialog', dialog => dialog.accept())
  await page.getByRole('button', { name: '放弃编辑', exact: true }).click()
  const contenders = [{ ...audit, title: 'first contender' }, { ...audit, title: 'second contender' }]
  const responses = await Promise.all(contenders.map(content => save(page, 'one-local-id', content, initial.revision)))
  expect(responses.filter(response => response.ok())).toHaveLength(1)
  expect(responses.filter(response => !response.ok())).toHaveLength(1)
  expect((await responses.find(response => !response.ok())!.json()).message).toContain('重新加载')
  const expected = contenders[responses[0].ok() ? 0 : 1]
  const winner = await readMap(page)
  expect(winner).toMatchObject({ ...original, nodes: { ...original.nodes, 'one-local-id': expected } })
  expect(Object.keys(winner.nodes).sort()).toEqual(['B', 'C', 'D', 'one-local-id'])
  expect(inventory(root)['untouched.json']).toBe(before['untouched.json'])
  const winnerBytes = inventory(root)['work.JSON']
  const other = await draft(page, null, 'untouched.json')
  expect((await save(page, 'one-local-id', audit, other.revision, true, 'untouched.json')).ok()).toBe(true)
  const otherMap = await readMap(page, 'untouched.json')
  expect(otherMap).toMatchObject({ ...original, nodes: { ...original.nodes, 'one-local-id': audit } })
  expect(Object.keys(otherMap.nodes).sort()).toEqual(['B', 'C', 'D', 'one-local-id'])
  expect(inventory(root)['work.JSON']).toBe(winnerBytes)
})

test('node saves preserve unknown, self and cyclic dependencies until explicitly repaired', async ({ page }) => {
  const root = await setup(page), before = inventory(root)
  const inspect = async () => (await page.request.post(server!.baseURL + '/api/scheduler/maps/work.JSON/check')).json()
  for (const [index, parent] of ['missing', 'A'].entries()) {
    const edit = await draft(page, index ? 'A' : null)
    const response = await save(page, 'A', { ...audit, blocked_by: [parent] }, edit.revision, !index)
    expect(response.ok()).toBe(true)
    expect((await readMap(page)).nodes.A.blocked_by).toEqual([parent])
    expect((await inspect()).issues).toContainEqual(expect.objectContaining({ code: 'dependency-invalid', nodeId: 'A', sources: [parent] }))
  }
  const cycle = await save(page, 'B', { ...original.nodes.B, blocked_by: ['C'] }, (await draft(page, 'B')).revision, false)
  expect(cycle.ok()).toBe(true)
  expect((await inspect()).issues).toContainEqual(expect.objectContaining({ code: 'dependency-cycle', sources: ['B', 'C'] }))
  for (const [id, content] of [['A', audit], ['B', original.nodes.B]] as const) {
    expect((await save(page, id, content, (await draft(page, id)).revision, false)).ok()).toBe(true)
  }
  const edit = await draft(page, 'C')
  const joined = { ...original.nodes.C, blocked_by: ['A', 'B'] }
  expect((await save(page, 'C', joined, edit.revision, false)).ok()).toBe(true)
  const saved = await readMap(page)
  expect(saved).toMatchObject({ ...original, nodes: { ...original.nodes, A: audit, C: joined } })
  expect(Object.keys(saved.nodes).sort()).toEqual(['A', 'B', 'C', 'D'])
  expect(inventory(root)['untouched.json']).toBe(before['untouched.json'])
  const valid = fs.readFileSync(path.join(root, 'work.JSON'), 'utf8')
  const invalidMaps: { value: unknown; diagnostic: string }[] = [
    { value: { ...original, schema_version: 2 }, diagnostic: 'schema_version' },
    { value: { ...original, schema_version: 1.5 }, diagnostic: 'schema_version' },
    { value: { ...original, schema_version: '1' }, diagnostic: 'schema_version' },
    { value: { ...original, unknown_map_field: true }, diagnostic: 'unknown_map_field' },
    { value: { ...original, title: null }, diagnostic: 'title' },
    { value: { ...original, description: [] }, diagnostic: 'description' },
    { value: { ...original, nodes: [] }, diagnostic: 'nodes' },
    { value: { ...original, nodes: { B: ['title', 'bot', {}, []] } }, diagnostic: 'B' },
    { value: { ...original, nodes: { ...original.nodes, D: { ...original.nodes.D, input_message: [] } } }, diagnostic: 'input_message' },
  ]
  for (const key of Object.keys(original)) {
    const missing: Record<string, unknown> = { ...original }; delete missing[key]
    invalidMaps.push({ value: missing, diagnostic: key })
  }
  for (const item of invalidMaps) {
    const raw = JSON.stringify(item.value)
    fs.writeFileSync(path.join(root, 'work.JSON'), raw)
    const invalidBefore = inventory(root)
    const response = await save(page, 'new-node', audit, { file: 'work.JSON', original: raw })
    expect(response.ok()).toBe(false)
    expect((await response.json()).message).toContain(item.diagnostic)
    expect(inventory(root)).toEqual(invalidBefore)
  }
  fs.writeFileSync(path.join(root, 'work.JSON'), valid)
})

// P17 P18: editing A must conflict when a real second page edits B. Also
// exercise external replacement/removal immediately before submit. Comparing
// the whole newer inventory catches overwrites and accidental file recreation.
test('another node or external editor changing the whole Map rejects old drafts without merging or overwriting', async ({ page, context }) => {
  const source = { ...original, nodes: { ...original.nodes, A: audit } }
  const root = await setup(page, source), file = path.join(root, 'work.JSON')
  const raw = '  ' + JSON.stringify({ ...nodeContent(audit), title: 'unsaved first-client A' }, null, 4) + '\n'
  const apiRaw = '  ' + JSON.stringify({ ...audit, title: 'unsaved first-client A' }, null, 4) + '\n'
  for (const mode of ['other-node-client', 'external-change', 'external-remove']) {
    fs.writeFileSync(file, JSON.stringify(source))
    await page.getByRole('button', { name: '刷新全部', exact: true }).click()
    await page.getByRole('region', { name: '节点列表', exact: true }).getByRole('button', { name: '独立审计 A', exact: true }).click()
    await page.getByRole('button', { name: '修改 node', exact: true }).click()
    const stale = await draft(page, 'A')
    await (await openNodeJson(page)).fill(raw)
    if (mode === 'other-node-client') {
      const other = await context.newPage()
      await other.goto(server!.baseURL)
      await other.getByTestId('tab-scheduler').click()
      await other.locator('[data-map-file="work.JSON"]').click()
      await other.getByRole('region', { name: '节点列表', exact: true }).getByRole('button', { name: '保留的工作 B', exact: true }).click()
      await other.getByRole('button', { name: '修改 node', exact: true }).click()
      await (await openNodeJson(other)).fill(JSON.stringify({ ...nodeContent(original.nodes.B), title: 'second-client B' }))
      await other.getByRole('button', { name: '保存 node', exact: true }).click()
      await expect(other.getByRole('form', { name: 'node 编辑', exact: true })).toHaveCount(0)
      const saved = await readMap(page)
      expect(saved).toMatchObject({ ...source, nodes: { ...source.nodes, B: { ...original.nodes.B, title: 'second-client B' } } })
      expect(Object.keys(saved.nodes).sort()).toEqual(['A', 'B', 'C', 'D'])
      await other.close()
    } else if (mode === 'external-change') {
      fs.writeFileSync(file, JSON.stringify({ ...source, nodes: { ...source.nodes, B: { ...original.nodes.B, input_message: JSON.stringify({ external: [null, 19] }) } } }) + '\n')
    } else fs.unlinkSync(file)
    const newer = inventory(root)
    await page.getByRole('button', { name: '保存 node', exact: true }).click()
    await expect(page.getByRole('alert').filter({ hasText: '重新加载' })).toBeVisible()
    await expect(page.getByLabel('node_id', { exact: true })).toHaveValue('A')
    await expect((await openNodeJson(page))).toHaveValue(raw)
    await expect(page.getByRole('form', { name: 'node 编辑', exact: true })).toBeVisible()
    for (const create of [false, true]) {
      const response = await save(page, create ? 'new-stale-node' : 'A', apiRaw, stale.revision, create)
      expect(response.ok()).toBe(false)
      expect((await response.json()).message).toContain('重新加载')
      expect(inventory(root)).toEqual(newer)
    }
    page.once('dialog', dialog => dialog.accept())
    await page.getByRole('button', { name: '放弃编辑', exact: true }).click()
  }
})

// P17 S1/S2: deny actual file creation in the owned directory, leaving the
// real parser, conflict checks and persistence path exercised. Both create and
// edit retain exact raw drafts and succeed only after the denial is removed.
test('filesystem write failures keep node identity and raw JSON without changing definitions or reporting success', async ({ page }) => {
  const root = await setup(page)
  const user = execFileSync('whoami.exe', [], { encoding: 'utf8' }).trim()
  for (const create of [true, false]) {
    const before = inventory(root), current = await draft(page, create ? null : 'write-denied')
    await page.getByRole('button', { name: create ? '新增 node' : '修改 node', exact: true }).click()
    if (create) await page.getByLabel('node_id', { exact: true }).fill('write-denied')
    const content = { ...audit, title: create ? 'create after retry' : 'edit after retry' }
    const raw = '  ' + JSON.stringify(nodeContent(content), null, 4) + '\n'
    const apiRaw = '  ' + JSON.stringify(content, null, 4) + '\n'
    if (create) await page.getByRole('textbox', { name: 'Dock', exact: true }).fill(content.dock)
    await (await openNodeJson(page)).fill(raw)
    try {
      execFileSync('icacls.exe', [root, '/deny', `${user}:(WD)`])
      await page.getByRole('button', { name: '保存 node', exact: true }).click()
      await expect(page.getByRole('alert').filter({ hasText: '写入失败' })).toBeVisible()
      await expect(page.getByLabel('node_id', { exact: true })).toHaveValue('write-denied')
      await expect((await openNodeJson(page))).toHaveValue(raw)
      await expect(page.getByRole('form', { name: 'node 编辑', exact: true })).toBeVisible()
      const response = await save(page, 'write-denied', apiRaw, current.revision, create)
      expect(response.ok()).toBe(false)
      expect((await response.json()).message).toContain('写入失败')
      expect(inventory(root)).toEqual(before)
    } finally { execFileSync('icacls.exe', [root, '/remove:d', user]) }
    await page.getByRole('button', { name: '保存 node', exact: true }).click()
    await expect(page.getByRole('form', { name: 'node 编辑', exact: true })).toHaveCount(0)
    const saved = await readMap(page)
    expect(saved).toMatchObject({ ...original, nodes: { ...original.nodes, 'write-denied': content } })
    expect(Object.keys(saved.nodes).sort()).toEqual(['B', 'C', 'D', 'write-denied'])
    expect(inventory(root)['untouched.json']).toBe(before['untouched.json'])
  }
})

// P19 S1: cancel each actual exit and then accept the same exit. Native
// beforeunload is verified by behavior/type only. Both create and edit use the
// real shared guard; edit also runs at the narrow delivered viewport.
test('modified node drafts confirm return, Map and page switches, application refresh and native browser refresh', async ({ page }) => {
  const root = await setup(page), before = inventory(root)
  const raw = '  ' + JSON.stringify(nodeContent(audit), null, 3) + '\n'
  for (const create of [true, false]) {
    await page.setViewportSize({ width: create ? 1280 : 390, height: create ? 900 : 844 })
    if (!create) await expect(page.getByRole('button', { name: '展开导航' })).toBeVisible()
    for (const action of ['map', 'file', 'bot-tab', 'refresh', 'tab', 'keyboard-tab', 'server', 'browser']) {
      if (await page.getByTestId('server-back').isVisible()) await page.getByTestId('server-back').click()
      await clickMainTab(page, 'scheduler')
      const back = page.getByRole('button', { name: '返回 Map', exact: true })
      if (await back.isVisible()) await back.click()
      await showMapDirectory(page)
      await page.locator('[data-map-file="work.JSON"]').click()
      if (!create) await showMapNodes(page)
      if (!create) await page.getByRole('region', { name: '节点列表', exact: true }).getByRole('button', { name: '保留的工作 B', exact: true }).click()
      await page.getByRole('button', { name: create ? '新增 node' : '修改 node', exact: true }).click()
      if (create) {
        await page.getByLabel('node_id', { exact: true }).fill('navigation-draft')
        await page.getByRole('textbox', { name: 'Dock', exact: true }).fill(audit.dock)
      }
      await (await openNodeJson(page)).fill(raw)
      if (action === 'browser') {
        const browserPage = await page.context().newCDPSession(page)
        const cancelled = page.waitForEvent('dialog'), reload = browserPage.send('Page.reload')
        const dialog = await cancelled
        expect(dialog.type()).toBe('beforeunload')
        await dialog.dismiss(); await reload
        await expect((await openNodeJson(page))).toHaveValue(raw)
        await expect(page.getByLabel('node_id', { exact: true })).toHaveValue(create ? 'navigation-draft' : 'B')
        const accepted = page.waitForEvent('dialog'), loaded = page.reload()
        const acceptedDialog = await accepted
        expect(acceptedDialog.type()).toBe('beforeunload')
        await acceptedDialog.accept(); await loaded
        await expect(page.getByTestId('tab-tasks')).toHaveAttribute('aria-selected', 'true')
        await browserPage.detach()
      } else {
        const exit = async () => {
          if (action === 'file' || action === 'refresh') await showMapDirectory(page)
          if (action === 'keyboard-tab') { await page.getByTestId('tab-scheduler').focus(); await page.keyboard.press('Home') }
          else if (action === 'tab') await page.getByTestId('tab-console').click()
          else if (action === 'server') await page.getByTestId('server-button').click()
          else if (action === 'bot-tab') await clickMainTab(page, 'bot')
          else if (action === 'file') await page.locator('[data-map-file="untouched.json"]').click()
          else await page.getByRole('button', { name: ({ map: '返回 Map', refresh: '刷新全部' } as Record<string, string>)[action], exact: true }).click()
        }
        page.once('dialog', dialog => { expect(dialog.type()).toBe('confirm'); return dialog.dismiss() })
        await exit()
        if (!create && action === 'bot-tab') {
          await page.keyboard.press('Escape')
          await expect(page.getByRole('tab', { name: 'bot', exact: true })).toHaveCount(0)
        }
        await expect(page.getByLabel('node_id', { exact: true })).toHaveValue(create ? 'navigation-draft' : 'B')
        await expect((await openNodeJson(page))).toHaveValue(raw)
        page.once('dialog', dialog => { expect(dialog.type()).toBe('confirm'); return dialog.accept() })
        await exit()
        await expect(page.getByRole('form', { name: 'node 编辑', exact: true })).toHaveCount(0)
        if (action === 'file') await expect(page.locator('[data-map-file="untouched.json"]')).toHaveAttribute('aria-pressed', 'true')
        else if (action === 'bot-tab') await expect(page.getByRole('region', { name: '共享 Bot 列表', exact: true })).toBeVisible()
        else if (action === 'tab') await expect(page.getByTestId('tab-console')).toHaveAttribute('aria-selected', 'true')
        else if (action === 'keyboard-tab') await expect(page.getByTestId('tab-tasks')).toHaveAttribute('aria-selected', 'true')
        else if (action === 'server') await expect(page.getByTestId('server-page')).toBeVisible()
        else await expect(page.getByRole('region', { name: 'Map 预览', exact: true })).toBeVisible()
      }
      expect(inventory(root)).toEqual(before)
    }
  }
})
