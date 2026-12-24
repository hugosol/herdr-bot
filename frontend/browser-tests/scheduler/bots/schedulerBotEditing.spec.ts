import fs from 'node:fs'
import { execFileSync } from 'node:child_process'
import path from 'node:path'
import { expect, test, type Page } from '@playwright/test'
import { registerAgent, startServer, type E2EServer } from '../../support/support'

let server: E2EServer | null = null
test.afterEach(async () => { await server?.cleanup(); server = null })
const content = { name: '人工审计', when: '', description: '只核对账目，不查询天气', input_rule: '已授权账目', output_rule: '差异报告' }
async function open(page: Page) {
  await page.goto(server!.baseURL)
  await page.getByTestId('tab-scheduler').click()
  await page.getByTestId('tab-bot').click()
}
const inventory = (root: string) => Object.fromEntries(fs.readdirSync(root).sort().map(name => [name, fs.readFileSync(path.join(root, name), 'utf8')]))

// S1/S2 P1 P6 P8 P9 P11 P28: opening/cancelling a starter draft must
// not install it; saving independently supplied content must reach the real
// file and latest preview.
test('empty bot list creates an independent-ID editable bundled draft and persists only on save', async ({ page }) => {
  server = await startServer({ herdr: {}, separateCwd: true })
  const root = path.join(server.cwd, 'meta-data/bots')
  const maps = path.join(server.cwd, 'meta-data/workflow-maps')
  fs.mkdirSync(root, { recursive: true })
  fs.mkdirSync(maps, { recursive: true })
  const mapBefore = inventory(maps)
  await open(page)
  expect(mapBefore).toEqual({})
  expect(inventory(root)).toEqual({})
  await page.getByRole('button', { name: '新增 Bot', exact: true }).click()
  const id = page.getByLabel('Bot ID', { exact: true })
  const json = page.getByLabel('Bot 内容 JSON', { exact: true })
  await expect(id).toHaveValue('')
  await expect(page.getByRole('checkbox', { name: '对 chief 可见（visible）', exact: true })).toBeChecked()
  expect(inventory(root)).toEqual({})
  await page.getByRole('button', { name: '取消编辑', exact: true }).click()
  expect(inventory(root)).toEqual({})
  expect(inventory(maps)).toEqual(mapBefore)
  fs.writeFileSync(path.join(root, 'sentinel.json'), 'do not overwrite\n')
  await page.getByRole('button', { name: '新增 Bot', exact: true }).click()
  await id.fill('../outside:weather\\id')
  await json.fill(JSON.stringify(content, null, 2))
  page.once('dialog', dialog => {
    expect(dialog.message()).toContain('放弃尚未保存的 Bot 修改')
    return dialog.dismiss()
  })
  await page.getByRole('button', { name: '取消编辑', exact: true }).click()
  await expect(id).toHaveValue('../outside:weather\\id')
  await expect(json).toHaveValue(JSON.stringify(content, null, 2))
  expect(inventory(root)).toEqual({ 'sentinel.json': 'do not overwrite\n' })
  await page.getByRole('button', { name: '保存 Bot', exact: true }).click()
  const preview = page.getByRole('region', { name: 'Bot 预览', exact: true })
  await expect(preview).toContainText('../outside:weather\\id')
  await expect(preview).toContainText('只核对账目，不查询天气')
  const response = await page.request.get(`${server.baseURL}/api/scheduler/bots`)
  const expected = { ...content, id: '../outside:weather\\id', visible: true }
  expect((await response.json()).bots).toEqual([expected])
  const files = inventory(root)
  expect(files['sentinel.json']).toBe('do not overwrite\n')
  const created = Object.keys(files).filter(name => name !== 'sentinel.json')
  expect(created).toHaveLength(1)
  expect(created[0]).toMatch(/^bot-[a-zA-Z0-9-]+\.json$/)
  expect(JSON.parse(files[created[0]])).toEqual(expected)
  expect(fs.existsSync(path.join(server.cwd, 'outside:weather\\id'))).toBe(false)
  expect(inventory(maps)).toEqual(mapBefore)
  expect(server.herdrCalls()).toEqual([])
})

