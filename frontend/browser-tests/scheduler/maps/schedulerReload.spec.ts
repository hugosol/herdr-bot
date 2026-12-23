import fs from 'node:fs'
import path from 'node:path'
import { expect, test, type Page } from '@playwright/test'
import { startServer, type E2EServer } from '../../support/support'

let server: E2EServer | null = null
test.afterEach(async () => { await server?.cleanup(); server = null })

const originalBot = { id: 'shared', name: '原能力标题', when: '原适用说明', description: '原能力说明', input_rule: JSON.stringify({ inputs: { target: '原输入说明' }, outputs: { report: '原输出说明' } }), output_rule: '' }
const updatedBot = { id: 'shared', name: '新能力标题', when: '新适用说明', description: '新能力说明', input_rule: JSON.stringify({ inputs: { target: '新输入说明' }, outputs: { report: '新输出说明' } }), output_rule: '' }
const originalMap = { title: '原计划', description: '原计划说明', variables: [], nodes: {
  A: { title: '原准备', bot_id: 'shared', input_message: JSON.stringify({ target: 'old-alpha' }), dock: 'unregistered-dock', blocked_by: [] },
  B: { title: '原核对', bot_id: 'shared', input_message: JSON.stringify({ target: 'old-beta' }), dock: 'unregistered-dock', blocked_by: ['A'] },
} }
const updatedMap = { title: '新计划', description: '新计划说明', variables: [], nodes: {
  A: { title: '新准备', bot_id: 'shared', input_message: JSON.stringify({ target: 'new-alpha' }), dock: 'unregistered-dock', blocked_by: ['B'] },
  B: { title: '新核对', bot_id: 'shared', input_message: JSON.stringify({ target: 'new-beta', count: 17 }), dock: 'unregistered-dock', blocked_by: [] },
  C: { title: '新独立项', bot_id: 'shared', input_message: JSON.stringify({}), dock: 'unregistered-dock', blocked_by: [] },
} }

// S1 P25: fixed before/after filenames distinguish a fresh directory read
// from a startup-only list. Removed and newly created files share one process.
test('P25 refreshing the list sees added and removed Map files in the running service', async ({ page }) => {
  server = await startServer()
  const fixture = files()
  fs.writeFileSync(fixture.map, JSON.stringify(originalMap))
  fs.writeFileSync(fixture.bot, JSON.stringify(originalBot))
  await page.goto(server.baseURL)
  await page.getByTestId('tab-scheduler').click()
  const list = page.getByTestId('scheduler-map-list')
  await expect(list.getByRole('listitem')).toHaveText(['原计划'])
  await page.getByRole('button', { name: '原计划', exact: true }).click()
  await expect(page.getByRole('heading', { name: '原计划', exact: true })).toBeVisible()
  fs.unlinkSync(fixture.map)
  const replacement = path.join(fixture.maps, 'replacement.json')
  const bytes = JSON.stringify(updatedMap)
  fs.writeFileSync(replacement, bytes)
  await page.getByRole('button', { name: '刷新全部', exact: true }).click()
  await expect(list.getByRole('listitem')).toHaveText(['新计划'])
  await page.getByRole('button', { name: '新计划', exact: true }).click()
  await expect(page.getByRole('heading', { name: '新计划', exact: true })).toBeVisible()
  expect(fs.existsSync(fixture.map)).toBe(false)
  expect(fs.readFileSync(replacement, 'utf8')).toBe(bytes)
})

// Only transport timing is controlled: route.fetch obtains the actual running
// service's bytes before the gate; fulfil forwards that same response unchanged.
async function holdResponse(page: Page, url: string) {
  const captured = Promise.withResolvers<void>()
  const release = Promise.withResolvers<void>()
  const delivered = Promise.withResolvers<void>()
  await page.route(url, async (route) => {
    try {
      const response = await route.fetch()
      captured.resolve()
      await release.promise
      await route.fulfill({ response })
      delivered.resolve()
    } catch (error) {
      captured.reject(error)
      delivered.reject(error)
    }
  }, { times: 1 })
  return { captured: captured.promise, release: release.resolve, delivered: delivered.promise }
}

async function openBot(page: Page, name: string) {
  await page.getByTestId('tab-bot').click()
  await page.getByRole('region', { name: '共享 Bot 列表', exact: true }).getByRole('button', { name: `${name} · shared`, exact: true }).click()
}

