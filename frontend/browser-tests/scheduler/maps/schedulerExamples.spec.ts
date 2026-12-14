import fs from 'node:fs'
import { showMapNodes, showMapDirectory } from '../../support/ui'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, test } from '@playwright/test'
import { configureScheduler, startServer, type E2EServer } from '../../support/support'

const examples = fileURLToPath(new URL('../../../../docs/example/', import.meta.url))
let server: E2EServer | null = null
test.afterEach(async () => { await server?.cleanup(); server = null })

// S1/S2/S4: copy the delivered examples, compare against independent literal
// inputs and A/B -> C with isolated D. Do not derive expectations from files.
for (const viewport of [{ width: 1280, height: 900 }, { width: 390, height: 844 }]) {
  test(`P31 P32 delivered examples follow the guide at ${viewport.width}px`, async ({ page }, testInfo) => {
    await page.setViewportSize(viewport)
    async function openBotDirectory() {
      await page.getByTestId('tab-bot').click()
      const back = page.getByRole('button', { name: '← 返回 Bot 列表', exact: true })
      if (viewport.width <= 1100 && await back.isVisible()) await back.click()
    }
    server = await startServer({ separateCwd: true, herdr: {} })
    await page.goto(`${server.baseURL}?layout=expanded`)
    if (viewport.width <= 700) await page.getByRole('button', { name: '展开导航' }).click()
    await page.getByTestId('tab-scheduler').click()
    await expect(page.getByTestId('scheduler-empty')).toBeVisible()
    await expect(page.getByTestId('scheduler-bot-empty')).toBeVisible()
    expect(fs.readdirSync(path.join(server.cwd, 'meta-data/workflow-maps'))).toEqual([])
    expect(fs.readdirSync(path.join(server.cwd, 'meta-data/bots'))).toEqual([])
    await server.stop()
    const root = path.dirname(server.configPath)
    configureScheduler(server, { map_directory: 'plans', bot_directory: 'capabilities' })
    fs.mkdirSync(path.join(root, 'plans'))
    fs.mkdirSync(path.join(root, 'capabilities'))
    const mapTime = new Date('2026-01-01T00:00:00Z')
    for (const name of ['trip-readiness.json', 'another-trip.json']) {
      const target = path.join(root, 'plans', name)
      fs.copyFileSync(path.join(examples, 'maps', name), target)
      fs.utimesSync(target, mapTime, mapTime)
    }
    for (const name of ['weather-capability.json', 'quota-capability.json', 'summary-capability.json']) fs.copyFileSync(path.join(examples, 'bots', name), path.join(root, 'capabilities', name))
    await server.restart()
    await page.goto(`${server.baseURL}?layout=expanded`)
    if (viewport.width <= 700) await page.getByRole('button', { name: '展开导航' }).click()
    await page.getByTestId('tab-scheduler').click()
    await expect(page.getByTestId('scheduler-map-list').locator('[data-map-file]')).toHaveText(['另一张出行计划（人工示例）', '出行准备核对（人工示例）'])
    await page.getByRole('button', { name: '出行准备核对（人工示例）', exact: true }).click()
    const nodes = page.getByRole('region', { name: '节点列表', exact: true })
    const graph = page.getByRole('group', { name: 'Map 依赖图', exact: true })
    const details = page.getByRole('region', { name: 'node 详情', exact: true })
    await expect(graph.getByRole('button')).toHaveCount(4)
    await expect(graph.getByRole('img')).toHaveCount(2)
    await expect(graph.getByRole('img', { name: 'A → C', exact: true })).toBeAttached()
    await expect(graph.getByRole('img', { name: 'B → C', exact: true })).toBeAttached()
    for (const [name, input, botName, botId] of [
      ['上海出行天气 A', '城市：上海\n日期：2026-11-01\n偏好：步行；带伞。', '目的地天气摘要', 'destination-weather'],
      ['北京出行天气 B', '城市：北京\n日期：2026-11-02', '目的地天气摘要', 'destination-weather'],
      ['汇总出行准备 C', '范围：上海与北京的出行准备\n核对主题：天气、随身物品。材料位置由管理者明确提供。', '出行准备清单汇总', 'trip-summary'],
      ['独立额度估算 D', '账户：人工示例账户\n人工观察的剩余额度：25%\n观察时间：未知。', '额度恢复时间估算', 'quota-estimate'],
    ]) {
      await showMapNodes(page).then(() => nodes.getByRole('button', { name, exact: true }).click())
      await expect(details.getByTestId('node-input')).toHaveText(input)
      await expect(details).toContainText('example/travel')
      const prerequisites = details.getByRole('region', { name: 'blocked_by', exact: true })
      if (name === '汇总出行准备 C') {
        await expect(prerequisites.getByRole('button')).toHaveCount(2)
        await expect(prerequisites.getByRole('button').nth(0)).toHaveAccessibleName('查看前置节点 上海出行天气 A')
        await expect(prerequisites.getByRole('button').nth(1)).toHaveAccessibleName('查看前置节点 北京出行天气 B')
      }
      else await expect(prerequisites).toContainText('无前置依赖')
      await openBotDirectory()
      await page.getByRole('region', { name: '共享 Bot 列表', exact: true }).getByRole('button', { name: `${botName} · ${botId}`, exact: true }).click()
      const bot = page.getByRole('region', { name: 'Bot 预览', exact: true })
      await expect(bot.getByRole('heading', { name: botName, exact: true })).toBeVisible()
      await expect(bot).toContainText('执行目标：未绑定')
      await page.getByTestId('tab-scheduler').click()
    }
    await page.screenshot({ path: testInfo.outputPath('graph.png'), fullPage: true })
    await showMapNodes(page).then(() => nodes.getByRole('button', { name: '上海出行天气 A', exact: true }).click())
    await openBotDirectory()
    await page.getByRole('region', { name: '共享 Bot 列表', exact: true }).getByRole('button', { name: / · destination-weather$/, exact: true }).click()
    const bot = page.getByRole('region', { name: 'Bot 预览', exact: true })
    await expect(bot.getByRole('region', { name: 'when', exact: true })).toHaveText('出行前需要了解目的地天气与随身物品建议时。')
    await bot.getByRole('button', { name: 'description', exact: true }).click()
    await expect(bot.getByRole('region', { name: 'description', exact: true })).toHaveText('## 能力职责\n整理天气与出行建议。\n\n## 能力边界\n不预订行程，不保证实时查询。')
    await bot.getByRole('button', { name: 'input_rule', exact: true }).click()
    await expect(bot.getByRole('region', { name: 'input_rule', exact: true })).toHaveText('指定城市、计划出行日期与偏好。')
    await page.screenshot({ path: testInfo.outputPath('details.png'), fullPage: true })
    await page.getByTestId('tab-scheduler').click()
    await showMapDirectory(page).then(() => page.getByRole('button', { name: '另一张出行计划（人工示例）', exact: true }).click())
    await showMapNodes(page).then(() => nodes.getByRole('button', { name: '广州出行天气 E', exact: true }).click())
    await expect(details.getByTestId('node-input')).toHaveText('城市：广州\n日期：2026-11-03')
    await openBotDirectory()
    await page.getByRole('region', { name: '共享 Bot 列表', exact: true }).getByRole('button', { name: / · destination-weather$/, exact: true }).click()
    await expect(bot.getByRole('heading', { name: '目的地天气摘要', exact: true })).toBeVisible()
    const file = path.join(root, 'capabilities/weather-capability.json')
    const updatedWeatherGuide = '# 最新天气指引\n<不执行查询>\n  保留原始缩进与 **文本**。'
    const weather = JSON.parse(fs.readFileSync(file, 'utf8'))
    fs.writeFileSync(file, JSON.stringify({ ...weather, name: '更新后的目的地天气摘要', input_rule: updatedWeatherGuide }))
    await page.getByTestId('tab-scheduler').click()
    await showMapDirectory(page).then(() => page.getByRole('button', { name: '刷新全部', exact: true }).click())
    await showMapNodes(page).then(() => nodes.getByRole('button', { name: '广州出行天气 E', exact: true }).click())
    await openBotDirectory()
    await page.getByRole('region', { name: '共享 Bot 列表', exact: true }).getByRole('button', { name: / · destination-weather$/, exact: true }).click()
    await expect(bot.getByRole('heading', { name: '更新后的目的地天气摘要', exact: true })).toBeVisible()
    await page.getByTestId('tab-scheduler').click()
    fs.copyFileSync(path.join(examples, 'maps/another-trip.json'), path.join(root, 'plans/new-copy.json'))
    await showMapDirectory(page).then(() => page.getByRole('button', { name: '刷新全部', exact: true }).click())
    await expect(page.getByTestId('scheduler-map-list').locator('[data-map-file="new-copy.json"]')).toHaveText('另一张出行计划（人工示例）')
    await showMapNodes(page).then(() => nodes.getByRole('button', { name: '广州出行天气 E', exact: true }).click())
    fs.writeFileSync(file, '{invalid Bot JSON')
    await showMapDirectory(page).then(() => page.getByRole('button', { name: '刷新全部', exact: true }).click())
    await showMapNodes(page).then(() => nodes.getByRole('button', { name: '广州出行天气 E', exact: true }).click())
    await expect(details.getByRole('alert')).toContainText('destination-weather')
    fs.writeFileSync(file, JSON.stringify(weather))
    await showMapDirectory(page).then(() => page.getByRole('button', { name: '刷新全部', exact: true }).click())
    await showMapNodes(page).then(() => nodes.getByRole('button', { name: '广州出行天气 E', exact: true }).click())
    fs.unlinkSync(file)
    await showMapDirectory(page).then(() => page.getByRole('button', { name: '刷新全部', exact: true }).click())
    await showMapNodes(page).then(() => nodes.getByRole('button', { name: '广州出行天气 E', exact: true }).click())
    await expect(details.getByRole('alert')).toContainText('destination-weather')
    await page.getByTestId('server-button').click()
    await page.getByTestId('server-back').click()
    await expect(page.getByTestId('tab-scheduler')).toHaveAttribute('aria-selected', 'true')
    expect(server.herdrCalls()).toEqual([])
  })
}
