import fs from 'node:fs'
import path from 'node:path'
import { expect, test } from '@playwright/test'
import { startServer, type E2EServer } from '../../support/support'

let server: E2EServer | null = null
test.afterEach(async () => { await server?.cleanup(); server = null })

// An actual empty directory and same-page navigation, not a stub response.
test('P1 bot tab opens an empty list in the same page', async ({ page, context }) => {
  server = await startServer({ separateCwd: true })
  await page.goto(server.baseURL)
  await page.getByTestId('tab-scheduler').click()
  const originalURL = page.url()
  const openedPages: unknown[] = []
  context.on('page', (opened) => openedPages.push(opened))
  await page.getByTestId('tab-bot').click()
  const listing = page.getByRole('region', { name: '共享 Bot 列表', exact: true })
  await expect(listing).toBeVisible()
  await expect(listing).toContainText('共享 Bot 目录没有 Bot JSON 文件。')
  await expect(page.getByRole('complementary', { name: 'Map 文件目录', exact: true })).toHaveCount(0)
  expect(context.pages()).toEqual([page])
  expect(openedPages).toEqual([])
  expect(page.url()).toBe(originalURL)
  expect(fs.readdirSync(path.join(server.cwd, 'meta-data', 'bots'))).toEqual([])
  const response = await page.request.get(`${server.baseURL}/api/scheduler/bots`)
  expect(response.status()).toBe(200)
  expect(await response.json()).toEqual({ bots: [] })
  await page.getByTestId('tab-scheduler').click()
  await expect(page.getByRole('complementary', { name: 'Map 文件目录', exact: true })).toBeVisible()
})

test('Bot target sections count included and excluded groups and remember filters and folds until reload', async ({ page }, info) => {
  server = await startServer({ separateCwd: true })
  const root = path.join(server.cwd, 'meta-data', 'bots')
  fs.mkdirSync(root, { recursive: true })
  const definitions = [
    { id: 'draft', name: '待配置' },
    { id: 'script', name: '数据清洗', script: 'clean.ts', group: '工具' },
    { id: 'map', name: '审查流程', map_file: 'review.json', group: '评审组' },
    { id: 'task', name: '代码审查', task_id: 'review', group: '评审组' },
    { id: 'other', name: '临时任务', task_id: 'other' },
    { id: 'hidden', name: '内部审查', task_id: 'internal', group: '评审组', visible: false },
  ]
  for (const [index, bot] of definitions.entries()) {
    const file = path.join(root, `${bot.id}.json`)
    fs.writeFileSync(file, JSON.stringify({ when: '', description: '', input_rule: '', output_rule: '', ...bot }))
    const modified = new Date(Date.UTC(2020, 0, index + 1))
    fs.utimesSync(file, modified, modified)
  }
  await page.goto(server.baseURL)
  await page.getByTestId('tab-bot').click()
  const list = page.getByRole('region', { name: '共享 Bot 列表', exact: true })
  const headings = list.locator('summary')
  const names = list.getByRole('listitem').getByRole('button')
  const task = list.getByRole('button', { name: '代码审查 · task', exact: true })
  const map = list.getByRole('button', { name: '审查流程 · map', exact: true })
  const search = list.getByRole('searchbox', { name: '筛选 Bot', exact: true })
  const visibleOnly = list.getByRole('button', { name: '仅显示 visible Bot', exact: true })
  const groups = list.getByRole('button', { name: /^分组筛选/ })
  const review = page.getByRole('checkbox', { name: '评审组', exact: true })
  const ungrouped = page.getByRole('checkbox', { name: '未分组', exact: true })
  const expectDefault = async () => {
    await expect(visibleOnly).toHaveAttribute('aria-pressed', 'true')
    await expect(list.getByRole('status')).toHaveText('显示 5 / 6 个 Bot')
    await expect(search).toHaveValue('')
    await expect(headings).toHaveText(['Task（2）', 'Map（1）', 'Script（1）', '未绑定（1）'])
    await expect(names).toHaveText(['临时任务', '代码审查', '审查流程', '数据清洗', '待配置'])
  }
  const expectAll = async () => {
    await expect(list.getByRole('status')).toHaveText('显示 6 / 6 个 Bot')
    await expect(search).toHaveValue('')
    await expect(visibleOnly).toHaveAttribute('aria-pressed', 'false')
    await expect(headings).toHaveText(['Task（3）', 'Map（1）', 'Script（1）', '未绑定（1）'])
    await expect(names).toHaveText(['内部审查', '临时任务', '代码审查', '审查流程', '数据清洗', '待配置'])
    await expect(list.getByRole('button', { name: '内部审查 · hidden', exact: true })).toBeVisible()
  }
  await expectDefault()
  await visibleOnly.click()
  await expectAll()
  await list.screenshot({ path: info.outputPath('bot-directory.png') })

  await groups.click()
  await page.getByRole('button', { name: '仅显示', exact: true }).click()
  await review.check()
  await expect(headings).toHaveText(['Task（2）', 'Map（1）'])
  await ungrouped.check()
  await expect(headings).toHaveText(['Task（3）', 'Map（1）', '未绑定（1）'])
  await page.getByRole('button', { name: '排除', exact: true }).click()
  await expect(headings).toHaveText(['Script（1）'])
  await expect(names).toHaveText(['数据清洗'])
  await review.uncheck()
  await page.keyboard.press('Escape')
  await expect(ungrouped).toBeHidden()
  await expect(headings).toHaveText(['Task（2）', 'Map（1）', 'Script（1）'])
  await visibleOnly.click()
  await expect(names).toHaveText(['代码审查', '审查流程', '数据清洗'])
  await search.fill('流程')
  await expect(headings).toHaveText(['Map（1）'])
  await expect(map).toBeVisible()
  await list.getByRole('button', { name: '清除筛选', exact: true }).click()
  await expectAll()

  await groups.click()
  await page.getByRole('button', { name: '排除', exact: true }).click()
  await ungrouped.check()
  await page.keyboard.press('Escape')
  await visibleOnly.click()
  await search.fill('评审组')
  await expect(names).toHaveText(['代码审查', '审查流程'])
  const taskSection = headings.filter({ hasText: /^Task/ })
  await taskSection.click()
  await expect(task).toBeHidden()
  await expect(map).toBeVisible()
  await page.getByTestId('tab-tasks').click()
  await expect(list).toBeHidden()
  await page.getByTestId('tab-bot').click()
  await expect(search).toHaveValue('评审组')
  await expect(visibleOnly).toHaveAttribute('aria-pressed', 'true')
  await expect(headings).toHaveText(['Task（1）', 'Map（1）'])
  await expect(task).toBeHidden()
  await expect(map).toBeVisible()
  await taskSection.click()
  await expect(task).toBeVisible()
  await search.fill('')
  await expect(names).toHaveText(['代码审查', '审查流程', '数据清洗'])
  await search.fill('评审组')
  await taskSection.click()
  await expect(task).toBeHidden()
  await visibleOnly.click()
  await page.reload()
  await page.getByTestId('tab-bot').click()
  await expectDefault()
})