// S1 P26. Old A responses contain the original plan/capability, while B has
// independently specified new values. Holding both real responses catches
// selection-scoped Map guards that forget to guard the bot request.
// @time-contract: late-result attribution, not an elapsed-time budget.
for (const scenario of ['selection', 'reload'] as const) {
test(`P26 @time-contract late ${scenario} responses cannot replace current graph node or expanded bot`, async ({ page }) => {
  server = await startServer()
  const fixture = files()
  fs.writeFileSync(fixture.map, JSON.stringify(originalMap))
  fs.writeFileSync(fixture.bot, JSON.stringify(originalBot))
  fs.writeFileSync(path.join(fixture.maps, 'next.json'), JSON.stringify(updatedMap))
  await page.goto(server.baseURL)
  await page.getByTestId('tab-scheduler').click()
  await page.getByRole('button', { name: '原计划', exact: true }).click()
  await page.getByRole('region', { name: '节点列表', exact: true }).getByRole('button', { name: '原核对 B', exact: true }).click()
  await openBot(page, '原能力标题')
  await page.getByRole('region', { name: 'Bot 预览', exact: true }).getByRole('button', { name: 'description', exact: true }).click()
  await expect(page.getByText('原能力说明', { exact: true })).toBeVisible()
  await page.getByTestId('tab-scheduler').click()
  if (scenario === 'selection') {
    await page.getByRole('button', { name: '新计划', exact: true }).click()
    await page.getByRole('region', { name: '节点列表', exact: true }).getByRole('button', { name: '新核对 B', exact: true }).click()
    await openBot(page, '原能力标题')
    await page.getByRole('region', { name: 'Bot 预览', exact: true }).getByRole('button', { name: 'description', exact: true }).click()
    await expect(page.getByText('原能力说明', { exact: true })).toBeVisible()
  }
  // Selection reuses a ready Bot catalog. Hold the tab refresh so selection
  // must request both resources, rather than waiting for a cache hit to send HTTP.
  const returning = scenario === 'selection' ? await holdResponse(page, '**/api/scheduler/bots') : null
  if (returning) {
    await page.getByTestId('tab-scheduler').click()
    await returning.captured
  } else {
    await expect(page.getByRole('button', { name: '刷新全部', exact: true })).toBeEnabled()
  }
  const map = await holdResponse(page, '**/api/scheduler/maps/current.json')
  const bot = await holdResponse(page, '**/api/scheduler/bots')
  try {
    await page.getByRole('button', { name: scenario === 'selection' ? '原计划' : '刷新全部', exact: true }).click()
    await Promise.all([map.captured, bot.captured])
    fs.writeFileSync(fixture.bot, JSON.stringify(updatedBot))
    await expect(page.getByRole('button', { name: '刷新全部', exact: true })).toBeDisabled()
    await expect(page.getByRole('region', { name: 'Bot 预览', exact: true })).toHaveCount(0)
    await page.getByRole('button', { name: '新计划', exact: true }).click()
    await page.getByRole('region', { name: '节点列表', exact: true }).getByRole('button', { name: '新核对 B', exact: true }).click()
    await openBot(page, '新能力标题')
    await page.getByRole('region', { name: 'Bot 预览', exact: true }).getByRole('button', { name: 'description', exact: true }).click()
    await expect(page.getByRole('region', { name: 'Bot 预览', exact: true }).getByText('新能力说明', { exact: true })).toBeVisible()
    await page.getByTestId('tab-scheduler').click()
    returning?.release()
    map.release()
    bot.release()
    await Promise.all([returning?.delivered, map.delivered, bot.delivered])
    // A rendering opportunity after transport release, rather than a sleep.
    await page.evaluate(() => {
      const frame = Promise.withResolvers<void>()
      requestAnimationFrame(() => frame.resolve())
      return frame.promise
    })
    await expect(page.getByRole('button', { name: '新计划', exact: true })).toHaveAttribute('aria-pressed', 'true')
    await expect(page.getByRole('button', { name: '原计划', exact: true })).toHaveAttribute('aria-pressed', 'false')
    await expect(page.getByRole('button', { name: '刷新全部', exact: true })).toBeEnabled()
    const preview = page.getByRole('region', { name: 'Map 预览', exact: true })
    await expect(preview.getByRole('heading', { name: '新计划', exact: true })).toBeVisible()
    const graph = preview.getByRole('group', { name: 'Map 依赖图', exact: true })
    await expect(graph.getByRole('img')).toHaveCount(1)
    await expect(preview.getByRole('img', { name: 'B → A', exact: true })).toBeAttached()
    const details = page.getByRole('region', { name: 'node 详情', exact: true })
    await expect(details.getByRole('heading', { name: '新核对', exact: true })).toBeVisible()
    await expect(details.getByText('B', { exact: true })).toBeVisible()
    await expect(details.getByTestId('node-input')).toContainText('new-beta')
    await expect(details.getByTestId('node-input')).toContainText('17')
    const capability = page.getByRole('region', { name: 'Bot 预览', exact: true })
    await openBot(page, '新能力标题')
    await capability.getByRole('button', { name: 'description', exact: true }).click()
    await expect(capability.getByText('新能力说明', { exact: true })).toBeVisible()
    await page.getByTestId('tab-scheduler').click()
    for (const stale of ['原计划', '原准备', '原核对', 'old-alpha', 'old-beta', '原能力标题']) await expect(preview).not.toContainText(stale)
  } finally {
    returning?.release()
    map.release()
    bot.release()
    await Promise.all([returning?.delivered, map.delivered, bot.delivered])
  }
})
}

