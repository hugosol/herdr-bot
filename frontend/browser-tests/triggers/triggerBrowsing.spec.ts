import fs from 'node:fs'
import path from 'node:path'
import { expect, test } from '@playwright/test'
import { startServer } from '../support/support'
import { expectDraftAfterDoubleEscape } from '../support/ui'

test('browses configured Trigger definitions without changing files or executing a rule', async ({ page }, testInfo) => {
  const server = await startServer({ separateCwd: true, herdr: {} })
  try {
    const configMetadata = path.join(path.dirname(server.configPath), 'meta-data')
    const triggerFile = path.join(configMetadata, 'triggers.json')
    const botFile = path.join(server.cwd, 'meta-data', 'bots', 'review.json')
    const mapFile = path.join(server.cwd, 'meta-data', 'workflow-maps', 'review.json')
    const input = '  collect outcomes\r\n\tkeep the original notes  '
    const action = { type: 'send_message', target: { type: 'current_chief' }, input: 'diagnose only' }
    const triggerBytes = JSON.stringify([
      {
        id: 'review-reminder', enabled: false, condition: { type: 'cron', expression: '15 9 * * 1', time_zone: 'Asia/Shanghai' },
        action: { type: 'call_bot', bot_id: 'review', dock_id: 'review-dock', input, file_inputs: [{ id: 'notes', dock_id: 'source-dock', path: 'docs/notes.md' }] },
      },
      { id: 'invalid-reminder', enabled: false, condition: { type: 'once', at: false }, action },
      { id: 'year-end', name: '年终复盘', enabled: true, condition: { type: 'once', at: '2099-12-28T14:30:00+08:00' }, action },
      { id: 'startup', name: '检查待办事项', enabled: false, condition: { type: 'startup' }, action },
      { id: 'archive', name: '归档月报', enabled: false, condition: { type: 'once', at: '2020-12-28T16:20:15-05:00' }, action },
      { id: 'deployment-environment-availability-check', enabled: false, condition: { type: 'cron', expression: '*/7 * * * *', time_zone: 'UTC' }, action },
    ], null, 2) + '\n'
    const botBytes = JSON.stringify({ id: 'review', name: 'Review Bot', when: '', description: '', input_rule: '', output_rule: '', map_file: 'review.json' })
    const mapBytes = JSON.stringify({ title: 'Review process', description: '', variables: [{ id: 'document' }],
      inputs: { notes: { variable: 'document', mode: 'file', required: true } }, nodes: {} })
    for (const [file, content] of [[triggerFile, triggerBytes], [botFile, botBytes], [mapFile, mapBytes]]) {
      fs.mkdirSync(path.dirname(file), { recursive: true })
      fs.writeFileSync(file, content)
    }
    await server.restart()
    const writes: string[] = []
    page.on('request', request => {
      if (new URL(request.url()).pathname.startsWith('/api/') && request.method() !== 'GET') writes.push(`${request.method()} ${request.url()}`)
    })

    await page.goto(server.baseURL)
    await page.getByRole('tab', { name: 'bot', exact: true }).click()
    await page.keyboard.press('ArrowRight')
    await expect(page.getByRole('tab', { name: 'trigger', exact: true })).toBeFocused()
    const panel = page.getByRole('tabpanel', { name: 'trigger', exact: true })
    await expect(panel.getByRole('button', { name: '重新加载规则' })).toBeVisible()
    const list = panel.getByRole('region', { name: 'Trigger 列表', exact: true })
    const headings = list.getByRole('heading')
    for (const [index, name] of ['服务启动', '定时触发', '单次触发', '配置无效'].entries()) {
      await expect(headings.nth(index)).toHaveAccessibleName(name)
    }
    const cards = list.getByRole('listitem')
    const titles = ['检查待办事项', 'review-reminder', 'deployment-environment-availability-check', '年终复盘', '归档月报', 'invalid-reminder']
    await expect(cards).toHaveCount(titles.length)
    for (const [index, title] of titles.entries()) {
      await expect(cards.nth(index).getByRole('button', { name: title, exact: true })).toBeVisible()
    }
    const row = list.getByRole('button', { name: 'review-reminder', exact: true })
    await expect(row).toContainText('每周一 09:15')
    await expect(list.getByRole('button', { name: 'deployment-environment-availability-check' })).toContainText('*/7 * * * *')
    await expect(list.getByRole('button', { name: '年终复盘' })).toContainText('2099年12月28日 14:30')
    await expect(list.getByRole('button', { name: '归档月报' })).toContainText('2020年12月28日 16:20:15')
    await expect(cards.filter({ hasText: '已过期' })).toHaveText([/归档月报/])
    await expect(list).not.toContainText(/调用 Bot|发送消息|Review Bot|Review process|当前 chief|Asia\/Shanghai|UTC|已启用|已停用/)
    await expect(list.getByRole('switch', { name: 'review-reminder', exact: true })).not.toBeChecked()
    await expect(list.getByRole('switch', { name: '年终复盘', exact: true })).toBeChecked()
    await expect(cards.last().getByRole('switch')).toHaveCount(0)

    async function checkLayout(columns: 1 | 2) {
      const [first, second] = await cards.filter({ hasText: /年终复盘|归档月报/ }).evaluateAll(items => items.map(item => {
        const { left, right, top, bottom } = item.getBoundingClientRect()
        return { left, right, top, bottom }
      }))
      if (columns === 2) {
        expect(second.top).toBe(first.top)
        expect(second.left).toBeGreaterThanOrEqual(first.right)
      } else {
        expect(second.left).toBe(first.left)
        expect(second.top).toBeGreaterThanOrEqual(first.bottom)
      }
      expect(await list.evaluate(element => element.scrollWidth <= element.clientWidth)).toBe(true)
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true)
    }
    await checkLayout(2)
    await page.screenshot({ path: testInfo.outputPath('trigger-desktop-list.png'), fullPage: true, animations: 'disabled' })

    await row.click()
    const detail = panel.getByRole('region', { name: 'review-reminder', exact: true })
    await expect(detail.getByRole('heading', { name: 'review-reminder' })).toBeFocused()
    await expect(detail.getByRole('region', { name: '触发条件' })).toContainText('Asia/Shanghai')
    await expect(detail).toContainText('已停用')
    await expect(detail.getByText('调用 Bot', { exact: true })).toBeVisible()
    await expect(detail).toContainText('Bot：Review Bot')
    await expect(detail).toContainText('Map：Review process')
    const initialInput = detail.getByLabel('本次要求')
    await expect(initialInput).toBeVisible()
    expect(await initialInput.textContent()).toBe(input)
    await expect(detail.getByText('文件输入 notes', { exact: true })).toBeVisible()
    await expect(detail.getByText('docs/notes.md', { exact: true })).toBeVisible()
    await expect(detail).toContainText('source-dock')
    await expect(detail.getByRole('heading', { name: '有序降级' })).toHaveCount(0)
    await page.screenshot({ path: testInfo.outputPath('trigger-desktop-detail.png'), fullPage: true, animations: 'disabled' })
    await detail.getByRole('button', { name: /返回 Trigger 列表/ }).click()
    await expect(row).toBeFocused()

    await page.setViewportSize({ width: 320, height: 720 })
    await expect(page.getByRole('button', { name: '展开导航' })).toHaveAttribute('aria-expanded', 'false')
    await expect(page.getByRole('tab', { name: 'trigger', exact: true })).toBeInViewport()
    await expect(row).toBeVisible()
    await checkLayout(1)
    await page.screenshot({ path: testInfo.outputPath('trigger-mobile-list.png'), fullPage: true, animations: 'disabled' })
    await panel.getByRole('button', { name: 'invalid-reminder', exact: true }).click()
    const invalid = panel.getByRole('region', { name: 'invalid-reminder', exact: true })
    await expect(invalid.getByRole('alert')).toBeVisible()
    await expect(invalid.getByText('发送消息', { exact: true })).toBeVisible()
    await expect(invalid.getByLabel('原始定义')).toContainText('"at": false')
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(320)
    await page.screenshot({ path: testInfo.outputPath('trigger-mobile-invalid-detail.png'), fullPage: true, animations: 'disabled' })

    expect(writes).toEqual([])
    for (const [file, content] of [[triggerFile, triggerBytes], [botFile, botBytes], [mapFile, mapBytes]]) {
      expect(fs.readFileSync(file, 'utf8')).toBe(content)
    }
    expect(server.herdrCalls()).toEqual([])
  } finally {
    await server.cleanup()
  }
})