test('chief visibility toggles, persists on reload, and never removes the Bot from management', async ({ page }, info) => {
  server = await startServer({ separateCwd: true })
  const id = 'chief-visibility'
  const root = path.join(server.cwd, 'meta-data/bots')
  fs.mkdirSync(root, { recursive: true })
  const file = path.join(root, 'legacy.json')
  fs.writeFileSync(file, JSON.stringify({ ...content, id }))
  const list = page.getByRole('region', { name: '共享 Bot 列表', exact: true })
  const toggle = page.getByRole('button', { name: '对 chief 可见（visible）', exact: true })
  const form = page.getByRole('form', { name: 'Bot 编辑', exact: true })
  const colors: string[] = []
  for (const visible of [false, true]) {
    await open(page)
    if (visible) {
      await expect(list.getByRole('status')).toHaveText('显示 0 / 1 个 Bot')
      await list.getByRole('button', { name: '清除筛选' }).click()
    }
    await expect(list.getByRole('status')).toHaveText('显示 1 / 1 个 Bot')
    await list.getByRole('button', { name: `人工审计 · ${id}`, exact: true }).click()
    await expect(toggle).toHaveAttribute('aria-pressed', String(!visible))
    await toggle.click()
    await expect(toggle).toHaveAttribute('aria-pressed', String(visible))
    await expect(form).toHaveCount(0)
    colors.push(await toggle.locator('span').first().evaluate(element => getComputedStyle(element).backgroundColor))
    await page.screenshot({ path: info.outputPath(`visible-${visible}.png`), fullPage: true })
    const catalog = await page.request.get(`${server.baseURL}/api/scheduler/bots`)
    expect(catalog.ok()).toBe(true)
    expect(await catalog.json()).toEqual({ bots: [{ ...content, id, visible }] })
    expect(JSON.parse(fs.readFileSync(file, 'utf8'))).toEqual({ ...content, id, visible })
  }
  await open(page)
  await list.getByRole('button', { name: `人工审计 · ${id}`, exact: true }).click()
  await page.getByRole('button', { name: '编辑 Bot', exact: true }).click()
  await expect(page.getByRole('checkbox', { name: '对 chief 可见（visible）', exact: true })).toBeChecked()
  expect(colors[0]).not.toBe(colors[1])
})

test('Bot editing keeps both actions fully visible and leaves grouping in the preview', async ({ page }, info) => {
  server = await startServer({ separateCwd: true })
  const root = path.join(server.cwd, 'meta-data/bots')
  fs.mkdirSync(root, { recursive: true })
  fs.writeFileSync(path.join(root, 'audit.json'), JSON.stringify({ ...content, id: 'audit', group: '审计' }))
  await open(page)
  await page.getByRole('button', { name: '人工审计 · audit', exact: true }).click()
  for (const viewport of [{ width: 1280, height: 720 }, { width: 390, height: 844 }]) {
    await page.setViewportSize(viewport)
    const group = page.getByRole('button', { name: 'group：人工审计（审计）' })
    await expect(group).toBeVisible()
    await page.getByRole('button', { name: '编辑 Bot', exact: true }).click()
    const form = page.getByRole('form', { name: 'Bot 编辑' })
    await expect(form).toBeVisible()
    await expect(group).toHaveCount(0)
    await expect(page.getByRole('button', { name: '← 返回 Bot 列表' })).toBeInViewport({ ratio: 1 })
    const save = form.getByRole('button', { name: '保存 Bot' })
    const cancel = form.getByRole('button', { name: '取消编辑' })
    await expect(save).toBeInViewport({ ratio: 1 })
    await expect(cancel).toBeInViewport({ ratio: 1 })
    await page.screenshot({ path: info.outputPath(`bot-edit-${viewport.width}.png`) })
    await form.getByLabel('Bot 内容 JSON').focus()
    await expect(save).toBeInViewport({ ratio: 1 })
    await expect(cancel).toBeInViewport({ ratio: 1 })
    await cancel.click()
    await expect(group).toBeVisible()
  }
})

// P6 P10 P12 P28: this non-weather definition has no sample inputs. A merge
// with the starter or a filename derived from identity would fail the literal
// editor and file-location observations.
test('editing loads only real content, keeps immutable identity and original filename, and previews the saved result', async ({ page }) => {
  server = await startServer({ separateCwd: true })
  const root = path.join(server.cwd, 'meta-data/bots')
  fs.mkdirSync(root, { recursive: true })
  const file = path.join(root, 'personal-filename.JSON')
  fs.writeFileSync(file, JSON.stringify({ ...content, id: 'audit-only' }))
  await open(page)
  await page.getByRole('button', { name: '人工审计 · audit-only', exact: true }).click()
  await page.getByRole('button', { name: '编辑 Bot', exact: true }).click()
  const id = page.getByLabel('Bot ID', { exact: true })
  await expect(id).toHaveValue('audit-only')
  await expect(id).toHaveAttribute('readonly', '')
  const json = page.getByLabel('Bot 内容 JSON', { exact: true })
  expect(JSON.parse(await json.inputValue())).toEqual(content)
  const updated = { name: '', when: '按需核对', description: '审计新版本', input_rule: '原始凭据', output_rule: '独立核对意见', visible: true }
  await json.fill(JSON.stringify(updated))
  await page.getByRole('button', { name: '保存 Bot', exact: true }).click()
  await expect(page.getByRole('region', { name: 'Bot 预览', exact: true })).toContainText('审计新版本')
  expect(inventory(root)).toEqual({ 'personal-filename.JSON': expect.any(String) })
  expect(JSON.parse(fs.readFileSync(file, 'utf8'))).toEqual({ ...updated, id: 'audit-only' })
  const response = await page.request.post(`${server.baseURL}/api/scheduler/bots/edit`, { data: { id: 'audit-only' } })
  expect(response.status()).toBe(200)
  expect(await response.json()).toMatchObject({ id: 'audit-only', content: updated, revision: { file: 'personal-filename.JSON' } })
  await open(page)
  const entry = page.getByRole('button', { name: '· audit-only', exact: true })
  await expect(entry).toHaveText('audit-only')
  await entry.click()
  const preview = page.getByRole('region', { name: 'Bot 预览', exact: true })
  for (const field of ['when', 'description', 'input_rule', 'output_rule'] as const) {
    const section = preview.getByRole('region', { name: field, exact: true })
    await expect(section).toBeVisible()
    await expect(section).toHaveText(updated[field])
  }
})

