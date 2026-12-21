import { expect, test, type Locator, type Page } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { startServer, writeSuite } from '../support/support'

async function showFile(page: Page, name: string) {
  const browser = page.getByRole('group', { name: '配置浏览' })
  await expect(browser).toBeVisible()
  if (!(await browser.evaluate(node => node.hasAttribute('open')))) await browser.getByText('配置浏览').click()
  await browser.getByRole('button', { name, exact: true }).click()
}

const chatSetup = `
[core.toolkit]
required = true
[core.toolkit.config]
core.chat.toolkit = '/*unset*/'

[core.pi]
required = true
dependencies = ['core.node']
[core.pi.executable]
type = 'command'
command = 'pi'
check_params = ['--version']
[core.pi.config]
core.chat.agents.pi = '/*unset*/'

[core.omp.executable]
type = 'command'
command = 'omp'
check_params = ['--version']
[core.omp.config]
core.chat.agents.omp = '/*unset*/'

[core.pi-durable.config]
core.chat.pi-durable.auth_file = '\${core.chat.agents.pi}/auth.json'
core.chat.pi-durable.native_workflow.module = '/*unset*/'
`

for (const mode of ['normal', 'config-only']) {
  test(`Config rereads Suite Task issues without changing the startup snapshot (${mode})`, async ({ page }, testInfo) => {
    const configOnly = mode === 'config-only'
    const server = await startServer({
      separateCwd: true, nodePath: configOnly ? './missing/node.exe' : process.execPath,
      firstRunSetup: `${chatSetup}[features.diagnostics.config]\nfeatures.diagnostics.workspace_note = 'startup-note'\n`,
    })
    try {
      const sourceRequests: string[] = []
      page.on('request', request => {
        const { pathname } = new URL(request.url())
        if (pathname === '/api/config/environment' && request.method() === 'GET') return
        if (pathname === '/api/config/source' || pathname === '/api/config' ||
          (configOnly && pathname.startsWith('/api/') && pathname !== '/api/config/mode')) {
          sourceRequests.push(`${request.method()} ${pathname}`)
        }
      })
      const tasks = page.getByRole('region', { name: 'Task 定义' })
      const local = page.getByRole('region', { name: /config\.toml$/ })
      const startup = page.getByRole('group', { name: configOnly ? '阻止正常启动' : '待填项' })
      const reread = tasks.getByRole('button', { name: '重新读取 Task 定义' })
      const config = page.getByRole('tab', { name: 'config', exact: true })
      const secret = /PRIVATE-PROMPT|PRIVATE-BROKEN-CONTENT|PRIVATE-CREDENTIAL/
      async function readConfig(open: () => Promise<unknown>, count: number, screenshot: string) {
        const before = fs.readFileSync(server.localConfigPath, 'utf8')
        const changes: string[] = []
        const watcher = fs.watch(path.dirname(server.localConfigPath), (event, name) => {
          if (!name || name === path.basename(server.localConfigPath)) changes.push(event)
        })
        try {
          const response = page.waitForResponse(response => new URL(response.url()).pathname === '/api/config/source')
          await open()
          const result = await response
          expect(result.ok()).toBe(true)
          expect(await result.text()).not.toMatch(secret)
          await expect(tasks.getByRole('status')).toHaveText(`最近一次读取：${count ? `${count} 个问题` : '未发现问题'}`)
          await expect(startup.getByText(configOnly ? 'environment.core.node' : 'features.translate.root', { exact: true })).toBeVisible()
          await showFile(page, path.basename(server.localConfigPath))
          await expect(local.getByText('startup-note', { exact: true })).toBeVisible()
          await expect(local).not.toContainText('changed-on-disk')
          await expect(page.locator('body')).not.toContainText(secret)
          await page.screenshot({ path: testInfo.outputPath(`${mode}-${screenshot}.png`), animations: 'disabled' })
          expect(sourceRequests.splice(0)).toEqual(['GET /api/config/source'])
          expect(changes).toEqual([])
          expect(fs.readFileSync(server.localConfigPath, 'utf8')).toBe(before)
        } finally {
          watcher.close()
        }
      }

      await page.setViewportSize({ width: 1280, height: 1000 })
      const goto = () => page.goto(`${server.baseURL}?layout=expanded`)
      if (!configOnly) await goto()
      await readConfig(configOnly ? goto : () => config.click(), 0, 'initial')
      const packageFile = (id: string) => path.join(writeSuite(server, { id, name: id, harness: 'omp' }), 'tasks.json')
      const alpha = packageFile('alpha')
      const beta = packageFile('beta')
      const broken = packageFile('broken')
      const task = {
        id: 'shared-id', name: 'Alpha task', agent: 'omp', taskType: 'normal', chatName: '{task.name}',
        model: 'default', thinking: 'default', skill: null, prompt: 'PRIVATE-PROMPT',
      }
      const sibling = { ...task, id: 'sibling', name: 'Sibling' }
      const other = { ...task, name: 'Beta task' }
      fs.writeFileSync(alpha, JSON.stringify({ tasks: [task] }))
      fs.writeFileSync(beta, JSON.stringify({ tasks: [sibling, other] }))
      fs.writeFileSync(broken, '{"credential":"PRIVATE-CREDENTIAL","tasks":[{"prompt":"PRIVATE-BROKEN-CONTENT"')
      await readConfig(() => reread.click(), 2, 'task-issues')
      const conflict = tasks.getByRole('listitem').filter({ hasText: 'shared-id' })
      await expect(conflict).toContainText('Task ID 冲突')
      async function expectPath(row: Locator, expected: string) {
        const source = row.getByText(/tasks\.json$/)
        await expect(source).toBeVisible()
        expect(path.normalize(await source.innerText())).toBe(expected)
      }
      for (const [name, file, index] of [['Alpha task', alpha, 1], ['Beta task', beta, 2]] as const) {
        const origin = conflict.getByText(name, { exact: true }).locator('..')
        await expectPath(origin, file)
        await expect(origin).toContainText(`第 ${index} 项`)
      }
      await expectPath(tasks.getByRole('listitem').filter({ hasText: '文件损坏' }), broken)
      await page.setViewportSize({ width: 320, height: 900 })
      await tasks.screenshot({ path: testInfo.outputPath(`${mode}-task-issues-mobile.png`), animations: 'disabled' })
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(320)
      await page.setViewportSize({ width: 1280, height: 1000 })

      if (!configOnly) await page.getByRole('tab', { name: 'scheduler', exact: true }).click()
      fs.writeFileSync(beta, JSON.stringify({ tasks: [sibling, { ...other, id: 'repaired-id' }] }))
      fs.writeFileSync(broken, JSON.stringify({ tasks: [] }))
      const original = fs.readFileSync(server.localConfigPath, 'utf8')
      fs.writeFileSync(server.localConfigPath, original.replace('startup-note', 'changed-on-disk'))
      expect(fs.readFileSync(server.localConfigPath, 'utf8')).toContain('changed-on-disk')
      await readConfig(configOnly ? () => reread.click() : () => config.click(), 0, 'tasks-repaired')
      await expect(tasks.getByRole('listitem')).toHaveCount(0)
      await local.screenshot({ path: testInfo.outputPath(`${mode}-startup-values.png`), animations: 'disabled' })
    } finally {
      await server.cleanup()
    }
  })
}

