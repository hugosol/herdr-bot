import fs from 'node:fs'
import path from 'node:path'
import { expect, test } from '@playwright/test'
import { startServer, writeSuite, type E2EServer } from '../support/support'
import { expectNoHorizontalOverflow } from '../support/ui'

let server: E2EServer | null = null
test.afterEach(async () => { await server?.cleanup(); server = null })

test('OMP edits only the changed native file and can clear it without deleting sibling files', async ({ page }) => {
  server = await startServer({ separateCwd: true })
  const directory = writeSuite(server, { id: 'debug', name: '调试工具', harness: 'omp' })
  const file = (name: string) => path.join(directory, name)
  const suite = fs.readFileSync(file('suite.json'))
  const mcp = '{\r\n  "mcpServers": {"search":{"command":"search"}}\r\n}\r\n'
  const lsp = '{"servers":{"rust":{"command":"rust-analyzer"}}}\n'
  const before = '{"adapters":{"debugger":{"command":"debug-adapter"}}}\n'
  const after = '{\n  "adapters": {"debugger":{"command":"./debug adapter","launchDefaults":{"stopOnEntry":true}}},\n  "custom": true\n}\n'
  fs.writeFileSync(file('mcp.json'), mcp)
  fs.writeFileSync(file('lsp.json'), lsp)
  fs.writeFileSync(file('dap.json'), before)

  await page.goto(server.baseURL)
  await page.getByTestId('tab-suite').click()
  await page.getByRole('button', { name: '调试工具 · debug', exact: true }).click()
  const edit = page.getByRole('button', { name: '编辑 Suite', exact: true })
  const dap = page.getByLabel('dap.json', { exact: true })
  const save = page.getByRole('button', { name: '保存 Suite', exact: true })
  await edit.click()
  await page.getByRole('button', { name: 'DAP', exact: true }).click()
  await expect(dap).toHaveValue(before)
  await dap.fill(after)
  page.once('dialog', dialog => dialog.accept())
  await page.getByRole('button', { name: '取消编辑', exact: true }).click()
  await edit.click()
  await expect(dap).toHaveValue(before)
  await dap.fill(after)
  await page.setViewportSize({ width: 390, height: 844 })
  await expectNoHorizontalOverflow(page)
  // Another editor updates a different file while this draft is open.
  const concurrent = '{"servers":{"go":{"command":"gopls"}}}\n'
  fs.writeFileSync(file('lsp.json'), concurrent)
  const endpoint = `${server.baseURL}/api/suites/debug`
  const current = await (await page.request.get(endpoint)).json()
  const saved = page.waitForResponse(r => r.url() === endpoint && r.request().method() === 'PUT')
  await save.click()
  const response = await saved
  expect(response.status()).toBe(200)
  expect(response.request().postDataJSON()).toEqual({ id: 'debug', files: {
    'dap.json': { text: after, hash: current.files['dap.json'].hash },
  } })
  await expect(edit).toBeVisible()
  expect(fs.readFileSync(file('dap.json'), 'utf8')).toBe(after)
  expect(fs.readFileSync(file('lsp.json'), 'utf8')).toBe(concurrent)
  expect(fs.readFileSync(file('mcp.json'), 'utf8')).toBe(mcp)
  expect(fs.readFileSync(file('suite.json'))).toEqual(suite)

  await edit.click()
  await expect(dap).toHaveValue(after)
  const collapse = page.getByRole('button', { name: '收起', exact: true })
  await collapse.click()
  await page.getByRole('button', { name: 'LSP', exact: true }).click()
  await expect(page.getByLabel('lsp.json', { exact: true })).toHaveValue(concurrent)
  await collapse.click()
  await page.getByRole('button', { name: 'DAP', exact: true }).click()
  await page.getByRole('button', { name: '删除 dap.json', exact: true }).click()
  await expect(dap).toHaveValue('')
  await expect(page.getByText('保存时删除', { exact: true })).toBeVisible()
  await page.getByRole('button', { name: '恢复 dap.json', exact: true }).click()
  await expect(dap).toHaveValue(after)
  await dap.fill('')
  await expect(page.getByText('保存时删除', { exact: true })).toBeVisible()
  await save.click()
  await expect(edit).toBeVisible()
  expect(fs.existsSync(file('dap.json'))).toBe(false)
  const detail = await (await page.request.get(endpoint)).json()
  expect(detail.files).toEqual({
    'suite.json': current.files['suite.json'], 'mcp.json': current.files['mcp.json'], 'lsp.json': current.files['lsp.json'],
  })
})

test('same-file conflict keeps the draft and the newer disk version until explicit reload', async ({ page }) => {
  server = await startServer()
  const directory = writeSuite(server, { id: 'race', name: '并发编辑', harness: 'omp' })
  const target = path.join(directory, 'dap.json')
  const original = '{"adapters":{}}'
  const external = '{"adapters":{"remote":{"command":"external"}}}'
  const draft = '{"adapters":{"local":{"command":"draft"}}}'
  fs.writeFileSync(target, original)
  await page.goto(server.baseURL)
  await page.getByTestId('tab-suite').click()
  await page.getByRole('button', { name: '并发编辑 · race', exact: true }).click()
  const edit = page.getByRole('button', { name: '编辑 Suite', exact: true })
  await edit.click()
  const expand = page.getByRole('button', { name: 'DAP', exact: true })
  await expand.click()
  const dap = page.getByLabel('dap.json', { exact: true })
  const name = page.getByLabel('Suite 名称', { exact: true })
  await expect(dap).toHaveValue(original)
  await name.fill('本地草稿')
  await dap.fill(draft)
  fs.writeFileSync(target, external)
  const refused = page.waitForResponse(r => r.url().endsWith('/api/suites/race') && r.request().method() === 'PUT')
  await page.getByRole('button', { name: '保存 Suite', exact: true }).click()
  expect((await refused).status()).toBe(409)
  await expect(page.getByRole('alert')).toContainText(/草稿已保留.*刷新页面/)
  await expect(page.getByRole('button', { name: /重新读取/ })).toHaveCount(0)
  await expect(dap).toHaveValue(draft)
  await expect(name).toHaveValue('本地草稿')
  expect(fs.readFileSync(target, 'utf8')).toBe(external)
  expect(JSON.parse(fs.readFileSync(path.join(directory, 'suite.json'), 'utf8')).name).toBe('并发编辑')
  const cancel = page.getByRole('button', { name: '取消编辑', exact: true })
  page.once('dialog', dialog => dialog.dismiss())
  await cancel.click()
  await expect(dap).toHaveValue(draft)
  page.once('dialog', dialog => dialog.accept())
  await cancel.click()
  await expect(edit).toBeVisible()
  await page.reload()
  await page.getByTestId('tab-suite').click()
  await page.getByRole('button', { name: '并发编辑 · race', exact: true }).click()
  await edit.click()
  await expand.click()
  await expect(dap).toHaveValue(external)
  await expect(name).toHaveValue('并发编辑')
  await dap.fill(draft)
  await page.getByRole('button', { name: '保存 Suite', exact: true }).click()
  await expect(edit).toBeVisible()
  expect(fs.readFileSync(target, 'utf8')).toBe(draft)
})