// P7 P14 P17 S1/S2: independent malformed examples must fail without changing
// any byte, and the real page must retain the exact (not reformatted) draft.
// A server that accepts positional implementation arrays violates object types.
test('invalid bot content cannot bypass validation and keeps the original ID and raw draft', async ({ page }) => {
  server = await startServer({ separateCwd: true })
  const root = path.join(server.cwd, 'meta-data/bots')
  fs.mkdirSync(root, { recursive: true })
  fs.writeFileSync(path.join(root, 'preserve-existing.json'), JSON.stringify({ ...content, id: 'invalid-candidate' }) + '\n')
  await open(page)
  const before = inventory(root)
  await page.getByRole('button', { name: '人工审计 · invalid-candidate', exact: true }).click()
  await page.getByRole('button', { name: '编辑 Bot', exact: true }).click()
  const edit = await (await page.request.post(`${server.baseURL}/api/scheduler/bots/edit`, { data: { id: 'invalid-candidate' } })).json()
  const id = page.getByLabel('Bot ID', { exact: true }), json = page.getByLabel('Bot 内容 JSON', { exact: true })
  const cases: { raw: string; diagnostic: string }[] = [
    { raw: '{ "name": ', diagnostic: 'JSON' },
    { raw: JSON.stringify({ ...content, id: 'silent-override' }), diagnostic: '移除' },
    { raw: JSON.stringify({ ...content, schema_version: 8 }), diagnostic: 'schema_version' },
    { raw: JSON.stringify({ ...content, schema_version: 1.5 }), diagnostic: 'schema_version' },
    { raw: JSON.stringify({ ...content, typo: true }), diagnostic: 'typo' },
    { raw: JSON.stringify({ ...content, plan_guide: 'old' }), diagnostic: 'plan_guide' },
    { raw: JSON.stringify({ ...content, node_guide: 'old' }), diagnostic: 'node_guide' },
    { raw: JSON.stringify({ ...content, script: '../outside.ts' }), diagnostic: 'script' },
    { raw: JSON.stringify({ ...content, script: 'tools/worker.ts', map_file: 'work.json' }), diagnostic: '互斥' },
    { raw: JSON.stringify({ ...content, implementation: { type: 'shell' } }), diagnostic: 'implementation' },
    { raw: JSON.stringify({ ...content, implementation: { type: 'agent', command: 'no' } }), diagnostic: 'implementation' },
    { raw: JSON.stringify({ ...content, implementation: ['agent'] }), diagnostic: 'implementation' },
    { raw: '[]', diagnostic: '对象' },
  ]
  for (const key of Object.keys(content)) {
    const missing: Record<string, unknown> = { ...content }; delete missing[key]
    cases.push({ raw: JSON.stringify(missing), diagnostic: key })
  }
  for (const [key, value] of [['name', null], ['when', 4], ['description', []], ['input_rule', {}], ['output_rule', null], ['task_id', 2]] as const) {
    cases.push({ raw: JSON.stringify({ ...content, [key]: value }), diagnostic: key })
  }
  for (const item of cases) {
    await json.fill(item.raw)
    await page.getByRole('button', { name: '保存 Bot', exact: true }).click()
    await expect(page.getByRole('alert')).toContainText(item.diagnostic)
    await expect(id).toHaveValue('invalid-candidate')
    await expect(json).toHaveValue(item.raw)
    await expect(page.getByRole('region', { name: 'Bot 预览', exact: true })).toHaveCount(0)
    for (const revision of [null, edit.revision]) {
      const response = await page.request.post(`${server.baseURL}/api/scheduler/bots/save`, { data: { id: 'invalid-candidate', content: item.raw, revision } })
      expect(response.ok(), item.raw).toBe(false)
      expect((await response.json()).message).toContain(item.diagnostic)
      expect(inventory(root)).toEqual(before)
    }
  }
  const validEmpty = { name: '', when: '', description: '', input_rule: '', output_rule: '' }
  await json.fill(JSON.stringify(validEmpty))
  await page.getByRole('button', { name: '保存 Bot', exact: true }).click()
  await expect(page.getByRole('region', { name: 'Bot 预览', exact: true })).toContainText('invalid-candidate')
  expect((await (await page.request.get(`${server.baseURL}/api/scheduler/bots`)).json()).bots).toEqual([{ ...validEmpty, id: 'invalid-candidate', visible: true }])
})

