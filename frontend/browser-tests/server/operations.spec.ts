import fs from 'node:fs'
import path from 'node:path'
import { expect, test } from '@playwright/test'
import { startServer, type E2EServer } from '../support/support'

let server: E2EServer | null = null
test.afterEach(async () => { await server?.cleanup(); server = null })

test('unset core paths explain disabled Dock creation and rejected operations without blocking registration', async ({ page }, info) => {
  server = await startServer({ safeShutdown: true })
  await server.stop()
  fs.appendFileSync(server.localConfigPath, `
dock_parent = '/*unset*/'
[operations.start]
script = '\${core.operations.streaming}/start-all.bat'
[docks]
create_parent_directory = '\${core.roots.dock_parent}'
[core.operations]
streaming = '/*unset*/'
`)
  await server.restart()
  await page.goto(server.baseURL)
  await page.getByTestId('server-button').click()
  await page.getByTestId('start-button').click()
  await expect(page.getByTestId('operation-result')).toContainText('core.operations.streaming')
  await expect(page.getByTestId('stop-button')).toBeEnabled()
  await page.screenshot({ path: info.outputPath('missing-streaming.png') })
  await page.getByTestId('server-back').click()
  await page.getByTestId('tab-files').click()
  await expect(page.getByTestId('create-unavailable')).toContainText('core.roots.dock_parent')
  await expect(page.getByTestId('create-open')).toBeDisabled()
  await expect(page.getByTestId('register-open')).toBeEnabled()
  await page.screenshot({ path: info.outputPath('missing-dock-parent.png') })
})

test('P51: App fixed scripts return script receipts even with no App running', async ({ page }) => {
  server = await startServer({ safeShutdown: true })
  await server.stop()
  const directory = path.dirname(server.configPath)
  const originalConfig = fs.readFileSync(server.configPath, 'utf8')
  for (const operation of ['start', 'stop']) {
    fs.writeFileSync(path.join(directory, `app-${operation}.bat`), `@echo off\r\n>>app-calls.txt echo ${operation}\r\nexit /b 0\r\n`)
  }
  fs.writeFileSync(server.configPath, originalConfig.replace("active = 'tui'", "active = 'app'") + `
[operations.app.start]
script = 'app-start.bat'
working_directory = '.'
[operations.app.stop]
script = 'app-stop.bat'
working_directory = '.'
`)
  await server.restart()
  await page.goto(server.baseURL)
  await page.getByTestId('server-button').click()
  await expect(page.getByTestId('server-page')).toContainText('不表示后台程序已经启动、已经就绪或已经彻底停止')
  await page.getByTestId('start-button').click()
  await expect(page.getByTestId('operation-result')).toHaveText('启动脚本调用已结束：脚本执行完成（退出码 0）。')
  await page.getByTestId('stop-button').click()
  await expect(page.getByTestId('operation-result')).toHaveText('停止脚本调用已结束：脚本执行完成（退出码 0）。')
  expect(fs.readFileSync(path.join(directory, 'app-calls.txt'), 'utf8').trim().split(/\r?\n/)).toEqual(['start', 'stop'])
})

