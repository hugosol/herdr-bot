import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, test } from '@playwright/test'
import { startServer } from '../support/support'

test.use({ launchOptions: process.env.RUST_SCRIPT_CHROME ? { executablePath: process.env.RUST_SCRIPT_CHROME } : {} })

const release = fileURLToPath(new URL('../../../meta-data/', import.meta.url))
const mapFile = 'create-bot-v2.json'
const stages = [
  { node: 'align_requirements', file: 'bot-1794846408546638600-12332-0.json', bot: 'align-bot-requirements-v2', task: 'task-18e892cb6456b0d0-0' },
  { node: 'design_and_create', file: 'bot-1794850150349270100-12332-3.json', bot: 'bot-task-18e89651aa593290-1', task: 'task-18e89651aa593290-1' },
] as const

// Inspect the shipped standalone Map, not a live Run. Both nodes need the original
// request; the second also needs the first node's handoff, not a configuration copy.
test('P23 创建 Bot V2：核对两阶段材料交接、Task 绑定及完整定义，浏览不启动 Run', async ({ page, browser, request }, info) => {
  const server = await startServer({ separateCwd: true, herdr: {} })
  const record: Record<string, unknown> = { browser: browser.version(), passed: false, processesExited: false }
  try {
    const maps = path.join(server.cwd, 'meta-data/workflow-maps')
    const bots = path.join(server.cwd, 'meta-data/bots')
    fs.mkdirSync(maps, { recursive: true })
    fs.mkdirSync(bots, { recursive: true })
    fs.copyFileSync(path.join(release, 'tasks.json'), server.storageFile)
    const suite = 'codebase-exploration-omp'
    const suiteRoot = path.join(path.dirname(server.configPath), 'meta-data', 'suites', suite)
    fs.mkdirSync(suiteRoot, { recursive: true })
    for (const file of ['suite.json', 'tasks.json']) {
      fs.copyFileSync(path.join(release, 'suites', suite, file), path.join(suiteRoot, file))
    }
    await server.restart()
    fs.copyFileSync(path.join(release, 'workflow-maps', mapFile), path.join(maps, mapFile))
    for (const { file } of stages) fs.copyFileSync(path.join(release, 'bots', file), path.join(bots, file))

    const response = await request.get(`${server.baseURL}/api/scheduler/maps/${mapFile}`)
    expect(response.status()).toBe(200)
    const map = await response.json()
    record.maps = { [mapFile]: map }
    const shippedMap = JSON.parse(fs.readFileSync(path.join(release, 'workflow-maps', mapFile), 'utf8'))
    expect(map).toEqual(shippedMap)
    expect(map.inputs).toEqual({ request: { variable: 'request', mode: 'file', required: true } })
    expect(map.outputs).toEqual({ created_bot: 'created_bot' })
    expect(Object.keys(map.nodes).sort()).toEqual(stages.map(stage => stage.node))
    expect(map.nodes.align_requirements).toMatchObject({
      blocked_by: [], inputs: { request: 'request' }, outputs: { bot_requirements: 'bot_requirements' },
    })
    expect(map.nodes.design_and_create).toMatchObject({
      blocked_by: ['align_requirements'],
      inputs: { request: 'request', bot_requirements: 'bot_requirements' },
      outputs: { created_bot: 'created_bot' },
    })

    await page.goto(server.baseURL)
    await page.getByTestId('tab-scheduler').click()
    await page.getByRole('button', { name: map.title, exact: true }).click()
    const preview = page.getByRole('region', { name: 'Map 预览', exact: true })
    await expect(preview.getByRole('region', { name: 'Map 输入规则' })).toContainText('request（必需）')
    await expect(preview.getByRole('region', { name: 'Map 输出规则' })).toContainText('created_bot')
    const nodes = preview.getByRole('region', { name: '节点列表' })
    const details = preview.getByRole('region', { name: 'node 详情' })
    for (const { node, bot } of stages) {
      const definition = map.nodes[node]
      expect(definition).toMatchObject({ bot_id: bot, auto_approved: false, end_node: false })
      await nodes.getByRole('button', { name: `${definition.title} ${node}`, exact: true }).click()
      await expect(details.getByText(bot, { exact: true })).toBeVisible()
      for (const rule of ['inputs', 'outputs']) {
        const region = details.getByRole('region', { name: rule, exact: true })
        expect(JSON.parse(await region.locator('pre').innerText())).toEqual(definition[rule])
      }
    }
    await page.getByRole('button', { name: '开始', exact: true }).click()
    const launch = page.getByRole('form', { name: '发起 Run' })
    await expect(launch.getByRole('textbox', { name: '本次要求', exact: true })).toBeVisible()
    const binding = launch.getByRole('group', { name: 'Run 文件输入绑定' }).getByRole('textbox')
    await expect(binding).toHaveAccessibleName(/request.*必需/)
    await page.screenshot({ path: info.outputPath(`${mapFile}.png`), fullPage: true })

    const { tasks } = await server.getTasks()
    const definitions: Record<string, unknown> = {}
    record.expected = definitions
    for (const { file, bot, task } of stages) {
      const shipped = JSON.parse(fs.readFileSync(path.join(release, 'bots', file), 'utf8'))
      expect(shipped).toMatchObject({ id: bot, task_id: task })
      const target = tasks.find(item => item.id === task)
      expect(target).toMatchObject({ taskType: 'normal' })
      const edit = await request.post(`${server.baseURL}/api/scheduler/bots/edit`, { data: { id: bot } })
      expect(edit.status()).toBe(200)
      const actual = await edit.json()
      definitions[bot] = actual
      expect(JSON.parse(actual.revision.original)).toEqual(shipped)
      const { id, ...content } = shipped
      expect(actual.content).toEqual(content)

      await page.goto(server.baseURL)
      await page.getByTestId('tab-bot').click()
      await page.getByRole('button', { name: `${shipped.name} · ${id}`, exact: true }).click()
      const botPreview = page.getByRole('region', { name: 'Bot 预览', exact: true })
      await expect(botPreview.getByRole('button', { name: `打开 Task：${target!.name}`, exact: true })).toBeEnabled()
      for (const field of ['when', 'description', 'input_rule', 'output_rule']) {
        await botPreview.getByRole('button', { name: field, exact: true }).click()
        await expect(botPreview.getByRole('region', { name: field, exact: true })).toHaveText(shipped[field])
      }
      await page.screenshot({ path: info.outputPath(`${id}.png`), fullPage: true })
      await page.getByRole('button', { name: '编辑 Bot', exact: true }).click()
      await expect(page.getByRole('combobox', { name: 'Task', exact: true })).toHaveValue(`task:${task}`)
      const { group: _group, ...editable } = content
      expect(JSON.parse(await page.getByLabel('Bot 内容 JSON', { exact: true }).inputValue())).toEqual(editable)
    }
    record.calls = server.herdrCalls()
    record.tabs = server.herdrTabs()
    expect(record.calls).toEqual([])
    expect(record.tabs).toEqual([])
    record.passed = true
  } finally {
    record.diagnostics = server.diagnostics()
    try { await server.cleanup(); record.processesExited = true }
    finally {
      fs.writeFileSync(info.outputPath('P23-evidence.json'), JSON.stringify(record, null, 2))
      const destination = process.env.RUST_SCRIPT_ACCEPTANCE_DIR
      if (destination) { fs.mkdirSync(destination, { recursive: true }); fs.cpSync(info.outputDir, path.join(destination, 'P23'), { recursive: true }) }
    }
  }
})
