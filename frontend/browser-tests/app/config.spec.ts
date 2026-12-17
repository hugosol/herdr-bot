import { expect, test, type Locator } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { startServer } from '../support/support'

test('Config follows Scheduler and displays original per-file configuration read-only', async ({ page }, testInfo) => {
  const server = await startServer({ separateCwd: true })
  try {
    const longNote = 'configpathsegment'.repeat(18) + 'end'
    const mainSource = fs.readFileSync(server.configPath, 'utf8') +
      "\n[suites]\ndirectory = '${core.roots.meta_data}/suites'\n"
    const localSource = fs.readFileSync(server.localConfigPath, 'utf8')
      .replace(/^data = .*$/m, "data = '${core.roots.project}/.data'") +
      `project = '${server.cwd}'\nmeta_data = '\${core.roots.project}/meta-data'\n` +
      `\n[core.values]\nworkspace_note = 'config-browser-workspace'\nbrowser_note = '${longNote}'\n` +
      `\n[features.suite.mcp]\ncodebase_memory_mcp = '\${core.roots.project}/tools'\n`
    fs.writeFileSync(server.configPath, mainSource)
    fs.writeFileSync(server.localConfigPath, localSource)
    await server.restart()
    const changedMain = mainSource.replace('${core.roots.meta_data}/suites', '${core.roots.meta_data}/next-suites')
    const changedLocal = localSource.replace('config-browser-workspace', 'only-on-disk')
    fs.writeFileSync(server.configPath, changedMain)
    fs.writeFileSync(server.localConfigPath, changedLocal)

    await page.goto(`${server.baseURL}?layout=expanded`)
    await page.getByRole('tab', { name: 'scheduler', exact: true }).click()
    const configResponse = page.waitForResponse(response =>
      new URL(response.url()).pathname === '/api/config/source' && response.request().method() === 'GET')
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
    const value = (scope: Locator, key: string) => scope.getByText(key, { exact: true }).locator('xpath=following-sibling::dd[1]')
    const mainGroup = group(server.configPath)
    const localGroup = group(server.localConfigPath)
    const taskOptions = group(server.metadataFile)
    const rootItems = await mainGroup.locator(':scope > .config-panel__tree > *').evaluateAll(nodes =>
      nodes.map(node => ({ grouped: node.tagName === 'DETAILS', label: node.firstElementChild?.textContent })))
    const firstGroup = rootItems.findIndex(item => item.grouped)
    expect(firstGroup).toBeGreaterThan(0)
    expect(rootItems.slice(0, firstGroup).map(item => item.label)).toEqual(expect.arrayContaining(['static_directory', 'local_file']))
    expect(rootItems.slice(firstGroup).every(item => item.grouped)).toBe(true)
    await expect(value(localGroup, 'data')).toHaveText('${core.roots.project}/.data')
    await expect(value(mainGroup.getByText('suites', { exact: true }).locator('..'), 'directory')).toHaveText('${core.roots.meta_data}/suites')
    await expect(value(mainGroup.getByText('mdns', { exact: true }).locator('..'), 'enabled')).toHaveText('false')
    const mainHerdr = mainGroup.getByText('agent_host', { exact: true }).locator('..')
    await expect(value(mainHerdr, 'active')).toHaveText('tui')
    await expect(mainHerdr.getByText('backend', { exact: true })).toHaveCount(0)
    await expect(localGroup.locator(':scope > .config-panel__tree > details > summary')).toHaveText(['core', 'features'])
    await expect(value(localGroup.getByText('mcp', { exact: true }).locator('..'), 'codebase_memory_mcp')).toHaveText('${core.roots.project}/tools')
    await expect(value(localGroup, 'meta_data')).toHaveText('${core.roots.project}/meta-data')
    await expect(value(localGroup, 'workspace_note')).toHaveText('config-browser-workspace')
    await expect(value(localGroup, 'browser_note')).toHaveText(longNote)
    await expect(taskOptions.getByText('${core.roots.browser_extensions}/omp-herdr-agent-state.ts', { exact: true })).toBeVisible()
    const agentsSummary = taskOptions.getByText('agents', { exact: true })
    const agents = agentsSummary.locator('..')
    const firstAgent = agents.getByText('[0]', { exact: true }).locator('..')
    const firstAgentLabel = value(firstAgent, 'label')
    await expect(value(firstAgent, 'id')).toHaveText('omp')
    await expect(firstAgentLabel).toHaveText('oh-my-pi')
    const secondAgent = agents.getByText('[1]', { exact: true }).locator('..')
    await expect(value(secondAgent, 'id')).toHaveText('pi')
    expect(await agentsSummary.evaluate(node => node.getBoundingClientRect().height)).toBeLessThan(44)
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

    const metadata = fs.readFileSync(server.metadataFile, 'utf8')
    fs.writeFileSync(server.metadataFile, metadata.replace("label = 'oh-my-pi'", "label = 'config-browser-omp'"))
    await page.reload()
    await config.click()
    await expect(firstAgentLabel).toHaveText('config-browser-omp')
    await expect(value(mainGroup.getByText('suites', { exact: true }).locator('..'), 'directory')).toHaveText('${core.roots.meta_data}/suites')
    await expect(value(localGroup, 'data')).toHaveText('${core.roots.project}/.data')
    await expect(value(localGroup, 'workspace_note')).toHaveText('config-browser-workspace')

    await page.setViewportSize({ width: 320, height: 720 })
    const openNavigation = page.getByRole('button', { name: '展开导航' })
    await expect(openNavigation).toBeVisible()
    await expect(config).toBeInViewport({ ratio: 1 })
    await page.emulateMedia({ reducedMotion: 'reduce' })
    await page.reload()
    await openNavigation.click()
    await config.click()
    await expect(openNavigation).toBeVisible()
    const title = panel.getByRole('heading', { level: 1 })
    expect(await title.evaluate(node => node.getAnimations({ subtree: true }).length)).toBe(0)
    const shortcuts = panel.getByRole('navigation', { name: '定位配置文件' }).getByRole('button')
    await expect(shortcuts).toHaveCount(files.length)
    for (const target of [...await shortcuts.all(), agentsSummary]) {
      const bounds = await target.boundingBox()
      expect(bounds?.height).toBeGreaterThanOrEqual(44)
      expect(bounds?.width).toBeGreaterThanOrEqual(44)
    }
    await panel.getByRole('button', { name: path.basename(server.localConfigPath), exact: true }).press('Enter')
    await expect(localGroup.getByRole('heading')).toBeFocused()
    await page.keyboard.press('Tab')
    const core = localGroup.getByText('core', { exact: true })
    await expect(core).toBeFocused()
    await expect(core).toBeInViewport({ ratio: 1 })
    await expect(core).toHaveCSS('outline-style', 'solid')
    await page.keyboard.press('Enter')
    await expect(value(localGroup, 'browser_note')).toBeHidden()
    await core.click({ position: { x: 20, y: 41 } })
    const note = value(localGroup, 'browser_note')
    await expect(note).toHaveText(longNote)
    await expect(note).toBeVisible()
    expect(await note.evaluate(node => node.scrollWidth <= node.clientWidth)).toBe(true)
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(320)
    await page.evaluate(() => window.scrollTo(0, 0))
    await page.screenshot({ path: testInfo.outputPath('config-mobile.png'), animations: 'disabled' })
    await localGroup.screenshot({ path: testInfo.outputPath('config-local-mobile.png'), animations: 'disabled' })
    expect(fs.readFileSync(server.configPath, 'utf8')).toBe(changedMain)
    expect(fs.readFileSync(server.localConfigPath, 'utf8')).toBe(changedLocal)
  } finally {
    await server.cleanup()
  }
})
