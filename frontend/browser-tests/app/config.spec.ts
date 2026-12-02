import { expect, test } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { startServer } from '../support/support'

test('Config follows Trigger and displays the running server configuration read-only', async ({ page }, testInfo) => {
  const server = await startServer({ separateCwd: true })
  try {
    const longNote = 'configpathsegment'.repeat(18) + 'end'
    const local = fs.readFileSync(server.localConfigPath, 'utf8') +
      `\n[herdr]\nworkspace_name = 'config-browser-workspace'\n\n[values]\nbrowser_note = '${longNote}'\n`
    fs.writeFileSync(server.localConfigPath, local)
    await server.restart()
    const changed = local.replace('config-browser-workspace', 'only-on-disk')
    fs.writeFileSync(server.localConfigPath, changed)

    await page.goto(`${server.baseURL}?layout=expanded`)
    await page.getByRole('tab', { name: 'trigger', exact: true }).click()
    const configResponse = page.waitForResponse(response =>
      new URL(response.url()).pathname === '/api/config' && response.request().method() === 'GET')
    await page.keyboard.press('ArrowRight')
    const config = page.getByRole('tab', { name: 'config', exact: true })
    await expect(config).toBeFocused()
    await expect(config).toHaveAttribute('aria-selected', 'true')
    const response = await configResponse
    expect(response.ok()).toBe(true)
    const { files } = await response.json() as { files: { path: string }[] }
    expect(files.map(file => path.normalize(file.path)).sort()).toEqual([server.configPath, server.localConfigPath, server.metadataFile].map(file => path.normalize(file)).sort())

    const panel = page.getByRole('tabpanel', { name: 'config', exact: true })
    const group = (configPath: string) => panel.getByRole('region', {
      name: files.find(file => path.normalize(file.path) === path.normalize(configPath))!.path,
      exact: true,
    })
    const localGroup = group(server.localConfigPath)
    const mdns = group(server.configPath).getByText('mdns', { exact: true }).locator('..')
    await expect(mdns.getByText('enabled', { exact: true }).locator('xpath=following-sibling::dd[1]')).toHaveText('false')
    await expect(localGroup.getByText('workspace_name', { exact: true }).locator('xpath=following-sibling::dd[1]')).toHaveText('config-browser-workspace')
    await expect(localGroup.getByText('browser_note', { exact: true }).locator('xpath=following-sibling::dd[1]')).toHaveText(longNote)
    const agentsSummary = group(server.metadataFile).getByText('agents', { exact: true })
    const agents = agentsSummary.locator('..')
    const firstAgent = agents.getByText('[0]', { exact: true }).locator('..')
    await expect(firstAgent.getByText('id', { exact: true }).locator('xpath=following-sibling::dd[1]')).toHaveText('omp')
    await expect(firstAgent.getByText('label', { exact: true }).locator('xpath=following-sibling::dd[1]')).toHaveText('oh-my-pi')
    const secondAgent = agents.getByText('[1]', { exact: true }).locator('..')
    await expect(secondAgent.getByText('id', { exact: true }).locator('xpath=following-sibling::dd[1]')).toHaveText('pi')
    await agentsSummary.focus()
    await page.keyboard.press('Enter')
    await expect(firstAgent).not.toBeVisible()
    await expect(localGroup.getByText('config-browser-workspace', { exact: true })).toBeVisible()
    await page.keyboard.press('Enter')
    await expect(firstAgent).toBeVisible()
    await agents.screenshot({ path: testInfo.outputPath('config-agents.png'), animations: 'disabled' })
    await page.evaluate(() => window.scrollTo(0, 0))
    await expect(panel.getByRole('textbox')).toHaveCount(0)
    await page.screenshot({ path: testInfo.outputPath('config-desktop.png'), animations: 'disabled' })

    await page.setViewportSize({ width: 320, height: 720 })
    await page.getByRole('button', { name: '收起导航' }).click()
    await expect(config).toBeInViewport({ ratio: 1 })
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(320)
    await page.screenshot({ path: testInfo.outputPath('config-mobile.png'), animations: 'disabled' })
    await localGroup.screenshot({ path: testInfo.outputPath('config-local-mobile.png'), animations: 'disabled' })
    expect(fs.readFileSync(server.localConfigPath, 'utf8')).toBe(changed)
  } finally {
    await server.cleanup()
  }
})