test('Bot save rejects legacy title fields and reads back only the name contract', async ({ request }) => {
  server = await startServer({ separateCwd: true })
  const initial = await request.get(`${server.baseURL}/api/scheduler/bots`)
  expect(initial.status()).toBe(200)
  const root = path.join(server.cwd, 'meta-data/bots')
  const before = inventory(root)
  const { name, ...withoutName } = content
  const legacy = { ...withoutName, title: name }
  for (const candidate of [legacy, { ...content, title: 'Not a runtime alias' }]) {
    const response = await request.post(`${server.baseURL}/api/scheduler/bots/save`, {
      data: { id: 'name-contract', content: JSON.stringify(candidate), revision: null },
    })
    expect(response.ok()).toBe(false)
    expect(inventory(root)).toEqual(before)
  }
  const response = await request.post(`${server.baseURL}/api/scheduler/bots/save`, {
    data: { id: 'name-contract', content: JSON.stringify(content), revision: null },
  })
  expect(response.ok()).toBe(true)
  const expected = { ...content, id: 'name-contract', visible: true }
  expect(await response.json()).toEqual(expected)
  const catalog = await request.get(`${server.baseURL}/api/scheduler/bots`)
  expect((await catalog.json()).bots).toEqual([expected])
  const draft = await request.post(`${server.baseURL}/api/scheduler/bots/edit`, { data: { id: 'name-contract' } })
  const saved = await draft.json()
  expect(saved.content).toEqual({ ...content, visible: true })
  expect(JSON.parse(fs.readFileSync(path.join(root, saved.revision.file), 'utf8'))).toEqual(expected)
})

// Transport failures happen after the real backend has handled each request;
// neither test invents a successful write or a replacement catalog.
test('confirmed Bot save ends the draft even when catalog delivery fails, and explicit refresh recovers', async ({ page }) => {
  server = await startServer({ separateCwd: true })
  await open(page)
  await page.getByRole('button', { name: '新增 Bot', exact: true }).click()
  await page.getByLabel('Bot ID', { exact: true }).fill('saved-before-refresh-failure')
  const saved = { ...content, name: '目录恢复后可见', description: '真实提交后的独立内容', visible: true }
  await page.getByLabel('Bot 内容 JSON', { exact: true }).fill(JSON.stringify(saved))
  await page.route('**/api/scheduler/bots', async route => {
    const response = await route.fetch()
    expect(response.ok()).toBe(true)
    await route.abort('failed')
  }, { times: 1 })
  await page.getByRole('button', { name: '保存 Bot', exact: true }).click()
  await expect(page.getByRole('form', { name: 'Bot 编辑', exact: true })).toHaveCount(0)
  await expect(page.getByRole('alert')).toContainText(/已保存/)
  await expect(page.getByRole('alert')).toContainText(/刷新/)
  await expect(page.getByRole('region', { name: 'Bot 预览', exact: true })).toContainText(saved.description)
  const catalog = await page.request.get(`${server.baseURL}/api/scheduler/bots`)
  expect((await catalog.json()).bots).toEqual([{ ...saved, id: 'saved-before-refresh-failure' }])
  await page.getByRole('button', { name: '刷新全部', exact: true }).click()
  const listing = page.getByRole('region', { name: '共享 Bot 列表', exact: true })
  await expect(listing.getByRole('button', { name: '目录恢复后可见 · saved-before-refresh-failure', exact: true })).toBeVisible()
  await expect(page.getByRole('alert')).toHaveCount(0)
  await listing.getByRole('button', { name: '目录恢复后可见 · saved-before-refresh-failure', exact: true }).click()
  await expect(page.getByRole('region', { name: 'Bot 预览', exact: true })).toContainText(saved.description)
})

test('a committed Bot save whose response is lost retains the exact draft and reports an unconfirmed result', async ({ page }) => {
  server = await startServer({ separateCwd: true })
  await open(page)
  await page.getByRole('button', { name: '新增 Bot', exact: true }).click()
  const id = 'committed-without-response'
  const raw = '\n' + JSON.stringify({ ...content, description: '响应丢失但文件已提交', visible: true }, null, 3) + '\n'
  await page.getByLabel('Bot ID', { exact: true }).fill(id)
  await page.getByLabel('Bot 内容 JSON', { exact: true }).fill(raw)
  await page.route('**/api/scheduler/bots/save', async route => {
    const response = await route.fetch()
    expect(response.ok()).toBe(true)
    await route.abort('failed')
  }, { times: 1 })
  await page.getByRole('button', { name: '保存 Bot', exact: true }).click()
  await expect(page.getByRole('alert')).toContainText(/无法确认|结果.*未知/)
  await expect(page.getByRole('alert')).toContainText(/核实/)
  await expect(page.getByLabel('Bot ID', { exact: true })).toHaveValue(id)
  await expect(page.getByLabel('Bot 内容 JSON', { exact: true })).toHaveValue(raw)
  const persisted = await page.request.post(`${server.baseURL}/api/scheduler/bots/edit`, { data: { id } })
  expect(persisted.ok()).toBe(true)
  expect((await persisted.json()).content).toEqual(JSON.parse(raw))
  const root = path.join(server.cwd, 'meta-data/bots')
  const stored = Object.values(inventory(root)).map(bytes => JSON.parse(bytes))
  expect(stored).toEqual([{ ...JSON.parse(raw), id }])
})