test('Scheduler tab refresh @time-contract cannot replace a subsequently selected Map', async ({ page }) => {
  server = await startServer({ separateCwd: true })
  const fixture = files()
  fs.writeFileSync(fixture.map, JSON.stringify(originalMap))
  fs.writeFileSync(fixture.bot, JSON.stringify(originalBot))
  fs.writeFileSync(path.join(fixture.maps, 'next.json'), JSON.stringify(updatedMap))
  await page.goto(server.baseURL)
  await page.getByTestId('tab-scheduler').click()
  await page.getByRole('button', { name: '原计划', exact: true }).click()
  await page.getByRole('region', { name: '节点列表', exact: true }).getByRole('button', { name: '原核对 B', exact: true }).click()
  await openBot(page, '原能力标题')
  await expect(page.getByRole('region', { name: 'Bot 预览', exact: true })).toContainText('原能力标题')
  const returning = await holdResponse(page, '**/api/scheduler/maps/current.json')
  try {
    await page.getByTestId('tab-scheduler').click()
    await returning.captured
    await page.getByRole('button', { name: '新计划', exact: true }).click()
    const listing = page.getByRole('region', { name: '节点列表', exact: true })
    await listing.getByRole('button', { name: '新独立项 C', exact: true }).click()
    const details = page.getByRole('region', { name: 'node 详情', exact: true })
    await expect(details.getByRole('heading', { name: '新独立项', exact: true })).toBeVisible()
    await expect(details.getByText('C', { exact: true })).toBeVisible()
    returning.release()
    await returning.delivered
    await page.evaluate(() => {
      const frame = Promise.withResolvers<void>()
      requestAnimationFrame(() => frame.resolve())
      return frame.promise
    })
    await expect(page.getByRole('button', { name: '新计划', exact: true })).toHaveAttribute('aria-pressed', 'true')
    await expect(page.getByRole('button', { name: '原计划', exact: true })).toHaveAttribute('aria-pressed', 'false')
    await expect(page.getByRole('region', { name: 'Map 预览', exact: true }).getByRole('heading', { name: '新计划', exact: true })).toBeVisible()
    await expect(listing.getByRole('button', { name: '新独立项 C', exact: true })).toHaveAttribute('aria-pressed', 'true')
    await expect(details.getByRole('heading', { name: '新独立项', exact: true })).toBeVisible()
    await expect(details.getByText('C', { exact: true })).toBeVisible()
    await expect(details.getByTestId('node-input')).toContainText('{}')
  } finally {
    returning.release()
    await returning.delivered
  }
})

function files() {
  const maps = path.join(server!.cwd, 'meta-data', 'workflow-maps')
  const bots = path.join(server!.cwd, 'meta-data', 'bots')
  fs.mkdirSync(maps, { recursive: true })
  fs.mkdirSync(bots, { recursive: true })
  return { map: path.join(maps, 'current.json'), bot: path.join(bots, 'capability.json'), maps }
}

