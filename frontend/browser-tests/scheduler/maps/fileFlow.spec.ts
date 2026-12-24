import fs from 'node:fs'
import path from 'node:path'
import { expect, test, type Locator } from '@playwright/test'
import { startServer, type E2EServer } from '../../support/support'

let server: E2EServer | undefined
test.afterEach(async () => { await server?.cleanup(); server = undefined })

async function checkLayout(graph: Locator) {
  const collisions = await graph.evaluate(el => {
    const labels = Array.from(el.querySelectorAll('button, .flow-pin'))
    const rects = labels.map(label => label.getBoundingClientRect())
    return labels.flatMap((label, i) => {
      const a = rects[i]
      const overlap = rects.findIndex((b, j) => i < j && a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top)
      return overlap < 0 ? [] : [[label.textContent, labels[overlap].textContent]]
    })
  })
  expect(collisions).toEqual([])
}

test('static handoffs preserve direct branches, nested scopes and each reading position', async ({ page }, info) => {
  server = await startServer({ separateCwd: true, herdr: {} })
  const maps = path.join(server.cwd, 'meta-data/workflow-maps'), bots = path.join(server.cwd, 'meta-data/bots')
  fs.mkdirSync(maps, { recursive: true }); fs.mkdirSync(bots, { recursive: true })
  const samples = path.resolve(import.meta.dirname, '../../../../meta-data/workflow-maps')
  const parents = [
    { file: 'create-task-v2.json', title: '创建task-V2', type: 'task', identity: 'created_task', producer: 'create_task' },
    { file: 'create-task-script-type.json', title: '创建task-script type', type: 'script', identity: 'created_script', producer: 'create_script' },
  ]
  for (const name of ['plan_workflow.json', 'create-bot-v2.json', ...parents.map(parent => parent.file)]) {
    fs.copyFileSync(path.join(samples, name), path.join(maps, name))
  }
  for (const [id, map_file] of Object.entries({ 'bot-map-create-bot-v2': 'create-bot-v2.json', prepare: 'prepare.json', publish: 'publish.json' })) {
    fs.writeFileSync(path.join(bots, `${id}.json`), JSON.stringify({ id, name: id, when: '', description: '', input_rule: '', output_rule: '', map_file }))
  }
  // Keep the inspector scrollable even when the compact reading view hides configuration.
  const planPath = path.join(maps, 'plan_workflow.json')
  const plan = JSON.parse(fs.readFileSync(planPath, 'utf8'))
  plan.nodes.outline.input_message = '先核对原始材料和交付范围。\n'.repeat(50)
  fs.writeFileSync(planPath, JSON.stringify(plan))
  const base = { dock: 'local', input_message: '', blocked_by: [] }
  const call = (title: string, bot_id: string) => ({ ...base, title, bot_id, inputs: { source: 'brief' } })
  const input = { source: { variable: 'document', mode: 'file', required: true } }
  const root = { title: '并行审阅', description: '', variables: [{ id: 'brief', description: '客户要求' }], inputs: { source: { ...input.source, variable: 'brief' } },
    nodes: { first: call('准备材料', 'prepare'), second: call('发布审阅', 'publish') } }
  const child = { title: '检查材料', description: '', variables: [{ id: 'document' }, { id: 'notes' }], inputs: input, outputs: { findings: 'notes' },
    nodes: { review: { ...base, title: '核对文件', bot_id: 'review', inputs: { draft: 'document' }, outputs: { findings: 'notes' } } } }
  const nested = { ...child, title: '准备审阅', nodes: { inside: { ...child.nodes.review, title: '复核内容', bot_id: 'publish', inputs: { source: 'document' } } } }
  const reviews = Object.fromEntries(Array.from({ length: 18 }, (_, i) => [`task_${i}`, { ...base, title: `审核 ${i}`, bot_id: 'review' }]))
  const long = { ...root, title: '长列表', nodes: { ...root.nodes, ...reviews },
    variables: [...root.variables, ...Array.from({ length: 28 }, (_, i) => ({ id: `note_${i}`, description: '材料说明。'.repeat(200) }))] }
  for (const [name, map] of Object.entries({ root, publish: child, prepare: nested, long })) fs.writeFileSync(path.join(maps, `${name}.json`), JSON.stringify(map))
  await page.setViewportSize({ width: 1860, height: 900 })
  await page.goto(server.baseURL)
  await page.getByTestId('tab-scheduler').click()
  const button = (name: string) => page.getByRole('button', { name, exact: true })
  const filesTab = page.getByRole('tab', { name: '文件流转' }), nodesTab = page.getByRole('tab', { name: '节点视图' })
  const graph = page.getByRole('group', { name: '文件流转图' })
  const details = page.getByRole('complementary', { name: '文件详情' })
  const list = page.getByRole('region', { name: '文件变量列表' })
  const capture = (name: string) => page.locator('.file-flow').screenshot({ path: info.outputPath(`${name}.png`) })
  const forbidden: string[] = []
  page.on('request', req => {
    const url = new URL(req.url())
    if (/^\/api\/(scheduler|workflow)\//.test(url.pathname) && (req.method() !== 'GET' || !url.pathname.startsWith('/api/scheduler/'))) forbidden.push(url.pathname)
  })
  await button('创建map').click()
  await expect(nodesTab).toHaveAttribute('aria-selected', 'true')
  const selected = page.getByRole('region', { name: '节点列表' }).getByRole('button', { name: /概要规划/ })
  await selected.click()
  const dependency = page.getByRole('group', { name: 'Map 依赖图' }).locator('g').first()
  await button('放大依赖图').click()
  const nodeView = await dependency.getAttribute('transform')
  const inspector = page.getByRole('complementary', { name: '节点检查器' })
  const scroll = (element: Locator) => element.evaluate(el => el.scrollTop)
  await inspector.hover(); await page.mouse.wheel(0, 210)
  await expect.poll(() => scroll(inspector)).toBeGreaterThan(0)
  const nodeTop = await scroll(inspector)
  await filesTab.click(); await nodesTab.click()
  await expect(dependency).toHaveAttribute('transform', nodeView!)
  expect(await scroll(inspector)).toBe(nodeTop)
  async function discard(accept: boolean) {
    const dialog = page.waitForEvent('dialog', { timeout: 3000 })
    const switching = filesTab.click()
    const question = await dialog
    expect(question.type()).toBe('confirm')
    if (accept) await question.accept(); else await question.dismiss()
    await switching
  }
  await button('修改Map 显示名称').click()
  const title = page.getByLabel('Map 显示名称', { exact: true })
  await title.fill('临时标题')
  await discard(false)
  await expect(title).toHaveValue('临时标题')
  await discard(true)
  await nodesTab.click()
  await expect(page.getByRole('heading', { name: '创建map', exact: true })).toBeVisible()
  await button('编辑 Map 公开规则').click()
  await expect(page.getByRole('form', { name: 'Map 公开规则' })).toHaveCount(1)
  const variables = page.getByRole('textbox', { name: 'variables JSON', exact: true })
  await variables.fill('[]')
  await discard(false)
  await expect(variables).toHaveValue('[]')
  await discard(true)
  await page.setViewportSize({ width: 1860, height: 1150 })
  await expect(button('文件 outline')).toHaveCount(1)
  await expect(button('发起 Map')).toBeVisible()
  await expect(button('检查')).toBeVisible()
  await expect(button('新增 node')).not.toBeVisible()
  await expect(inspector).not.toBeVisible()
  await expect(dependency).not.toBeVisible()
  await expect(button('文件 handoff')).toContainText('无下游引用')
  await expect(button('文件 created_map')).toContainText('流程交付')
  await checkLayout(graph)
  await capture('01-overview')
  const paths = graph.locator('.flow-lines path')
  const edges = await paths.evaluateAll(lines => lines.map(el => {
    const line = el as SVGPathElement, transform = line.getScreenCTM()!
    const buttons = Array.from(line.closest('[role="group"]')!.querySelectorAll('button'))
    const points = [0, line.getTotalLength()].map(length => line.getPointAtLength(length).matrixTransform(transform))
    if (points[0].x >= points[1].x) return 'not-left-to-right'
    const endpoints = points.map(p => {
      return buttons.find(b => {
        const box = b.getBoundingClientRect()
        return p.x >= box.left - 1 && p.x <= box.right + 1 && p.y >= box.top && p.y <= box.bottom
      })?.getAttribute('aria-label')
    })
    const hasArrow = getComputedStyle(line).markerEnd !== 'none'
    if (hasArrow !== endpoints[1]?.startsWith('文件 ')) return 'unexpected-arrow-placement'
    return endpoints.join(' → ')
  }))
  expect(edges.sort()).toEqual([
    '交接 概要规划与用户确认 → 文件 outline', '文件 outline → 交接 概要方案转换为业务 Map', '交接 概要方案转换为业务 Map → 文件 map',
    '文件 outline → 交接 prompt优化者——Map维度', '文件 map → 交接 prompt优化者——Map维度',
    '交接 prompt优化者——Map维度 → 文件 handoff', '交接 prompt优化者——Map维度 → 文件 created_map',
  ].sort())
  // Both incoming lines must meet one common inlet, and both outputs leave
  // one outlet, rather than implying two input-to-output pairs.
  const junctions = await button('交接 prompt优化者——Map维度').evaluate(label => {
    const bounds = label.getBoundingClientRect()
    const inlet = new Set<string>(), outlet = new Set<string>()
    for (const path of label.closest('[role="group"]')!.querySelectorAll<SVGPathElement>('.flow-lines path')) {
      for (const end of [false, true]) {
        const point = path.getPointAtLength(end ? path.getTotalLength() : 0).matrixTransform(path.getScreenCTM()!)
        if (point.y < bounds.top || point.y > bounds.bottom) continue
        if (Math.abs(point.x - (end ? bounds.left : bounds.right)) < 1) {
          const side = end ? inlet : outlet
          side.add(point.y.toFixed(1))
        }
      }
    }
    return { inlet: Array.from(inlet), outlet: Array.from(outlet) }
  })
  expect(junctions.inlet).toHaveLength(1)
  expect(junctions.outlet).toEqual(junctions.inlet)
  await button('文件 handoff').click()
  await expect(graph.locator('path[data-active]')).toHaveCount(4)
  await button('文件 outline').click()
  await capture('02-file')
  await expect(details).toContainText('文件来源')
  await expect(details).toContainText('使用此文件的节点')
  await expect(details).toContainText('概要方案转换为业务 Map（输入名：')
  await details.getByRole('button', { name: /prompt优化者/ }).click()
  await expect(button('文件 outline')).toHaveAttribute('aria-pressed', 'true')
  await expect(graph.locator('path[data-active]')).toHaveCount(4)
  await capture('03-work')
  await button('交接 概要规划与用户确认').click()
  await expect(graph.locator('path[data-active]')).toHaveCount(1)
  await expect(details).toContainText('outline')
  await button('放大文件流转图').click()
  const box = (await graph.boundingBox())!
  await page.mouse.move(box.x + 10, box.y + 12); await page.mouse.down()
  await page.mouse.move(box.x + 100, box.y + 50); await page.mouse.up()
  const view = graph.locator('.flow-scene')
  const moved = await view.evaluate(el => getComputedStyle(el).transform)
  await nodesTab.click(); await expect(selected).toHaveAttribute('aria-pressed', 'true')
  await filesTab.click(); await expect(view).toHaveCSS('transform', moved)
  for (const { file, title, type, identity, producer } of parents) {
    const response = await page.request.get(`${server.baseURL}/api/scheduler/maps/${file}`)
    expect(response.ok(), await response.text()).toBe(true)
    const parent = await response.json()
    expect(parent.variables).toContainEqual(expect.objectContaining({ id: 'target_type', default: { text: type } }))
    expect(parent.variables).not.toContainEqual(expect.objectContaining({ id: 'request' }))
    expect(parent.nodes[producer].outputs).toEqual({ [identity]: identity })
    expect(parent.nodes.create_bot_v2.inputs).toEqual({ target_type: 'target_type', target_ref: identity })
    expect(parent.outputs).toEqual({ [identity]: identity, created_bot: 'created_bot' })

    await button(title).click()
    await expect(graph.getByRole('button', { name: /^进入 调用创建bot-V2/ })).toBeEnabled()
    await button('适应画布').click()
    await expect(button('文件 request')).toHaveCount(0)
    await expect(button('文件 target_ref')).toHaveCount(0)
    await expect(button(`文件 ${identity}`)).toContainText('流程交付')
    await button(`文件 ${identity}`).click()
    await expect(details).toContainText(`父级变量 ${identity} → 流程输入 target_ref（必需 · 文本）`)
    await expect(details).toContainText('对齐 Bot 需求（输入名：target_ref）')
    await expect(details).toContainText('整体分层设计并创建 Bot（输入名：target_ref）')
    await checkLayout(graph); await capture(`04-child-${type}`)
    await button('文件 target_type').click()
    await expect(details).toContainText(`独立默认文本："${type}"`)
    await expect(details).toContainText('父级变量 target_type → 流程输入 target_type（必需 · 文本）')
  }
  await button('并行审阅').click()
  await expect(button('进入 准备材料')).toBeEnabled(); await expect(button('进入 发布审阅')).toBeEnabled()
  await button('适应画布').click(); await checkLayout(graph)
  await expect(button('文件 notes')).toHaveCount(2)
  await expect(button('文件 notes').first()).toContainText('父级未接收')
  await capture('05-parallel')
  await button('文件 brief').click()
  await button('进入 准备材料').click()
  await expect(button('进入 复核内容')).toBeEnabled()
  await button('适应画布').click(); await checkLayout(graph); await capture('06-nested')
  await button('进入 复核内容').click()
  const trail = page.getByRole('navigation', { name: '文件流转路径' })
  await expect(trail).toContainText('检查材料')
  await trail.getByRole('button', { name: '并行审阅' }).click()
  await expect(button('文件 brief')).toHaveAttribute('aria-pressed', 'true')
  await button('长列表').click()
  await expect(button('进入 准备材料')).toBeEnabled()
  await list.getByRole('button', { name: /note_27/ }).click()
  await expect(button('文件 note_27')).toBeInViewport()
  await details.hover(); await page.mouse.wheel(0, 220)
  await expect.poll(() => scroll(details)).toBeGreaterThan(0)
  const before = await Promise.all([scroll(list), scroll(details)])
  expect(before[0]).toBeGreaterThan(0)
  await nodesTab.click()
  const outline = page.getByRole('region', { name: '节点列表' })
  await outline.hover(); await page.mouse.wheel(0, 310)
  await expect.poll(() => scroll(outline)).toBeGreaterThan(0)
  const position = await scroll(outline)
  await filesTab.click()
  expect(await Promise.all([scroll(list), scroll(details)])).toEqual(before)
  await nodesTab.click(); expect(await scroll(outline)).toBe(position)
  await filesTab.click()
  await button('适应画布').click(); await button('进入 准备材料').click()
  await trail.getByRole('button', { name: '长列表' }).click()
  expect(await Promise.all([scroll(list), scroll(details)])).toEqual(before)
  await page.setViewportSize({ width: 390, height: 844 })
  await expect(filesTab).toBeVisible()
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390)
  await list.getByRole('button', { name: /brief/ }).click()
  await expect(button('文件 brief')).toBeInViewport()
  expect(forbidden).toEqual([])
  expect(server.herdrCalls()).toEqual([])
})