// P13 P17 S1/S2: actual overlapping HTTP creates of the same global identity
// must have one winner. Existing and ambiguous targets cannot be overwritten.
test('global duplicate and concurrent same-ID creation reject without overwriting definitions or drafts', async ({ page }) => {
  server = await startServer({ separateCwd: true })
  await open(page)
  const root = path.join(server.cwd, 'meta-data/bots')
  const requests = await Promise.all(['first contender', 'second contender'].map(description => page.request.post(`${server!.baseURL}/api/scheduler/bots/save`, {
    data: { id: 'one-global-id', content: JSON.stringify({ ...content, description }), revision: null },
  })))
  expect(requests.filter(response => response.ok())).toHaveLength(1)
  expect(requests.filter(response => !response.ok())).toHaveLength(1)
  const loser = requests.find(response => !response.ok())!
  expect((await loser.json()).message).toContain('ID 已存在')
  const winner = await requests.find(response => response.ok())!.json()
  expect(['first contender', 'second contender']).toContain(winner.description)
  const before = inventory(root)
  expect(Object.keys(before)).toHaveLength(1)
  expect(JSON.parse(Object.values(before)[0])).toEqual(winner)
  await page.getByRole('button', { name: '新增 Bot', exact: true }).click()
  const raw = '  ' + JSON.stringify(content) + '\n'
  await page.getByLabel('Bot ID', { exact: true }).fill('one-global-id')
  await page.getByLabel('Bot 内容 JSON', { exact: true }).fill(raw)
  await page.getByRole('button', { name: '保存 Bot', exact: true }).click()
  await expect(page.getByRole('alert')).toContainText('ID 已存在')
  await expect(page.getByLabel('Bot ID', { exact: true })).toHaveValue('one-global-id')
  await expect(page.getByLabel('Bot 内容 JSON', { exact: true })).toHaveValue(raw)
  expect(inventory(root)).toEqual(before)
  const edit = await (await page.request.post(`${server.baseURL}/api/scheduler/bots/edit`, { data: { id: 'one-global-id' } })).json()
  fs.writeFileSync(path.join(root, 'ambiguous.json'), JSON.stringify({ ...content, id: 'one-global-id' }))
  const ambiguous = inventory(root)
  for (const endpoint of ['edit', 'save']) {
    const response = await page.request.post(`${server.baseURL}/api/scheduler/bots/${endpoint}`, { data: endpoint === 'edit' ? { id: 'one-global-id' } : { id: 'one-global-id', content: JSON.stringify(content), revision: edit.revision } })
    expect(response.ok()).toBe(false)
    expect((await response.json()).message).toContain('ID 冲突')
    expect(inventory(root)).toEqual(ambiguous)
  }
})

// P18 P17 S1/S2: opening the actual editor captures an old version. A second
// page, an external writer, and an external removal each invalidate that exact
// version. Re-reading only at save without comparing would overwrite newer data.
test('two clients and external modification or removal reject stale bot drafts and require reload', async ({ page, context }) => {
  server = await startServer({ separateCwd: true })
  const root = path.join(server.cwd, 'meta-data/bots')
  fs.mkdirSync(root, { recursive: true })
  const file = path.join(root, 'original.json')
  const raw = '\n' + JSON.stringify({ ...content, description: '旧页面的未保存修改' }, null, 3) + '\n'
  for (const mode of ['second-client', 'external-change', 'external-remove']) {
    fs.writeFileSync(file, JSON.stringify({ ...content, id: 'revision-id' }))
    await open(page)
    await page.getByRole('button', { name: '人工审计 · revision-id', exact: true }).click()
    await page.getByRole('button', { name: '编辑 Bot', exact: true }).click()
    await expect(page.getByLabel('Bot ID', { exact: true })).toHaveValue('revision-id')
    const edit = await (await page.request.post(`${server.baseURL}/api/scheduler/bots/edit`, { data: { id: 'revision-id' } })).json()
    await page.getByLabel('Bot 内容 JSON', { exact: true }).fill(raw)
    if (mode === 'second-client') {
      const other = await context.newPage()
      await open(other)
      await other.getByRole('button', { name: '人工审计 · revision-id', exact: true }).click()
      await other.getByRole('button', { name: '编辑 Bot', exact: true }).click()
      await other.getByLabel('Bot 内容 JSON', { exact: true }).fill(JSON.stringify({ ...content, description: '第二客户端的新版本' }))
      await other.getByRole('button', { name: '保存 Bot', exact: true }).click()
      await expect(other.getByRole('region', { name: 'Bot 预览', exact: true })).toContainText('第二客户端的新版本')
      await other.close()
    } else if (mode === 'external-change') {
      fs.writeFileSync(file, JSON.stringify({ ...content, id: 'revision-id', description: '外部编辑器的新版本' }) + '\n')
    } else fs.unlinkSync(file)
    const newer = inventory(root)
    await page.getByRole('button', { name: '保存 Bot', exact: true }).click()
    await expect(page.getByRole('alert')).toContainText('重新加载')
    await expect(page.getByLabel('Bot ID', { exact: true })).toHaveValue('revision-id')
    await expect(page.getByLabel('Bot 内容 JSON', { exact: true })).toHaveValue(raw)
    await expect(page.getByRole('region', { name: 'Bot 预览', exact: true })).toHaveCount(0)
    const stale = await page.request.post(`${server.baseURL}/api/scheduler/bots/save`, { data: { id: 'revision-id', content: raw, revision: edit.revision } })
    expect(stale.ok()).toBe(false)
    expect((await stale.json()).message).toContain('重新加载')
    expect(inventory(root)).toEqual(newer)
    page.once('dialog', dialog => dialog.accept())
    await page.getByRole('button', { name: '取消编辑', exact: true }).click()
  }
})