// S1/P3: real HTTP + existing record-only scripts exercise the real operation
// lock. A fabricated success, lost result, or queued busy request disagrees
// with the prewritten exit codes and external invocation record below.
test('P3: relocated server preserves success, failure, pending and authoritative busy feedback', async ({ page, context }, info) => {
  server = await startServer({ safeShutdown: true })
  await server.stop()
  const originalConfig = fs.readFileSync(server.configPath, 'utf8')
  const failureScript = path.resolve('../fixtures/operations/failure.bat')
  fs.writeFileSync(server.configPath, originalConfig.replace(/(\[operations.stop\]\nscript = ')[^']+'/, `$1${failureScript}'`))
  await server.restart()
  const recordRoot = path.join(path.dirname(server.configPath), 'operations')
  const calls = path.join(recordRoot, 'calls.tsv')
  const entries = () => fs.existsSync(calls)
    ? fs.readFileSync(calls, 'utf8').trim().split('\n').map(line => line.trim().split('\t'))
    : []
  const records = () => entries().map(fields => fields.slice(3, 5))
  await page.goto(server.baseURL)
  await page.getByTestId('server-button').click()
  await expect(page.getByTestId('server-page')).toContainText('不表示后台程序已经启动、已经就绪或已经彻底停止')
  const endpoint = `${server.baseURL}/api/operations/start`
  const network: { requestMs?: number; status?: number; responseMs?: number; finishedMs?: number; failure?: string } = {}
  const clickedAt = Date.now()
  page.on('request', request => {
    if (request.url() === endpoint) network.requestMs = Date.now() - clickedAt
  })
  page.on('response', response => {
    if (response.url() === endpoint) {
      network.status = response.status()
      network.responseMs = Date.now() - clickedAt
    }
  })
  page.on('requestfinished', request => {
    if (request.url() === endpoint) network.finishedMs = Date.now() - clickedAt
  })
  page.on('requestfailed', request => {
    if (request.url() === endpoint) network.failure = request.failure()?.errorText
  })
  try {
    await page.getByTestId('start-button').click()
    await expect(page.getByTestId('operation-result')).toHaveAttribute('data-outcome', 'completed')
    await expect(page.getByTestId('operation-result')).toHaveText('启动脚本调用已结束：脚本执行完成（退出码 0）。')
    expect(records()).toEqual([['success', 'invoke']])
  } finally {
    const elapsedMs = Date.now() - clickedAt
    const file = info.outputPath('start-operation-timing.json')
    fs.writeFileSync(file, JSON.stringify({
      clickedAt, elapsedMs, network,
      fixture: entries().map(([, , at, script, stage]) => ({ at, script, stage })),
      exit: server.diagnostics().split('\n').filter(line => line.includes('调用已结束')),
    }, null, 2))
    await info.attach('start-operation-timing', { path: file, contentType: 'application/json' })
  }
  await page.getByTestId('server-back').click()
  await page.getByTestId('tab-scheduler').click()
  await page.getByTestId('server-button').click()
  await expect(page.getByTestId('operation-result')).toHaveAttribute('data-outcome', 'completed')
  await page.getByTestId('stop-button').click()
  await expect(page.getByTestId('operation-result')).toHaveAttribute('data-outcome', 'failed')
  await expect(page.getByTestId('operation-result')).toHaveText('停止脚本调用失败：脚本以退出码 3 结束。')
  expect(records()).toEqual([['success', 'invoke'], ['failure', 'invoke']])
  await server.stop()
  const heldScript = path.resolve('../fixtures/operations/long-running.bat')
  fs.writeFileSync(server.configPath, originalConfig.replace(/(\[operations.start\]\nscript = ')[^']+'/, `$1${heldScript}'`))
  await server.restart()
  await page.goto(server.baseURL)
  await page.getByTestId('server-button').click()
  const ended = page.waitForResponse(response => response.url().endsWith('/api/operations/start'))
  await page.getByTestId('start-button').click()
  const other = await context.newPage()
  try {
    await expect.poll(records).toEqual([['success', 'invoke'], ['failure', 'invoke'], ['long-running', 'invoke']])
    await expect(page.getByTestId('pending-hint')).toContainText('本次操作尚未结束')
    await expect(page.getByTestId('start-button')).toBeDisabled()
    await expect(page.getByTestId('stop-button')).toBeDisabled()
    await other.goto(server.baseURL)
    await other.getByTestId('server-button').click()
    await other.getByTestId('stop-button').click()
    await expect(other.getByTestId('operation-result')).toHaveAttribute('data-outcome', 'busy')
    await expect(other.getByTestId('operation-result')).toContainText('本页面不会自动重试，也不会在这次调用结束后补做')
    await page.screenshot({ path: info.outputPath('server-pending.png'), fullPage: true })
    await other.screenshot({ path: info.outputPath('server-busy.png'), fullPage: true })
  } finally {
    fs.mkdirSync(path.join(recordRoot, 'stop'), { recursive: true })
    fs.writeFileSync(path.join(recordRoot, 'stop', 'long-running.stop'), 'release')
    await ended
  }
  await expect(page.getByTestId('operation-result')).toHaveAttribute('data-outcome', 'completed')
  await expect(other.getByTestId('operation-result')).toHaveAttribute('data-outcome', 'busy')
  expect(records()).toEqual([['success', 'invoke'], ['failure', 'invoke'], ['long-running', 'invoke'], ['long-running', 'stop-observed']])
  await expect(page.getByTestId('shutdown-button')).toBeVisible()
  await page.getByTestId('shutdown-button').click()
  await expect(page.getByTestId('shutdown-confirm')).toBeVisible()
  await page.getByTestId('shutdown-back').click()
  await expect(page.getByTestId('server-page')).toBeVisible()
})