// Approved seam S1, P25. The literal new plan/capability above is independent
// of the response. A cached Map or bot would leave A -> B, old-beta or an
// old capability field. One real process reads both generations; no restart.
test('P25 explicit reload replaces dependencies parameters and every bot field without restarting', async ({ page }) => {
  server = await startServer({ herdr: {} })
  const fixture = files()
  fs.writeFileSync(fixture.map, JSON.stringify(originalMap))
  fs.writeFileSync(fixture.bot, JSON.stringify(originalBot))
  await page.goto(server.baseURL)
  await page.getByTestId('tab-scheduler').click()
  await page.getByRole('button', { name: '原计划', exact: true }).click()
  await page.getByRole('region', { name: '节点列表', exact: true }).getByRole('button', { name: '原核对 B', exact: true }).click()
  const details = page.getByRole('region', { name: 'node 详情', exact: true })
  const capability = page.getByRole('region', { name: 'Bot 预览', exact: true })
  await expect(details.getByTestId('node-input')).toContainText('old-beta')
  await openBot(page, '原能力标题')
  await capability.getByRole('button', { name: 'description', exact: true }).click()
  await expect(capability.getByText('原能力说明', { exact: true })).toBeVisible()
  await page.getByTestId('tab-scheduler').click()

  const newMapBytes = `${JSON.stringify(updatedMap)}\n`
  const newBotBytes = `${JSON.stringify(updatedBot)}\n`
  fs.writeFileSync(fixture.map, newMapBytes)
  fs.writeFileSync(fixture.bot, newBotBytes)
  await page.getByRole('button', { name: '刷新全部', exact: true }).click()
  const preview = page.getByRole('region', { name: 'Map 预览', exact: true })
  await expect(preview.getByRole('heading', { name: '新计划', exact: true })).toBeVisible()
  const graph = preview.getByRole('group', { name: 'Map 依赖图', exact: true })
  await expect(graph.getByRole('button')).toHaveCount(3)
  for (const name of ['新准备 A', '新核对 B', '新独立项 C']) await expect(graph.getByRole('button', { name, exact: true })).toBeVisible()
  await expect(graph.getByRole('img')).toHaveCount(1)
  await expect(graph.getByRole('img', { name: 'B → A', exact: true })).toBeAttached()
  await expect(graph.getByRole('img', { name: 'A → B', exact: true })).toHaveCount(0)
  await expect(graph.getByRole('button', { name: '新核对 B', exact: true })).toHaveAttribute('aria-pressed', 'true')
  await expect(details.getByRole('heading', { name: '新核对', exact: true })).toBeVisible()
  await expect(details.getByText('B', { exact: true })).toBeVisible()
  await expect(details.getByTestId('node-input')).toContainText('new-beta')
  await expect(details.getByTestId('node-input')).toContainText('17')
  await page.getByText('更多配置', { exact: true }).click()
  await expect(details.getByRole('region', { name: 'blocked_by' }).getByRole('listitem')).toHaveCount(0)
  await openBot(page, '新能力标题')
  await expect(capability.getByRole('heading', { name: '新能力标题', exact: true })).toBeVisible()
  await expect(capability.getByRole('region', { name: 'when', exact: true })).toHaveText('新适用说明')
  await capability.getByRole('button', { name: 'description', exact: true }).click()
  await expect(capability.getByRole('region', { name: 'description', exact: true })).toHaveText('新能力说明')
  await capability.getByRole('button', { name: 'input_rule', exact: true }).click()
  for (const text of ['target', '新输入说明', 'report', '新输出说明']) {
    await expect(capability.getByRole('region', { name: 'input_rule', exact: true })).toContainText(text)
  }
  await page.getByTestId('tab-scheduler').click()
  await graph.getByRole('button', { name: '新准备 A', exact: true }).click()
  await expect(details.getByTestId('node-input')).toContainText('new-alpha')
  await page.getByText('更多配置', { exact: true }).click()
  await expect(details.getByRole('region', { name: 'blocked_by' }).getByRole('button')).toHaveAccessibleName('查看前置节点 新核对 B')
  for (const stale of ['原计划', '原准备', '原核对', 'old-alpha', 'old-beta', '原能力标题']) await expect(preview).not.toContainText(stale)
  expect(fs.readFileSync(fixture.map, 'utf8')).toBe(newMapBytes)
  expect(fs.readFileSync(fixture.bot, 'utf8')).toBe(newBotBytes)

  // A remains selected above; only a confirmed removal may now clear it.
  fs.writeFileSync(fixture.map, JSON.stringify({ ...updatedMap, nodes: { B: updatedMap.nodes.B, C: updatedMap.nodes.C } }))
  await page.getByRole('button', { name: '刷新全部', exact: true }).click()
  await expect(graph.getByRole('button', { name: '新准备 A', exact: true })).toHaveCount(0)
  await expect(details).toHaveCount(0)
  await expect(page.getByRole('region', { name: '节点列表', exact: true }).getByRole('button', { pressed: true })).toHaveCount(0)
  await expect(page.getByRole('alert')).toContainText(/A.*移除|移除.*A/)
  expect(server.herdrCalls()).toEqual([])
})