// P17: deny actual directory file creation, leaving real validation/commit in
// the path. A fetch mock cannot prove that a failed write preserves definitions.
test('a controlled filesystem write failure preserves the ID and raw JSON until retry succeeds', async ({ page }) => {
  server = await startServer({ separateCwd: true })
  await open(page)
  await page.getByRole('button', { name: '新增 Bot', exact: true }).click()
  const root = path.join(server.cwd, 'meta-data/bots'), before = inventory(root)
  const raw = '  ' + JSON.stringify(content, null, 4) + '\n'
  await page.getByLabel('Bot ID', { exact: true }).fill('write-denied')
  await page.getByLabel('Bot 内容 JSON', { exact: true }).fill(raw)
  const user = execFileSync('whoami.exe', [], { encoding: 'utf8' }).trim()
  try {
    execFileSync('icacls.exe', [root, '/deny', `${user}:(WD)`])
    await page.getByRole('button', { name: '保存 Bot', exact: true }).click()
    await expect(page.getByRole('alert')).toContainText('写入失败')
    await expect(page.getByLabel('Bot ID', { exact: true })).toHaveValue('write-denied')
    await expect(page.getByLabel('Bot 内容 JSON', { exact: true })).toHaveValue(raw)
    await expect(page.getByRole('region', { name: 'Bot 预览', exact: true })).toHaveCount(0)
    const response = await page.request.post(`${server.baseURL}/api/scheduler/bots/save`, { data: { id: 'write-denied', content: raw, revision: null } })
    expect(response.ok()).toBe(false)
    expect((await response.json()).message).toContain('写入失败')
    expect(inventory(root)).toEqual(before)
  } finally { execFileSync('icacls.exe', [root, '/remove:d', user]) }
  await page.getByRole('button', { name: '保存 Bot', exact: true }).click()
  await expect(page.getByRole('region', { name: 'Bot 预览', exact: true })).toContainText('write-denied')
})

