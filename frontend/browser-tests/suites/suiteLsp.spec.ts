import fs from 'node:fs'
import path from 'node:path'
import { expect, test } from '@playwright/test'
import { startServer, writeSuite, type E2EServer } from '../support/support'

let server: E2EServer | null = null
test.afterEach(async () => { await server?.cleanup(); server = null })

test('检查配置 reports missing declared paths without changing the package', async ({ page }) => {
  server = await startServer({ separateCwd: true })
  const directory = writeSuite(server, {
    id: 'check-paths', name: '检查本地路径', harness: 'omp', skills: ['skills'], extensions: ['missing-extension.ts'],
  })
  fs.mkdirSync(path.join(directory, 'skills'))
  const lsp = '{"servers":{"rust":{"command":"./never-installed-language-server.exe","fileTypes":[".rs"]}}}\n'
  fs.writeFileSync(path.join(directory, 'lsp.json'), lsp)
  const endpoint = `${server.baseURL}/api/suites/check-paths`
  const before = await (await page.request.get(endpoint)).json()
  await page.goto(`${server.baseURL}?layout=expanded`)
  await page.getByTestId('tab-suite').click()
  await page.getByRole('button', { name: '检查本地路径 · check-paths', exact: true }).click()
  const overview = page.getByRole('region', { name: 'Suite 概览', exact: true })
  await expect(overview.getByRole('checkbox')).toHaveCount(0)
  await overview.getByRole('button', { name: '查看原生配置' }).click()
  const preview = overview.getByRole('region', { name: '原生配置' })
  await expect(preview).toContainText('lsp.json')
  await expect(preview).toContainText('never-installed-language-server.exe')
  await expect(preview.getByRole('textbox')).toHaveCount(0)
  const response = page.waitForResponse(r => r.url() === `${endpoint}/check` && r.request().method() === 'POST')
  await page.getByRole('button', { name: '检查配置', exact: true }).click()
  const result = await response
  expect(result.status()).toBe(200)
  expect(result.request().postData()).toBeNull()
  const { warnings } = await result.json()
  expect(warnings).toEqual(expect.arrayContaining([
    expect.stringContaining('missing-extension.ts'), expect.stringContaining('never-installed-language-server.exe'),
  ]))
  const feedback = page.getByRole('status').filter({ hasText: '本次检查发现以下问题' })
  for (const warning of warnings) await expect(feedback).toContainText(warning)
  await expect(feedback).not.toContainText('SKILL.md')
  expect(await (await page.request.get(endpoint)).json()).toEqual(before)
  await page.getByRole('button', { name: '编辑 Suite', exact: true }).click()
  await expect(page.getByLabel('lsp.json', { exact: true })).toHaveValue(lsp)
  await expect(page.getByText(/LSP、DAP 仅适用于 OMP，配置不表示服务已安装或可用/)).toBeVisible()
  await page.getByLabel('lsp.json', { exact: true }).fill('{"servers":{}}')
  await page.getByRole('textbox', { name: 'extension 路径', exact: true }).fill('')
  await page.getByRole('button', { name: '保存 Suite', exact: true }).click()
  await page.getByRole('button', { name: '检查配置', exact: true }).click()
  await expect(page.getByRole('status')).toContainText('本次检查未发现问题')
  expect(fs.readdirSync(path.join(directory, 'skills'))).toEqual([])
})

test('malformed LSP stays editable, failed saves retain the draft, and repair restores Task choices', async ({ page }) => {
  server = await startServer()
  const directory = writeSuite(server, { id: 'broken-lsp', name: '修复服务', harness: 'omp' })
  const target = path.join(directory, 'lsp.json')
  const malformed = '{"servers":'
  const invalid = '{"servers":{"rust":false}}'
  const repaired = '{\n  "servers": {"rust":{"command":"rust-analyzer","args":[]}},\n  "custom":42\n}\n'
  fs.writeFileSync(target, malformed)
  const suite = fs.readFileSync(path.join(directory, 'suite.json'))
  await page.goto(`${server.baseURL}?layout=expanded`)
  await page.getByTestId('tab-suite').click()
  await page.getByRole('button', { name: '修复 broken-lsp', exact: true }).click()
  const editor = page.getByLabel('lsp.json', { exact: true })
  const save = page.getByRole('button', { name: '保存 Suite', exact: true })
  await expect(editor).toHaveValue(malformed)
  await editor.fill(invalid)
  await save.click()
  await expect(page.getByRole('alert').filter({ hasText: 'lsp.json' })).toBeVisible()
  await expect(editor).toHaveValue(invalid)
  expect(fs.readFileSync(target, 'utf8')).toBe(malformed)
  await editor.fill(repaired)
  await save.click()
  await expect(page.getByRole('button', { name: '修复服务 · broken-lsp', exact: true })).toBeVisible()
  expect(fs.readFileSync(target, 'utf8')).toBe(repaired)
  expect(fs.readFileSync(path.join(directory, 'suite.json'))).toEqual(suite)
  await page.getByTestId('tab-tasks').click()
  await page.getByTestId('task-create-open').click()
  await page.getByTestId('task-name').fill('使用已修复的配置')
  await page.getByTestId('task-next').click()
  await expect(page.getByTestId('task-suite').getByRole('option', { name: '修复服务 · OMP · broken-lsp' })).toBeEnabled()
})
