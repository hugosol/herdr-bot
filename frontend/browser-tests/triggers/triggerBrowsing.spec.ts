import fs from 'node:fs'
import path from 'node:path'
import { expect, test } from '@playwright/test'
import { startServer } from '../support/support'

test('browses configured Trigger definitions without changing files or executing a rule', async ({ page }, testInfo) => {
  const server = await startServer({ separateCwd: true, herdr: {} })
  try {
    const configMetadata = path.join(path.dirname(server.configPath), 'meta-data')
    const triggerFile = path.join(configMetadata, 'triggers.json')
    const botFile = path.join(server.cwd, 'meta-data', 'bots', 'review.json')
    const mapFile = path.join(server.cwd, 'meta-data', 'workflow-maps', 'review.json')
    const input = '  collect outcomes\r\n\tkeep the original notes  '
    const triggerBytes = JSON.stringify([
      {
        id: 'review-reminder', enabled: false, condition: { type: 'cron', expression: '15 9 * * 1', time_zone: 'Asia/Shanghai' },
        action: { type: 'call_bot', bot_id: 'review', zone_id: 'review-zone', input, file_inputs: [{ id: 'notes', zone_id: 'source-zone', path: 'docs/notes.md' }] },
        fallbacks: [
          { on: { domain: 'map', error: 'AgentStartRejected' }, action: { type: 'send_message', target: { type: 'chat', chat_id: 'chat-archive' }, input: 'first fallback' } },
          { on: { domain: 'chat', error: 'ChiefAbsent' }, action: { type: 'send_message', target: { type: 'current_chief' }, input: 'second fallback' } },
        ],
      },
      { id: 'invalid-reminder', enabled: false, condition: { type: 'once', at: false }, action: { type: 'send_message', target: { type: 'current_chief' }, input: 'diagnose only' }, fallbacks: [] },
    ], null, 2) + '\n'
    const botBytes = JSON.stringify({ id: 'review', name: 'Review Bot', when: '', description: '', input_rule: '', output_rule: '', map_file: 'review.json' })
    const mapBytes = JSON.stringify({ title: 'Review process', description: '', nodes: {} })
    for (const [file, content] of [[triggerFile, triggerBytes], [botFile, botBytes], [mapFile, mapBytes]]) {
      fs.mkdirSync(path.dirname(file), { recursive: true })
      fs.writeFileSync(file, content)
    }
    await server.restart()
    const writes: string[] = []
    page.on('request', request => {
      if (new URL(request.url()).pathname.startsWith('/api/') && request.method() !== 'GET') writes.push(`${request.method()} ${request.url()}`)
    })

    await page.goto(`${server.baseURL}?layout=expanded`)
    const scheduler = page.getByRole('tab', { name: 'scheduler', exact: true })
    await scheduler.click()
    await page.keyboard.press('ArrowRight')
    await expect(page.getByRole('tab', { name: 'trigger', exact: true })).toBeFocused()
    const panel = page.getByRole('tabpanel', { name: 'trigger', exact: true })
    await expect(panel.getByText('当前为只读页面。直接修改配置文件后，需要重启服务才能生效。', { exact: true })).toBeVisible()
    const row = panel.getByRole('button', { name: 'review-reminder', exact: true })
    await expect(row).toContainText('Bot：Review Bot')
    await expect(row).toContainText('Map：Review process')
    await expect(row).toContainText('已停用')
    await expect(panel.getByRole('button', { name: 'invalid-reminder', exact: true })).toContainText('无效')
    await page.screenshot({ path: testInfo.outputPath('trigger-desktop-list.png'), fullPage: true, animations: 'disabled' })

    await row.click()
    const detail = panel.getByRole('region', { name: 'review-reminder', exact: true })
    await expect(detail.getByRole('heading', { name: 'review-reminder' })).toBeFocused()
    await expect(detail.getByRole('region', { name: '触发条件' })).toContainText('Asia/Shanghai')
    const initialInput = detail.getByLabel('初始输入')
    await expect(initialInput).toBeVisible()
    expect(await initialInput.textContent()).toBe(input)
    await expect(detail.getByRole('list', { name: '文件输入' })).toContainText('docs/notes.md')
    const choices = detail.getByRole('list', { name: '有序降级' }).getByRole('listitem')
    await expect(choices.nth(0)).toContainText('Chat：chat-archive')
    await expect(choices.nth(0)).toContainText('first fallback')
    await expect(choices.nth(1)).toContainText('当前 chief')
    await expect(choices.nth(1)).toContainText('second fallback')
    await page.screenshot({ path: testInfo.outputPath('trigger-desktop-detail.png'), fullPage: true, animations: 'disabled' })
    await detail.getByRole('button', { name: /返回 Trigger 列表/ }).click()
    await expect(row).toBeFocused()

    await page.setViewportSize({ width: 320, height: 720 })
    await page.getByRole('button', { name: '收起导航' }).click()
    await expect(page.getByRole('tab', { name: 'trigger', exact: true })).toBeInViewport()
    await expect(row).toBeVisible()
    await page.screenshot({ path: testInfo.outputPath('trigger-mobile-list.png'), fullPage: true, animations: 'disabled' })
    await panel.getByRole('button', { name: 'invalid-reminder', exact: true }).click()
    const invalid = panel.getByRole('region', { name: 'invalid-reminder', exact: true })
    await expect(invalid.getByRole('alert')).toBeVisible()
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