test('Config compares Suite declarations with local and effective startup values', async ({ page }, testInfo) => {
  const server = await startServer({ separateCwd: true })
  try {
    const setup = (id: string) => path.join(writeSuite(server, { id, name: id, harness: 'omp' }), 'setup.toml')
    fs.writeFileSync(setup('alpha'), `[features.shared.config]
features.label = 'default'
features.choice = 'first'
features.api_token = 'PRIVATE-INITIAL'
features.pending = '/*unset*/'
features.derived = '\${features.pending}'
`)
    fs.writeFileSync(setup('beta'), `[features.shared.config]
features.label = '/*unset*/'
features.choice = 'second'
`)
    fs.appendFileSync(server.localConfigPath, `\n[features]
label = '\${features.name}'
name = 'startup-name'
choice = 'saved'
api_token = 'PRIVATE-LOCAL'
`)
    await server.restart()
    const local = fs.readFileSync(server.localConfigPath, 'utf8')
    fs.writeFileSync(server.localConfigPath, local.replace('${features.name}', 'edited-on-disk').replace('startup-name', 'new-name'))

    await page.setViewportSize({ width: 1280, height: 1000 })
    await page.goto(`${server.baseURL}?layout=expanded`)
    const response = page.waitForResponse(result => new URL(result.url()).pathname === '/api/config/source')
    await page.getByRole('tab', { name: 'config', exact: true }).click()
    expect(await (await response).text()).not.toMatch(/PRIVATE-|edited-on-disk|new-name/)
    const sources = page.getByRole('group', { name: '声明来源' })
    const row = (key: string) => sources.getByRole('group', { name: `features.${key}`, exact: true })
    const label = row('label')
    await expect(label.getByText('"startup-name"', { exact: true })).toBeVisible()
    await expect(label.getByText('本机覆盖')).toBeHidden()
    await sources.getByRole('button', { name: '展开全部' }).click()
    await expect(label).toContainText('本机覆盖')
    await expect(label.getByText(/alpha[\\/]setup\.toml/).locator('..')).toContainText('"default"')
    await expect(label.getByText(/beta[\\/]setup\.toml/).locator('..')).toContainText('"/*unset*/"')
    await expect(label).toContainText('config.toml')
    await expect(label).toContainText('"${features.name}"')
    await expect(sources.getByText('当前生效值', { exact: true })).toBeVisible()
    await expect(label.locator('summary')).toContainText('"startup-name"')
    await expect(label.getByText('"startup-name"', { exact: true })).toBeVisible()
    await expect(row('api_token').getByText('[redacted]', { exact: true })).toHaveCount(3)
    await expect(row('pending')).toContainText('未填写')
    await expect(row('derived')).toContainText('引用失败')
    const choice = row('choice')
    await expect(choice).toContainText('声明冲突')
    await expect(choice.locator('summary')).toContainText('"saved"')
    await expect(sources).not.toContainText('PRIVATE-')
    await sources.screenshot({ path: testInfo.outputPath('config-sources-desktop.png'), animations: 'disabled' })
    await page.setViewportSize({ width: 320, height: 900 })
    await sources.screenshot({ path: testInfo.outputPath('config-sources-mobile.png'), animations: 'disabled' })
    await sources.getByRole('button', { name: '收起全部' }).click()
    await expect(label.getByText('本机覆盖')).toBeHidden()
    await expect(label.getByText('"startup-name"', { exact: true })).toBeVisible()
    await expect(choice.locator('summary').getByText('"saved"', { exact: true })).toBeVisible()
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(320)
  } finally {
    await server.cleanup()
  }
})