test('bot list sorts by descending mtime, breaks ties by filename, and reorders on refresh', async ({ page }) => {
  server = await startServer({ separateCwd: true })
  const bots = path.join(server.cwd, 'meta-data', 'bots')
  fs.mkdirSync(bots, { recursive: true })
  const definitions = [
    { file: 'b.json', id: 'alpha', name: '第二个同时间文件' },
    { file: 'a.json', id: 'zulu', name: '第一个同时间文件' },
    { file: 'z.json', id: 'middle', name: '最新文件' },
  ]
  const tied = new Date('2020-01-01T00:00:00Z')
  const newest = new Date('2020-01-02T00:00:00Z')
  for (const { file, ...identity } of definitions) {
    const filename = path.join(bots, file)
    fs.writeFileSync(filename, JSON.stringify({ ...identity, when: '', description: '', input_rule: '', output_rule: '' }))
    const modified = file === 'z.json' ? newest : tied
    fs.utimesSync(filename, modified, modified)
  }
  await page.goto(server.baseURL)
  await page.getByTestId('tab-bot').click()
  const buttons = page.getByRole('region', { name: '共享 Bot 列表', exact: true }).getByRole('listitem').getByRole('button')
  await expect(buttons).toHaveCount(3)
  for (const [index, name] of ['最新文件 · middle', '第一个同时间文件 · zulu', '第二个同时间文件 · alpha'].entries()) {
    await expect(buttons.nth(index)).toHaveAccessibleName(name)
  }

  const refreshed = new Date('2020-01-03T00:00:00Z')
  fs.utimesSync(path.join(bots, 'b.json'), refreshed, refreshed)
  await page.getByRole('button', { name: '刷新全部', exact: true }).click()
  await expect(buttons).toHaveCount(3)
  for (const [index, name] of ['第二个同时间文件 · alpha', '最新文件 · middle', '第一个同时间文件 · zulu'].entries()) {
    await expect(buttons.nth(index)).toHaveAccessibleName(name)
  }
})