test('creates Trigger rules from an empty list using the shared editor without dispatch', async ({ page }, testInfo) => {
  const server = await startServer({ separateCwd: true, herdr: {} })
  try {
    const triggerFile = path.join(path.dirname(server.configPath), 'meta-data', 'triggers.json')
    const metadata = path.join(server.cwd, 'meta-data')
    fs.mkdirSync(path.join(metadata, 'bots'), { recursive: true })
    fs.mkdirSync(path.join(metadata, 'workflow-maps'), { recursive: true })
    fs.writeFileSync(path.join(metadata, 'bots', 'review.json'), JSON.stringify({
      id: 'review', name: 'Review Bot', when: '', description: '', input_rule: '', output_rule: '', map_file: 'review.json',
    }))
    fs.writeFileSync(path.join(metadata, 'workflow-maps', 'review.json'), JSON.stringify({ title: 'Review', description: '', variables: [], nodes: {} }))
    await page.goto(server.baseURL)
    await page.getByRole('tab', { name: 'trigger', exact: true }).click()
    const panel = page.getByRole('tabpanel', { name: 'trigger', exact: true })
    const create = panel.getByRole('button', { name: '新增 Trigger', exact: true })
    await expect(panel.getByText('没有配置 Trigger。')).toBeVisible()
    for (const exit of ['取消编辑', '← 返回 Trigger 列表']) {
      await create.click()
      await expect(panel.getByLabel('启用规则')).not.toBeChecked()
      await expect(panel.getByLabel('条件类型')).toHaveValue('startup')
      await expect(panel.getByLabel('动作类型')).toHaveValue('call_bot')
      await expect(panel.getByRole('button', { name: '保存规则' })).toBeDisabled()
      await panel.getByRole('button', { name: exit, exact: true }).click()
      await expect(create).toBeFocused()
      expect(fs.existsSync(triggerFile)).toBe(false)
    }
    await create.click()
    const id = await panel.getByRole('heading', { level: 2 }).innerText()
    expect(id).toMatch(/^trigger-[0-9-]+$/)
    await expect(panel.getByRole('heading', { level: 2 })).toBeFocused()
    const name = panel.getByRole('textbox', { name: '规则名称' })
    await name.fill('  审核提醒  ')
    await page.setViewportSize({ width: 390, height: 844 })
    const launch = panel.getByRole('button', { name: '编辑发起配置' })
    await launch.click()
    const dialog = page.getByRole('dialog', { name: '发起配置' })
    await dialog.getByLabel('发起类型').selectOption('map')
    await dialog.getByLabel('Bot', { exact: true }).selectOption({ label: 'Review Bot' })
    const input = dialog.getByLabel('本次要求')
    await input.fill('first draft')
    for (const field of [dialog.getByLabel('管理者 Task'), dialog.getByLabel('管理者 Dock'), input]) {
      expect(await field.evaluate(element => element.getBoundingClientRect().height)).toBeGreaterThanOrEqual(44)
    }
    expect(await dialog.evaluate(element => element.scrollWidth <= element.clientWidth)).toBe(true)
    await expectDraftAfterDoubleEscape(input, 'first draft')
    await dialog.getByRole('button', { name: '取消', exact: true }).click()
    await expect(launch).toBeFocused()
    await expect(panel.getByRole('button', { name: '保存规则' })).toBeDisabled()
    expect(fs.existsSync(triggerFile)).toBe(false)
    await panel.getByLabel('动作类型').selectOption('send_message')
    await panel.getByLabel('消息目标').selectOption('agent')
    await expect(panel.getByRole('button', { name: '保存规则' })).toBeDisabled()
    await panel.getByLabel('Agent ID').fill('owned-agent')
    await panel.getByLabel('消息正文').fill('  New message\nkeep whitespace  ')
    await panel.getByLabel('条件类型').selectOption('once')
    await panel.getByLabel('时间（RFC3339）').fill('invalid time')
    await panel.getByRole('button', { name: '保存规则' }).click()
    await expect(panel.getByRole('alert')).toBeVisible()
    await expect(panel.getByLabel('消息正文')).toHaveValue('  New message\nkeep whitespace  ')
    expect(fs.existsSync(triggerFile)).toBe(false)
    await panel.getByLabel('时间（RFC3339）').fill('2099-12-01T09:00:00Z')
    for (const width of [1280, 320]) {
      await page.setViewportSize({ width, height: 900 })
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(width)
      await page.screenshot({ path: testInfo.outputPath(`trigger-create-${width}.png`), fullPage: true, animations: 'disabled' })
    }
    await panel.getByRole('button', { name: '保存规则' }).click()
    await expect(panel.getByText('规则已保存并生效。')).toBeVisible()
    const original = JSON.parse(fs.readFileSync(triggerFile, 'utf8'))[0]
    expect(original).toEqual({ id, name: '审核提醒', enabled: false, condition: { type: 'once', at: '2099-12-01T09:00:00Z' },
      action: { type: 'send_message', target: { type: 'agent', agent_id: 'owned-agent' }, input: '  New message\nkeep whitespace  ' } })
    await expect(panel.getByRole('region', { name: '审核提醒', exact: true })).toContainText(id)
    await panel.getByRole('button', { name: '编辑规则', exact: true }).click()
    await expect(name).toHaveValue('审核提醒')
    await name.fill('周一审核提醒')
    await panel.getByLabel('消息正文').fill('Edited after creation')
    await panel.getByRole('button', { name: '保存规则' }).click()
    await expect(panel.getByText('规则已保存并生效。')).toBeVisible()
    await expect(panel.getByRole('heading', { name: '周一审核提醒' })).toBeVisible()
    const edited = { ...original, name: '周一审核提醒', action: { ...original.action, input: 'Edited after creation' } }
    expect(JSON.parse(fs.readFileSync(triggerFile, 'utf8'))).toEqual([edited])
    await panel.getByRole('button', { name: /返回 Trigger 列表/ }).click()
    await create.click()
    const secondId = await panel.getByRole('heading', { level: 2 }).innerText()
    expect(secondId).not.toBe(id)
    await panel.getByLabel('动作类型').selectOption('send_message')
    await panel.getByLabel('条件类型').selectOption('cron')
    await panel.getByLabel('Cron 表达式').fill('0 9 * * 1')
    await panel.getByLabel('消息正文').fill('second rule')
    await panel.getByRole('button', { name: '保存规则' }).click()
    await expect(panel.getByText('规则已保存并生效。')).toBeVisible()
    const second = {
      id: secondId, enabled: false, condition: { type: 'cron', expression: '0 9 * * 1', time_zone: 'UTC' },
      action: { type: 'send_message', target: { type: 'current_chief' }, input: 'second rule' },
    }
    expect(JSON.parse(fs.readFileSync(triggerFile, 'utf8'))).toEqual([edited, second])
    await panel.getByRole('button', { name: /返回 Trigger 列表/ }).click()
    const renamed = panel.getByRole('button', { name: '周一审核提醒', exact: true })
    const toggle = panel.getByRole('switch', { name: '周一审核提醒', exact: true })
    await expect(toggle).not.toBeChecked()
    await toggle.click()
    await expect(toggle).toBeChecked()
    await expect(toggle).toBeEnabled()
    const enabled = { ...edited, enabled: true }
    expect(JSON.parse(fs.readFileSync(triggerFile, 'utf8'))).toEqual([enabled, second])
    await renamed.click()
    await expect(panel.getByText('已启用', { exact: true })).toBeVisible()
    const remove = panel.getByRole('button', { name: '删除规则' })
    await expect(remove).toBeVisible()
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(320)
    await page.screenshot({ path: testInfo.outputPath('named-rule-320.png'), fullPage: true, animations: 'disabled' })
    let confirmation = ''
    page.once('dialog', dialog => {
      confirmation = dialog.message()
      return dialog.dismiss()
    })
    await remove.click()
    expect(confirmation).toContain(edited.name)
    expect(confirmation).toContain(id)
    await expect(remove).toBeEnabled()
    expect(JSON.parse(fs.readFileSync(triggerFile, 'utf8'))).toEqual([enabled, second])
    page.once('dialog', dialog => dialog.accept())
    await remove.click()
    const remaining = panel.getByRole('button', { name: secondId, exact: true })
    await expect(remaining).toBeVisible()
    await expect(renamed).toHaveCount(0)
    expect(JSON.parse(fs.readFileSync(triggerFile, 'utf8'))).toEqual([second])
    await remaining.click()
    page.once('dialog', dialog => dialog.accept())
    await remove.click()
    await expect(panel.getByText('没有配置 Trigger。')).toBeVisible()
    expect(JSON.parse(fs.readFileSync(triggerFile, 'utf8'))).toEqual([])
    expect(server.herdrCalls()).toEqual([])
  } finally {
    await server.cleanup()
  }
})