test('first launch stays in Config until Node is repaired, then starts with unset chat directories', async ({ page }, testInfo) => {
  const server = await startServer({
    separateCwd: true, nodePath: '${core.roots.unconfigured}/node.exe', firstRunSetup: chatSetup,
  })
  try {
    const generated = fs.readFileSync(server.localConfigPath, 'utf8')
    const toolkit = /(toolkit\s*=\s*)["']\/\*unset\*\/["']/
    expect(generated).toMatch(toolkit)
    expect(generated).toMatch(/root\s*=\s*["']\/\*unset\*\/["']/)
    const requests: string[] = []
    page.on('request', request => {
      const pathname = new URL(request.url()).pathname
      if (pathname === '/api/config/environment' && request.method() === 'GET') return
      if (pathname.startsWith('/api/')) requests.push(`${request.method()} ${pathname}`)
    })
    await page.goto(`${server.baseURL}?layout=expanded`)
    await expect(page.getByRole('heading', { name: 'Config', level: 1 })).toBeVisible()
    await expect(page.getByText('仅配置模式', { exact: true })).toBeVisible()
    const blockers = page.getByRole('group', { name: '阻止正常启动' })
    await expect(blockers.getByText('environment.core.node', { exact: true })).toBeVisible()
    await expect(page.getByRole('navigation', { name: '主导航' })).toHaveCount(0)
    await expect(page.getByRole('button', { name: 'server', exact: true })).toHaveCount(0)
    await expect(page.getByRole('textbox')).toHaveCount(0)
    const local = page.getByRole('region', { name: /config\.toml$/ })
    await showFile(page, path.basename(server.localConfigPath))
    await expect(local.getByText('toolkit', { exact: true })).toBeVisible()
    await page.screenshot({ path: testInfo.outputPath('config-only.png'), animations: 'disabled' })
    await page.setViewportSize({ width: 320, height: 720 })
    await page.getByText('本次新增', { exact: false }).click()
    await expect(page.getByRole('group', { name: '本次新增' }).getByText('features.translate.root', { exact: true })).toBeVisible()
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(320)
    await page.screenshot({ path: testInfo.outputPath('config-only-mobile.png'), animations: 'disabled' })
    const sources = page.getByRole('group', { name: '声明来源' })
    const data = sources.getByRole('group', { name: 'core.roots.data' })
    await expect(sources.getByText('当前生效值')).toBeVisible()
    await expect(data).toContainText('未生效（仅配置模式）')
    const operation = await page.request.post(`${server.baseURL}/api/operations/start`)
    expect(operation.ok()).toBe(false)
    expect(fs.existsSync(path.join(path.dirname(server.configPath), 'operations', 'calls.tsv'))).toBe(false)
    expect(fs.existsSync(path.join(server.dataDirectory, 'herdr-bot.db'))).toBe(false)
    expect(requests).toEqual(['GET /api/config/mode', 'GET /api/config/source'])

    fs.appendFileSync(server.localConfigPath, `\n[environment.core.node.executable]\ntype = 'file'\nentry = '${process.execPath}'\n`)
    await page.setViewportSize({ width: 1280, height: 900 })
    await page.reload()
    await expect(blockers.getByText('environment.core.node', { exact: true })).toBeVisible()
    expect(requests.slice(2)).toEqual(['GET /api/config/mode', 'GET /api/config/source'])
    await server.restart()
    await page.goto(`${server.baseURL}?layout=expanded`)
    await page.getByRole('tab', { name: 'config', exact: true }).click()
    await expect(page.getByText('仅配置模式', { exact: true })).toHaveCount(0)
    const pending = page.getByRole('group', { name: '待填项' })
    await expect(pending.getByText('features.translate.root', { exact: true })).toBeVisible()
    await expect(blockers).toHaveCount(0)
    for (const [key, required] of [
      ['core.chat.toolkit', true], ['core.chat.agents.pi', true], ['core.chat.agents.omp', false],
      ['core.chat.pi-durable.native_workflow.module', false],
    ] as const) {
      await expect(pending.getByText(key, { exact: true })).toBeVisible()
      const row = sources.getByRole('group', { name: key, exact: true })
      const marker = row.getByRole('img', { name: '启动必需' })
      if (required) await expect(marker).toHaveText('*')
      else await expect(marker).toHaveCount(0)
      await expect(row.getByText('未填写', { exact: true })).toBeVisible()
    }
    await expect(sources.getByText('启动必需')).toBeVisible()
    await expect(data.getByRole('img', { name: '启动必需' })).toHaveCount(0)
    const auth = sources.getByRole('group', { name: 'core.chat.pi-durable.auth_file' })
    await expect(auth).toContainText('引用失败')
    await expect(auth.getByRole('img', { name: '启动必需' })).toHaveCount(0)
    const dependencies = page.getByRole('group', { name: '依赖清单' })
    await expect(dependencies.getByRole('group', { name: 'core.pi', exact: true }).getByRole('img', { name: '启动必需' })).toHaveText('*')
    const omp = dependencies.getByRole('group', { name: 'core.omp', exact: true })
    await expect(omp).toBeVisible()
    await expect(omp.getByRole('img', { name: '启动必需' })).toHaveCount(0)
    for (const key of ['core.toolkit', 'core.pi-durable', 'features.translate']) {
      await expect(dependencies.getByRole('group', { name: key, exact: true })).toHaveCount(0)
    }
    await page.setViewportSize({ width: 320, height: 900 })
    await sources.screenshot({ path: testInfo.outputPath('config-startup-marks.png'), animations: 'disabled' })
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(320)
    await page.setViewportSize({ width: 1280, height: 900 })
    const toolkitRow = sources.getByRole('group', { name: 'core.chat.toolkit' })
    await toolkitRow.locator('summary').click()
    await expect(toolkitRow.getByText(/[\\/]setup\.toml$/)).toBeVisible()
    await showFile(page, path.basename(server.localConfigPath))
    await expect(local.getByText(process.execPath, { exact: true })).toBeVisible()
    await page.screenshot({ path: testInfo.outputPath('config-after-restart.png'), animations: 'disabled' })
  } finally {
    await server.cleanup()
  }
})

test('a failed mode request leaves navigation and business feeds offline', async ({ page }) => {
  const server = await startServer()
  try {
    const paths: string[] = []
    page.on('request', request => {
      const pathname = new URL(request.url()).pathname
      if (pathname.startsWith('/api/')) paths.push(pathname)
    })
    await page.route(`${server.baseURL}/api/config/mode`, route => route.abort(), { times: 1 })
    await page.goto(server.baseURL)
    await expect(page.getByRole('alert')).toContainText('无法确认启动模式')
    await expect(page.getByRole('tab')).toHaveCount(0)
    expect(paths).toEqual(['/api/config/mode'])
    await page.reload()
    await expect(page.getByRole('navigation', { name: '主导航' })).toBeVisible()
    await expect.poll(() => paths).toContain('/api/sessions/events')
  } finally {
    await server.cleanup()
  }
})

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
    await expect(panel.getByRole('group', { name: '配置浏览' })).not.toHaveAttribute('open', '')
    const selectFile = (file: string) => showFile(page, path.basename(file))
    await selectFile(server.configPath)
    const rootItems = await mainGroup.locator(':scope > .config-panel__tree > *').evaluateAll(nodes =>
      nodes.map(node => ({ grouped: node.tagName === 'DETAILS', label: node.firstElementChild?.textContent })))
    const firstGroup = rootItems.findIndex(item => item.grouped)
    expect(firstGroup).toBeGreaterThan(0)
    expect(rootItems.slice(0, firstGroup).map(item => item.label)).toEqual(expect.arrayContaining(['static_directory', 'local_file']))
    expect(rootItems.slice(firstGroup).every(item => item.grouped)).toBe(true)
    await expect(value(mainGroup.getByText('suites', { exact: true }).locator('..'), 'directory')).toHaveText('${core.roots.meta_data}/suites')
    await expect(value(mainGroup.getByText('mdns', { exact: true }).locator('..'), 'enabled')).toHaveText('false')
    const mainHerdr = mainGroup.getByText('agent_host', { exact: true }).locator('..')
    await expect(value(mainHerdr, 'active')).toHaveText('tui')
    await expect(mainHerdr.getByText('backend', { exact: true })).toHaveCount(0)
    await selectFile(server.localConfigPath)
    await expect(mainGroup).toBeHidden()
    await expect(value(localGroup, 'data')).toHaveText('${core.roots.project}/.data')
    await expect(localGroup.locator(':scope > .config-panel__tree > details > summary')).toHaveText(['core', 'features'])
    await expect(value(localGroup.getByText('mcp', { exact: true }).locator('..'), 'codebase_memory_mcp')).toHaveText('${core.roots.project}/tools')
    await expect(value(localGroup, 'meta_data')).toHaveText('${core.roots.project}/meta-data')
    await expect(value(localGroup, 'workspace_note')).toHaveText('config-browser-workspace')
    await expect(value(localGroup, 'browser_note')).toHaveText(longNote)
    await selectFile(server.metadataFile)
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
    await expect(localGroup).toBeHidden()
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
    await selectFile(server.metadataFile)
    await expect(firstAgentLabel).toHaveText('config-browser-omp')
    await selectFile(server.configPath)
    await expect(value(mainGroup.getByText('suites', { exact: true }).locator('..'), 'directory')).toHaveText('${core.roots.meta_data}/suites')
    await selectFile(server.localConfigPath)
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
    await selectFile(server.metadataFile)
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
