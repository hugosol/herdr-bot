import { expect, test, type Page } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { startServer, writeSuite } from '../support/support'

const args = ['-e', 'process.stdout.write("first\\n  second\\n"); process.stderr.write("notice\\n")']
const declaration = `
[features.node.executable]
type = 'file'
entry = '${process.execPath}'
check_params = ${JSON.stringify(args)}
`

for (const mode of ['normal', 'config-only']) {
  test(`Config checks dependencies only on request and shares both streams without a pattern (${mode})`, async ({ page }, info) => {
    const configOnly = mode === 'config-only'
    const server = await startServer({
      separateCwd: true, nodePath: configOnly ? './missing/node.exe' : process.execPath,
      firstRunSetup: `[core.alpha.executable]\ntype = 'file'\nentry = './missing/other-name.exe'\n${configOnly ? declaration : ''}`,
    })
    try {
      if (!configOnly) {
        const suite = writeSuite(server, { id: 'inspect', name: 'Inspect', harness: 'omp' })
        fs.writeFileSync(path.join(suite, 'setup.toml'), declaration)
        await server.restart()
      }
      const local = fs.readFileSync(server.localConfigPath)
      const environment = `${server.baseURL}/api/config/environment`
      const checks: unknown[] = []
      page.context().on('request', request => {
        if (request.url() === `${environment}/check`) checks.push(request.postDataJSON())
      })
      async function open(target: Page) {
        await target.goto(`${server.baseURL}?layout=expanded`)
        if (!configOnly) await target.getByRole('tab', { name: 'config', exact: true }).click()
        const panel = target.getByRole('region', { name: '环境依赖' })
        await expect(panel.getByText('尚未检测')).toBeVisible()
        return panel
      }
      const panel = await open(page)
      const list = panel.getByRole('group', { name: '依赖清单' })
      const node = list.getByRole('group', { name: 'core.node', exact: true })
      const entry = list.getByRole('group', { name: 'core.alpha', exact: true })
      const row = list.getByRole('group', { name: 'features.node', exact: true })
      const marker = node.getByRole('img', { name: '启动必需' })
      const names = list.getByRole('group', { name: /^(core|features)\./ }).locator('summary code')
      await expect(names).toHaveText(['node', 'alpha', 'node'])
      await expect(marker).toBeVisible()
      await expect(marker).toHaveText('*')
      await expect(node.getByRole('img', { name: '用命令验证' })).toHaveAttribute('title', '用命令验证')
      await expect(entry.getByRole('img', { name: '仅检查入口' })).toHaveAttribute('title', '仅检查入口')
      await expect(row.getByRole('img', { name: '启动必需' })).toHaveCount(0)
      await expect(list.getByText('启动必需')).toBeVisible()
      await expect(list.getByText('用命令验证', { exact: true })).toBeVisible()
      await expect(list.getByText('仅检查入口', { exact: true })).toBeVisible()
      await list.screenshot({ path: info.outputPath('dependency-marks.png'), animations: 'disabled' })
      await node.locator('summary').click()
      await expect(node.getByText('验证方式')).toBeVisible()
      await expect(node.getByText('声明来源')).toHaveCount(0)
      await node.locator('summary').click()
      await expect(row.getByText('未检测', { exact: true })).toBeVisible()
      const parameters = row.getByText(JSON.stringify(args), { exact: true })
      await expect(parameters).toBeHidden()
      await row.locator('summary').click()
      await expect(parameters).toBeVisible()
      await expect(row.getByText('声明来源')).toBeVisible()
      await expect(row.getByText(configOnly ? 'builtin' : 'inspect', { exact: true })).toBeVisible()
      await expect(row.getByLabel('标准输出')).toHaveCount(0)
      const observer = await page.context().newPage()
      const other = await open(observer)
      await page.bringToFront()
      const start = panel.getByRole('button', { name: '检查依赖' })
      const dialog = page.getByRole('dialog', { name: '确认第三方探测命令' })
      if (!configOnly) {
        await start.click()
        await expect(dialog.getByText(JSON.stringify(args), { exact: true })).toBeVisible()
        expect(path.normalize(await dialog.locator('code').first().innerText())).toBe(path.normalize(process.execPath))
        await page.keyboard.press('Escape')
        await expect(dialog).not.toBeVisible()
        await expect(start).toBeFocused()
      }
      const initial = await (await page.request.get(environment)).json()
      expect(initial).toMatchObject({ checkedAt: null, running: false })
      expect(initial.dependencies).toContainEqual(expect.objectContaining({
        key: 'features.node', state: 'unchecked', checkParams: args, expectPattern: null, stdout: '', stderr: '',
        required: false, dependencies: [], sources: [configOnly ? 'builtin' : 'inspect'],
      }))
      expect(initial.dependencies).toContainEqual(expect.objectContaining({
        key: 'core.alpha', checkParams: null, required: false, state: 'unchecked',
      }))
      expect(initial.dependencies).toContainEqual(expect.objectContaining({
        key: 'core.node', checkParams: ['--version'], required: true, dependencies: [], sources: ['builtin'], state: 'unchecked',
      }))
      expect(checks).toEqual([])
      await panel.screenshot({ path: info.outputPath('before-check.png'), animations: 'disabled' })
      await start.click()
      if (!configOnly) await dialog.getByRole('button', { name: '确认并检查' }).click()
      await expect(row.getByText('通过', { exact: true })).toBeVisible()
      await expect(entry.getByText('检测失败', { exact: true })).toBeVisible()
      await expect(node.getByText(configOnly ? '检测失败' : '通过', { exact: true })).toBeVisible()
      await expect(marker).toBeVisible()
      await expect(names).toHaveText(['node', 'alpha', 'node'])
      await expect(row.getByLabel('标准输出')).toBeVisible()
      await expect(row.getByLabel('标准错误')).toBeVisible()
      expect(await row.getByLabel('标准输出').textContent()).toBe('first\n  second\n')
      expect(await row.getByLabel('标准错误').textContent()).toBe('notice\n')
      const completed = await (await page.request.get(environment)).json()
      expect(completed.checkedAt).toBeGreaterThan(0)
      expect(completed.running).toBe(false)
      const timestamp = new Date(completed.checkedAt).toISOString()
      await expect(panel.locator('time')).toHaveAttribute('datetime', timestamp)
      await expect(other.locator('time')).toHaveAttribute('datetime', timestamp)
      await expect(other.getByRole('group', { name: 'features.node' })).toContainText('通过')
      await observer.close()
      await page.setViewportSize({ width: 320, height: 900 })
      await panel.screenshot({ path: info.outputPath('after-check-mobile.png'), animations: 'disabled' })
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(320)
      expect(checks).toEqual([{ confirmation: initial.confirmation }])
      expect(fs.readFileSync(server.localConfigPath)).toEqual(local)
    } finally {
      await server.cleanup()
    }
  })
}