// P5/P35 S1+S2: retain the selected identity while external file maintenance
// moves, damages and restores it. A stale preview, automatic repair or sample
// installer disagrees with the literal observations and complete byte inventory.
test('P5 P35 selected preview diagnoses missing and damaged files then recovers without writing definitions', async ({ page }) => {
  server = await startServer({ herdr: {}, separateCwd: true })
  const maps = path.join(server.cwd, 'meta-data', 'workflow-maps')
  const bots = path.join(server.cwd, 'meta-data', 'bots')
  fs.mkdirSync(maps, { recursive: true })
  fs.mkdirSync(bots, { recursive: true })
  const capability = { id: 'catalog-life', name: '人工核对能力', visible: true, when: '需要只读核对时', description: '保留原始文本，不执行工作', input_rule: JSON.stringify({ inputs: { source: '原始说明' }, outputs: { note: '核对说明' } }), output_rule: '' }
  const healthy = { ...capability, id: 'healthy', name: '其他健康能力' }
  const mapBytes = '{"title":"不改写的计划","description":"","variables":[],"nodes":{"A":{"title":"核对工作","bot_id":"catalog-life","input_message":"","dock":"unregistered-dock","blocked_by":[]}}}\n'
  const botBytes = `${JSON.stringify(capability, null, 2)}\n`
  const healthyBytes = `${JSON.stringify(healthy)}\n`
  const definition = path.join(bots, 'personal-name.json')
  const saved = path.join(server.cwd, 'saved-definition.json')
  fs.writeFileSync(path.join(maps, 'plan.json'), mapBytes)
  fs.writeFileSync(definition, botBytes)
  fs.writeFileSync(path.join(bots, 'healthy.json'), healthyBytes)
  const unchanged = (current: string | null) => {
    expect(fs.readFileSync(path.join(maps, 'plan.json'), 'utf8')).toBe(mapBytes)
    expect(fs.readdirSync(maps)).toEqual(['plan.json'])
    expect(fs.readFileSync(path.join(bots, 'healthy.json'), 'utf8')).toBe(healthyBytes)
    expect(fs.readdirSync(bots)).toEqual(current === null ? ['healthy.json'] : ['healthy.json', 'personal-name.json'])
    if (current !== null) expect(fs.readFileSync(definition, 'utf8')).toBe(current)
    expect(server!.herdrCalls()).toEqual([])
  }
  const catalog = async () => {
    const response = await page.request.get(`${server!.baseURL}/api/scheduler/bots`)
    expect(response.status()).toBe(200)
    const catalog = await response.json()
    catalog.bots.sort((left: { id: string }, right: { id: string }) => right.id.localeCompare(left.id))
    return catalog
  }
  await page.goto(server.baseURL)
  await page.getByTestId('tab-scheduler').click()
  await page.getByTestId('tab-bot').click()
  await page.getByRole('button', { name: '人工核对能力 · catalog-life', exact: true }).click()
  const preview = page.getByRole('region', { name: 'Bot 预览', exact: true })
  const description = preview.getByRole('region', { name: 'description', exact: true }).getByText('保留原始文本，不执行工作', { exact: true })
  await expect(description).toBeVisible()
  expect(await catalog()).toEqual({ bots: [healthy, capability] })
  const listing = page.getByRole('region', { name: '共享 Bot 列表', exact: true })
  const filter = listing.getByRole('searchbox', { name: '筛选 Bot', exact: true })
  await expect(listing).toBeVisible()
  await filter.fill('healthy')
  await expect(listing.getByRole('button', { name: '其他健康能力 · healthy', exact: true })).toBeVisible()
  await expect(listing.getByRole('button', { name: '人工核对能力 · catalog-life', exact: true })).toHaveCount(0)
  await expect(description).toBeVisible()
  await filter.fill('no-matching-capability')
  await expect(listing.getByRole('listitem')).toHaveCount(0)
  await expect(listing.getByRole('status')).toHaveText('显示 0 / 2 个 Bot')
  await expect(listing.getByRole('button', { name: '清除筛选', exact: true })).toBeVisible()
  await expect(description).toBeVisible()
  await filter.fill('')
  await expect(listing.getByRole('button', { name: '人工核对能力 · catalog-life', exact: true })).toHaveAttribute('aria-pressed', 'true')
  unchanged(botBytes)

  fs.renameSync(definition, saved)
  await page.getByRole('button', { name: '刷新全部', exact: true }).click()
  await expect(preview).toHaveText('缺失共享 Bot：catalog-life')
  expect(await catalog()).toEqual({ bots: [healthy] })
  unchanged(null)
  expect(fs.readFileSync(saved, 'utf8')).toBe(botBytes)

  fs.renameSync(saved, definition)
  const brokenBytes = '{ damaged JSON; DO NOT REPAIR\n'
  fs.writeFileSync(definition, brokenBytes)
  await page.getByRole('button', { name: '刷新全部', exact: true }).click()
  await expect(preview).toHaveText('缺失共享 Bot：catalog-life')
  await expect(page.getByRole('region', { name: 'Bot 问题', exact: true })).toContainText('personal-name.json')
  await expect(page.getByRole('region', { name: 'Bot 问题', exact: true })).toContainText('结构无效')
  expect(await catalog()).toMatchObject({ bots: [healthy], problems: [{ code: 'bot-invalid', files: ['personal-name.json'] }] })
  unchanged(brokenBytes)
  await page.getByRole('button', { name: '其他健康能力 · healthy', exact: true }).click()
  await expect(preview.getByText('healthy', { exact: true })).toBeVisible()
  unchanged(brokenBytes)

  fs.writeFileSync(definition, botBytes)
  await page.getByRole('button', { name: '刷新全部', exact: true }).click()
  await page.getByRole('button', { name: '人工核对能力 · catalog-life', exact: true }).click()
  await expect(description).toBeVisible()
  await expect(page.getByRole('region', { name: 'Bot 问题', exact: true })).toHaveCount(0)
  expect(await catalog()).toEqual({ bots: [healthy, capability] })
  unchanged(botBytes)
})