test('AH19 edits and reloads Trigger rules without dispatching them', async ({ page, request }, testInfo) => {
  const server = await startServer({ separateCwd: true, herdr: {} })
  try {
    const root = path.dirname(server.configPath)
    const triggerFile = path.join(root, 'meta-data', 'triggers.json')
    const dockPath = path.join(root, 'work')
    fs.mkdirSync(dockPath, { recursive: true })
    const dockResponse = await request.post(`${server.baseURL}/api/docks`, { data: { id: 'work', path: dockPath } })
    expect(dockResponse.status()).toBe(200)

    const botDirectory = path.join(server.cwd, 'meta-data', 'bots')
    const mapDirectory = path.join(server.cwd, 'meta-data', 'workflow-maps')
    fs.mkdirSync(botDirectory, { recursive: true })
    fs.mkdirSync(mapDirectory, { recursive: true })
    const botFields = { when: '', description: '', input_rule: '', output_rule: '' }
    for (const [id, name, prompt] of [['first', 'First Task', 'first default'], ['second', 'Second Task', 'second default']]) {
      const response = await request.post(`${server.baseURL}/api/tasks`, { data: {
        name, taskType: 'normal', harness: 'omp', model: 'default', thinking: 'default', skill: null, prompt,
        defaultDock: 'work',
      } })
      expect(response.status()).toBe(200)
      const tasks: { name: string; id: string }[] = (await response.json()).tasks
      fs.writeFileSync(path.join(botDirectory, `${id}.json`), JSON.stringify({ ...botFields, id, name, task_id: tasks.find(task => task.name === name)!.id }))
    }
    fs.writeFileSync(path.join(botDirectory, 'diagram.json'), JSON.stringify({ ...botFields, id: 'diagram', name: 'Diagram Bot', map_file: 'diagram.json' }))
    fs.writeFileSync(path.join(botDirectory, 'unbound.json'), JSON.stringify({ ...botFields, id: 'unbound', name: 'No target' }))
    fs.writeFileSync(path.join(mapDirectory, 'diagram.json'), JSON.stringify({ title: 'Diagram', description: '', variables: [], nodes: {} }))
    fs.mkdirSync(path.dirname(triggerFile), { recursive: true })
    const rules = [
      { id: 'edit-me', enabled: false, condition: { type: 'startup' }, action: { type: 'call_bot', bot_id: 'first', dock_id: 'work', input: 'original input', file_inputs: [] } },
      { id: 'read-message', enabled: false, condition: { type: 'startup' }, action: { type: 'send_message', target: { type: 'current_chief' }, input: 'original chief message' } },
    ]
    const original = JSON.stringify(rules)
    fs.writeFileSync(triggerFile, original)
    await server.restart()

    await page.goto(server.baseURL)
    await page.getByRole('tab', { name: 'trigger', exact: true }).click()
    const panel = page.getByRole('tabpanel', { name: 'trigger', exact: true })
    await panel.getByRole('button', { name: 'edit-me', exact: true }).click()
    const detail = panel.getByRole('region', { name: 'edit-me', exact: true })
    const edit = detail.getByRole('button', { name: '编辑规则' })
    const launch = detail.getByRole('button', { name: '编辑发起配置' })
    const reload = panel.getByRole('button', { name: '重新加载规则' })
    const dialog = page.getByRole('dialog', { name: '发起配置' })
    await edit.click()
    await expect(reload).toBeDisabled()
    await launch.click()
    await expect(dialog.getByLabel('发起类型')).toBeFocused()
    await expect(dialog.getByLabel('Task prompt')).toHaveValue('first default')
    await dialog.getByLabel('Task prompt').fill('discard this')
    await expectDraftAfterDoubleEscape(dialog.getByLabel('Task prompt'), 'discard this')
    await dialog.getByRole('button', { name: '取消', exact: true }).click()
    await expect(dialog).toBeHidden()
    await expect(launch).toBeFocused()
    expect(fs.readFileSync(triggerFile, 'utf8')).toBe(original)

    await launch.click()
    await expect(dialog.getByRole('option', { name: 'No target' })).toHaveCount(0)
    await dialog.getByLabel('发起类型').selectOption('map')
    await dialog.getByLabel('Bot', { exact: true }).selectOption('diagram')
    await expect(dialog.getByLabel('本次要求')).toHaveValue('')
    await expect(dialog.getByLabel('Task prompt')).toHaveCount(0)
    await dialog.getByLabel('发起类型').selectOption('task')
    await dialog.getByLabel('Bot', { exact: true }).selectOption('first')
    await expect(dialog.getByLabel('Dock', { exact: true })).toHaveValue('work')
    await dialog.getByLabel('Task prompt').fill('frozen instruction')
    await dialog.getByLabel('初始 input（可为空）').fill('frozen input')
    await expect(dialog.getByLabel('Herdr Workspace')).toHaveCount(0)
    await dialog.getByLabel('Bot', { exact: true }).selectOption('second')
    await expect(dialog.getByLabel('Task prompt')).toHaveValue('frozen instruction')
    await expect(dialog.getByLabel('初始 input（可为空）')).toHaveValue('frozen input')
    await dialog.getByLabel('Dock', { exact: true }).selectOption('')
    await dialog.getByRole('button', { name: '确认发起配置' }).click()
    await expect(dialog.getByRole('alert')).toBeVisible()
    await expect(dialog.getByLabel('Task prompt')).toHaveValue('frozen instruction')
    await dialog.getByLabel('Dock', { exact: true }).selectOption('work')
    await dialog.screenshot({ path: testInfo.outputPath('trigger-launch-dialog.png'), animations: 'disabled' })
    await dialog.getByRole('button', { name: '确认发起配置' }).click()
    await expect(dialog).toBeHidden()
    await expect(detail.getByLabel('Task prompt')).toHaveText('frozen instruction')
    expect(fs.readFileSync(triggerFile, 'utf8')).toBe(original)

    await detail.getByLabel('启用规则').check()
    await detail.getByLabel('条件类型').selectOption('once')
    await detail.getByLabel('时间（RFC3339）').fill('invalid time')
    await detail.getByRole('button', { name: '保存规则' }).click()
    await expect(panel.getByRole('alert')).toBeVisible()
    await expect(detail.getByLabel('时间（RFC3339）')).toHaveValue('invalid time')
    expect(fs.readFileSync(triggerFile, 'utf8')).toBe(original)
    await detail.getByLabel('时间（RFC3339）').fill('2099-12-01T09:00:00Z')
    await detail.getByRole('button', { name: '保存规则' }).click()
    await expect(panel.getByText('规则已保存并生效。')).toBeVisible()
    await expect(detail).toContainText('调用 Bot')
    await expect(detail).toContainText('Second Task')
    await expect(detail.getByLabel('Task prompt')).toHaveText('frozen instruction')
    await expect(detail.getByLabel('初始输入')).toHaveText('frozen input')
    await detail.screenshot({ path: testInfo.outputPath('trigger-readonly-snapshot.png'), animations: 'disabled' })
    const saved = JSON.parse(fs.readFileSync(triggerFile, 'utf8'))
    expect(saved[0]).toEqual({ id: 'edit-me', enabled: true, condition: { type: 'once', at: '2099-12-01T09:00:00Z' }, action: {
      type: 'call_bot', bot_id: 'second', dock_id: 'work', input: 'frozen input', file_inputs: [],
      task_launch: { harness: 'omp', suite: null, model: 'default', thinking: 'default', skill: null, prompt: 'frozen instruction' },
    } })

    await detail.getByRole('button', { name: /返回 Trigger 列表/ }).click()
    await panel.getByRole('button', { name: 'read-message', exact: true }).click()
    const message = panel.getByRole('region', { name: 'read-message', exact: true })
    await message.getByRole('button', { name: '编辑规则' }).click()
    await expect(message.getByLabel('动作类型')).toHaveValue('send_message')
    await expect(message.getByLabel('消息正文')).toHaveValue('original chief message')
    await message.getByLabel('消息正文').fill('discard this message')
    await expect(message.getByRole('button', { name: '编辑发起配置' })).toHaveCount(0)
    await message.getByLabel('启用规则').check()
    await message.getByRole('button', { name: '取消编辑' }).click()
    await expect(message.getByText('已停用')).toBeVisible()
    expect(JSON.parse(fs.readFileSync(triggerFile, 'utf8'))[1]).toEqual(rules[1])

    const externalRules = [saved[0], { ...rules[1], action: { ...rules[1].action, input: 'reloaded text' } }]
    fs.writeFileSync(triggerFile, 'invalid JSON')
    await reload.click()
    await expect(panel.getByRole('alert')).toBeVisible()
    await expect(message.getByLabel('消息正文')).toHaveText('original chief message')
    fs.writeFileSync(triggerFile, JSON.stringify(externalRules))
    await reload.click()
    await expect(panel.getByText('规则已重新加载。')).toBeVisible()
    await expect(message.getByLabel('消息正文')).toHaveText('reloaded text')
    const body = '  修改正文\n\n保留空行与空格  '
    for (const width of [1440, 768, 390]) {
      await page.setViewportSize({ width, height: 900 })
      await message.getByRole('button', { name: '编辑规则' }).click()
      await message.getByRole('textbox', { name: '消息正文' }).fill(body)
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(width)
      await page.screenshot({ path: testInfo.outputPath('trigger-message-edit-' + width + '.png'), fullPage: true, animations: 'disabled' })
      await message.getByRole('button', { name: '保存规则' }).click()
      await expect(panel.getByText('规则已保存并生效。')).toBeVisible()
      expect(await message.getByLabel('消息正文').textContent()).toBe(body)
      const persisted = JSON.parse(fs.readFileSync(triggerFile, 'utf8'))
      expect(persisted[1]).toEqual({ ...rules[1], action: { ...rules[1].action, input: body } })
    }

    await message.getByRole('button', { name: '编辑规则' }).click()
    await message.getByLabel('消息目标').selectOption('agent')
    await expect(message.getByRole('button', { name: '保存规则' })).toBeDisabled()
    await message.getByLabel('Agent ID').fill('exact-durable-agent')
    await message.getByRole('button', { name: '保存规则' }).click()
    await expect(message.getByText('Agent：exact-durable-agent')).toBeVisible()
    expect(JSON.parse(fs.readFileSync(triggerFile, 'utf8'))[1].action).toEqual({
      type: 'send_message', target: { type: 'agent', agent_id: 'exact-durable-agent' }, input: body,
    })
    await message.getByRole('button', { name: '编辑规则' }).click()
    await message.getByLabel('消息正文').fill('must not overwrite the Bot')
    await message.getByLabel('动作类型').selectOption('call_bot')
    await expect(message.getByRole('button', { name: '保存规则' })).toBeDisabled()
    await message.getByRole('button', { name: '编辑发起配置' }).click()
    await dialog.getByLabel('发起类型').selectOption('task')
    await dialog.getByLabel('Bot', { exact: true }).selectOption('first')
    await dialog.getByLabel('初始 input（可为空）').fill('new Bot input')
    await dialog.getByRole('button', { name: '确认发起配置' }).click()
    await expect(dialog).toBeHidden()
    await message.getByRole('button', { name: '保存规则' }).click()
    await expect(panel.getByText('规则已保存并生效。')).toBeVisible()
    await expect(message.getByLabel('初始输入')).toHaveText('new Bot input')
    expect(JSON.parse(fs.readFileSync(triggerFile, 'utf8'))[1].action).toMatchObject({ type: 'call_bot', bot_id: 'first', input: 'new Bot input' })
    await message.getByRole('button', { name: '编辑规则' }).click()
    await message.getByLabel('动作类型').selectOption('send_message')
    await expect(message.getByLabel('消息目标')).toHaveValue('current_chief')
    await message.getByLabel('消息正文').fill('new chief message')
    await message.getByRole('button', { name: '保存规则' }).click()
    await expect(panel.getByText('规则已保存并生效。')).toBeVisible()
    await expect(message.getByLabel('消息正文')).toHaveText('new chief message')
    expect(JSON.parse(fs.readFileSync(triggerFile, 'utf8'))[1]).toEqual({ ...rules[1], action: {
      type: 'send_message', target: { type: 'current_chief' }, input: 'new chief message',
    } })
    expect(server.herdrCalls()).toEqual([])
  } finally {
    await server.cleanup()
  }
})