// P19 S1: every real exit first cancels (same exact draft), then confirms
// (original action runs). Native beforeunload is asserted by type, never text.
test('modified bot drafts confirm bot selection, return, tab and server navigation, app refresh and browser refresh', async ({ page }) => {
  server = await startServer({ separateCwd: true })
  const root = path.join(server.cwd, 'meta-data/bots')
  fs.mkdirSync(root, { recursive: true })
  fs.writeFileSync(path.join(root, 'navigation-target.json'), JSON.stringify({ ...content, id: 'navigation-target', name: '切换目标能力' }))
  await open(page)
  const before = inventory(root)
  const raw = JSON.stringify(content, null, 3)
  const { agentId } = await registerAgent(server, 'navigation-agent', { harness: 'omp', cwd: server.cwd, sessionName: '导航目标会话' })
  for (const action of ['map', 'list', 'return', 'refresh', 'tab', 'keyboard-tab', 'hash', 'server']) {
    if (await page.getByTestId('server-back').isVisible()) await page.getByTestId('server-back').click()
    await page.getByTestId('tab-scheduler').click()
    await page.getByTestId('tab-bot').click()
    await page.getByRole('button', { name: '新增 Bot', exact: true }).click()
    await page.getByLabel('Bot ID', { exact: true }).fill('unsaved-identity')
    await page.getByLabel('Bot 内容 JSON', { exact: true }).fill(raw)
    await expect(page.getByTestId('tab-bot')).toHaveAttribute('aria-selected', 'true')
    if (action === 'map') {
      const url = page.url()
      const desktop = page.viewportSize()!
      await page.setViewportSize({ width: 900, height: desktop.height })
      await expect(page.getByRole('button', { name: '切换目标能力 · navigation-target', exact: true })).toBeHidden()
      await expect(page.getByRole('button', { name: '← 返回 Bot 列表', exact: true })).toBeVisible()
      const menu = page.getByRole('button', { name: '展开导航' })
      await menu.click()
      await expect(page.getByRole('tab', { name: 'bot', exact: true })).toBeFocused()
      await page.keyboard.press('Escape')
      await expect(menu).toBeFocused()
      await expect(page.getByLabel('Bot 内容 JSON', { exact: true })).toHaveValue(raw)
      await page.setViewportSize(desktop)
      await expect(page.getByRole('tab', { name: 'console', exact: true })).toBeVisible()
      await expect(page.getByLabel('Bot 内容 JSON', { exact: true })).toHaveValue(raw)
      expect(page.url()).toBe(url)
      await expect(page.getByTestId('tab-bot')).toHaveAttribute('aria-selected', 'true')
    }
    const priorHash = new URL(page.url()).hash
    const listing = page.getByRole('region', { name: '共享 Bot 列表', exact: true })
    const destination = listing.getByRole('button', { name: '切换目标能力 · navigation-target', exact: true })
    await expect(listing).toBeVisible()
    await expect(destination).toBeEnabled()
    const exit = async () => {
      if (action === 'keyboard-tab') {
        await page.getByTestId('tab-scheduler').focus()
        await page.keyboard.press('Home')
      } else if (action === 'tab') await page.getByTestId('tab-console').click()
      else if (action === 'hash') await page.evaluate(id => { window.location.hash = '#agent/history/' + encodeURIComponent(id) }, agentId)
      else if (action === 'server') await page.getByTestId('server-button').click()
      else if (action === 'list') await destination.click()
      else if (action === 'return') await page.getByRole('button', { name: '← 返回 Bot 列表', exact: true }).click()
      else if (action === 'map') await page.getByTestId('tab-scheduler').click()
      else await page.getByRole('button', { name: '刷新全部', exact: true }).click()
    }
    page.once('dialog', dialog => { expect(dialog.type()).toBe('confirm'); return dialog.dismiss() })
    await exit()
    if (action === 'hash') await expect.poll(() => new URL(page.url()).hash).toBe(priorHash)
    await expect(page.getByTestId('tab-bot')).toHaveAttribute('aria-selected', 'true')
    await expect(page.getByLabel('Bot ID', { exact: true })).toHaveValue('unsaved-identity')
    await expect(page.getByLabel('Bot 内容 JSON', { exact: true })).toHaveValue(raw)
    page.once('dialog', dialog => { expect(dialog.type()).toBe('confirm'); return dialog.accept() })
    await exit()
    await expect(page.getByRole('form', { name: 'Bot 编辑', exact: true })).toHaveCount(0)
    if (action === 'map') await expect(page.getByRole('complementary', { name: 'Map 文件目录', exact: true })).toBeVisible()
    else if (action === 'list') {
      const preview = page.getByRole('region', { name: 'Bot 预览', exact: true })
      await expect(preview.getByText('navigation-target', { exact: true })).toBeVisible()
      await expect(preview.getByText('切换目标能力', { exact: true })).toBeVisible()
      await expect(destination).toHaveAttribute('aria-pressed', 'true')
      await expect(listing).toBeVisible()
    }
    else if (action === 'tab') await expect(page.getByTestId('tab-console')).toHaveAttribute('aria-selected', 'true')
    else if (action === 'keyboard-tab') await expect(page.getByTestId('tab-tasks')).toHaveAttribute('aria-selected', 'true')
    else if (action === 'hash') {
      await expect(page.getByTestId('tab-agent')).toHaveAttribute('aria-selected', 'true')
      await expect(page.getByRole('table', { name: 'Agent 历史目录' })).toContainText('导航目标会话')
    }
    else if (action === 'server') await expect(page.getByTestId('server-page')).toBeVisible()
    else await expect(page.getByRole('region', { name: '共享 Bot 列表', exact: true })).toBeVisible()
    expect(inventory(root)).toEqual(before)
  }
  await page.getByTestId('server-back').click()
  await page.getByTestId('tab-bot').click()
  await page.getByRole('button', { name: '新增 Bot', exact: true }).click()
  await page.getByLabel('Bot ID', { exact: true }).fill('native-refresh-draft')
  await page.getByLabel('Bot 内容 JSON', { exact: true }).fill(raw)
  // A cancelled reload has no load event; dispatch the browser command without
  // asking Playwright to wait for a navigation that the user explicitly stops.
  const browserPage = await page.context().newCDPSession(page)
  const cancelled = page.waitForEvent('dialog')
  const cancelledReload = browserPage.send('Page.reload')
  const cancelledDialog = await cancelled
  expect(cancelledDialog.type()).toBe('beforeunload')
  await cancelledDialog.dismiss()
  await cancelledReload
  await expect(page.getByLabel('Bot ID', { exact: true })).toHaveValue('native-refresh-draft')
  await expect(page.getByLabel('Bot 内容 JSON', { exact: true })).toHaveValue(raw)
  const accepted = page.waitForEvent('dialog')
  const acceptedReload = page.reload()
  const acceptedDialog = await accepted
  expect(acceptedDialog.type()).toBe('beforeunload')
  await acceptedDialog.accept()
  await acceptedReload
  // The accepted history link remains in the URL while viewing the Bot draft.
  await expect(page.getByTestId('tab-agent')).toHaveAttribute('aria-selected', 'true')
  await expect(page.getByRole('table', { name: 'Agent 历史目录' })).toContainText('导航目标会话')
  expect(inventory(root)).toEqual(before)
})

// P4 P30 S1/S2: one shared definition serves two nodes in one Map and a node
// in another. Tab refresh preserves live selection and invalidates removed
// nodes/Maps without creating per-Map Bot copies.
test('saving a shared capability updates all references and tab refresh invalidates removed sources', async ({ page }) => {
  server = await startServer({ herdr: {}, separateCwd: true })
  const root = path.join(server.cwd, 'meta-data/bots'), maps = path.join(server.cwd, 'meta-data/workflow-maps')
  fs.mkdirSync(root, { recursive: true }); fs.mkdirSync(maps, { recursive: true })
  fs.writeFileSync(path.join(root, 'shared-original.json'), JSON.stringify({ ...content, id: 'shared-audit' }))
  const node = { title: '核对账目', bot_id: 'shared-audit', input_message: JSON.stringify({}), dock: 'unregistered-dock', blocked_by: [] }
  const first = { title: '原 Map', description: '保留元信息', variables: [], nodes: { A: node, B: { ...node, title: '复核账目' } } }
  const second = { title: '另一 Map', description: '', variables: [], nodes: { C: { ...node, title: '跨 Map 核对' } } }
  fs.writeFileSync(path.join(maps, 'first.json'), JSON.stringify(first))
  fs.writeFileSync(path.join(maps, 'second.json'), JSON.stringify(second))
  const mapBytes = inventory(maps)
  await page.goto(server.baseURL)
  await page.getByTestId('tab-scheduler').click()
  await page.getByRole('button', { name: '原 Map', exact: true }).click()
  await page.getByRole('region', { name: '节点列表', exact: true }).getByRole('button', { name: '核对账目 A', exact: true }).click()
  await page.getByTestId('tab-bot').click()
  await page.getByRole('region', { name: '共享 Bot 列表', exact: true }).getByRole('button', { name: '人工审计 · shared-audit', exact: true }).click()
  await page.getByRole('button', { name: '编辑 Bot', exact: true }).click()
  await page.getByLabel('Bot 内容 JSON', { exact: true }).fill(JSON.stringify({ ...content, name: '共享能力新版', description: '三个引用者均看到新版核对说明' }))
  await page.getByRole('button', { name: '保存 Bot', exact: true }).click()
  await expect(page.getByRole('region', { name: 'Bot 预览', exact: true })).toContainText('三个引用者均看到新版核对说明')
  await page.getByTestId('tab-scheduler').click()
  await expect(page.getByRole('region', { name: '节点列表', exact: true }).getByRole('button', { name: '核对账目 A', exact: true })).toHaveAttribute('aria-pressed', 'true')
  await expect(page.getByRole('region', { name: 'node 详情', exact: true }).getByRole('heading', { name: '核对账目', exact: true })).toBeVisible()
  await expect(page.getByRole('region', { name: 'node 详情', exact: true }).getByText('A', { exact: true })).toBeVisible()
  for (const [filename, button] of [['first.json', '核对账目 A'], ['first.json', '复核账目 B'], ['second.json', '跨 Map 核对 C']]) {
    await page.locator(`[data-map-file="${filename}"]`).click()
    await page.getByRole('region', { name: '节点列表', exact: true }).getByRole('button', { name: button, exact: true }).click()
    await page.getByTestId('tab-bot').click()
    await page.getByRole('region', { name: '共享 Bot 列表', exact: true }).getByRole('button', { name: '共享能力新版 · shared-audit', exact: true }).click()
    await expect(page.getByRole('region', { name: 'Bot 预览', exact: true })).toContainText('共享能力新版')
    await expect(page.getByRole('region', { name: 'Bot 预览', exact: true })).toContainText('三个引用者均看到新版核对说明')
    await page.getByTestId('tab-scheduler').click()
    await expect(page.getByRole('region', { name: '节点列表', exact: true }).getByRole('button', { name: button, exact: true })).toHaveAttribute('aria-pressed', 'true')
    const response = await page.request.get(`${server.baseURL}/api/scheduler/maps/${filename}`)
    const actual = await response.json()
    const expected = filename === 'first.json' ? first : second
    expect(actual).toMatchObject(expected)
    expect(Object.keys(actual.nodes).sort()).toEqual(Object.keys(expected.nodes).sort())
  }
  expect(inventory(maps)).toEqual(mapBytes)
  expect(Object.keys(inventory(root))).toEqual(['shared-original.json'])
  expect((await (await page.request.get(`${server.baseURL}/api/scheduler/bots`)).json()).bots).toEqual([{ ...content, id: 'shared-audit', name: '共享能力新版', description: '三个引用者均看到新版核对说明', visible: true }])
  await page.getByTestId('tab-bot').click()
  await page.getByRole('region', { name: '共享 Bot 列表', exact: true }).getByRole('button', { name: '共享能力新版 · shared-audit', exact: true }).click()
  fs.writeFileSync(path.join(maps, 'second.json'), JSON.stringify({ ...second, nodes: {} }))
  await page.getByTestId('tab-scheduler').click()
  await expect(page.getByRole('alert')).toContainText('来源 node C 已移除')
  await expect(page.getByRole('region', { name: 'node 详情', exact: true })).toHaveCount(0)
  await page.getByRole('button', { name: '原 Map', exact: true }).click()
  await page.getByRole('region', { name: '节点列表', exact: true }).getByRole('button', { name: '核对账目 A', exact: true }).click()
  await page.getByTestId('tab-bot').click()
  await page.getByRole('region', { name: '共享 Bot 列表', exact: true }).getByRole('button', { name: '共享能力新版 · shared-audit', exact: true }).click()
  fs.unlinkSync(path.join(maps, 'first.json'))
  await page.getByTestId('tab-scheduler').click()
  await expect(page.getByRole('alert')).toContainText('来源 Map 已失效')
  await expect(page.getByRole('region', { name: 'Map 预览', exact: true })).toHaveCount(0)
  expect(server.herdrCalls()).toEqual([])
})
