import fs from 'node:fs'
import path from 'node:path'
import { expect, test } from '@playwright/test'
import { startServer, writeSuite, type E2EServer } from '../support/support'
import { expectNoHorizontalOverflow } from '../support/ui'

let server: E2EServer | null = null
test.afterEach(async () => { await server?.cleanup(); server = null })

test('P3 creates, edits and deletes only managed files in one Suite package', async ({ page }) => {
  server = await startServer({ separateCwd: true })
  const directory = path.join(path.dirname(server.configPath), 'meta-data', 'suites', 'review-tools')
  const manifest = path.join(directory, 'suite.json')
  const endpoint = `${server.baseURL}/api/suites`
  await page.goto(`${server.baseURL}?layout=expanded`)
  await page.getByTestId('tab-suite').click()
  const list = page.getByRole('region', { name: 'Suite 列表', exact: true })
  await expect(list).toContainText('尚未定义 Suite')
  const fixed = page.getByRole('region', { name: '全局固定 extension', exact: true })
  await expect(fixed).toBeVisible()
  await expect(fixed.getByRole('listitem')).toHaveCount(0)
  await fixed.locator('summary').press('Enter')
  await expect(fixed.getByRole('checkbox')).toHaveCount(0)
  const catalog = await (await page.request.get(endpoint)).json()
  expect(catalog).toEqual({ suites: [], errors: [], fixedExtensions: expect.arrayContaining([
    expect.objectContaining({ id: 'omp-connect-bot', kind: 'fixed', roles: ['standalone', 'node', 'chief-delegated'] }),
    expect.objectContaining({ id: 'pi-connect-bot', kind: 'fixed', roles: ['standalone', 'node', 'chief-delegated'] }),
  ]) })
  const roles = { standalone: '普通独立Chat', manager: '管理者', node: 'workflow节点', chief: '需求分流者', 'chief-delegated': 'chief 直接委派的 Chat' }
  for (const extension of catalog.fixedExtensions as { id: string; label: string; agent: string; entrypoint: string; roles: (keyof typeof roles)[] }[]) {
    const group = fixed.getByRole('region', { name: `${extension.agent.toUpperCase()} 固定 extension`, exact: true })
    const row = group.getByRole('listitem').filter({ hasText: extension.id })
    await expect(row).toContainText(extension.label)
    await expect(row).toContainText(extension.entrypoint)
    await expect(row).toContainText(`适用：${extension.roles.map(role => roles[role]).join('、')}`)
  }
  await page.setViewportSize({ width: 390, height: 844 })
  expect(await fixed.evaluate(element => element.scrollWidth <= element.clientWidth)).toBe(true)
  await expectNoHorizontalOverflow(page)
  await page.setViewportSize({ width: 1440, height: 900 })
  await page.getByRole('button', { name: '创建 Suite', exact: true }).click()
  const id = page.getByLabel('Suite ID', { exact: true })
  const name = page.getByLabel('Suite 名称', { exact: true })
  const host = page.getByLabel('适用宿主', { exact: true })
  const skills = page.getByRole('textbox', { name: 'skill 路径', exact: true })
  const extensions = page.getByRole('textbox', { name: 'extension 路径', exact: true })
  const edit = page.getByRole('button', { name: '编辑 Suite', exact: true })
  const save = page.getByRole('button', { name: '保存 Suite', exact: true })
  const expected = {
    name: '评审工具', harness: 'omp', skills: ['${core.roots.skills}/team skills', './individual/review', '../shared/research'],
    extensions: ['./entry.ts', '../native package'],
  }
  const mcp = '{\n  "mcpServers": {"search":{"command":"./search","args":["--stdio"]}},\n  "extra":true\n}\n'
  await id.fill('review-tools')
  await name.fill(expected.name)
  await expect(host).toHaveValue('omp')
  await expect(page.getByRole('textbox', { name: 'Prompt templates', exact: true })).toHaveCount(0)
  await skills.fill(expected.skills.join('\n'))
  await extensions.fill(expected.extensions.join('\n'))
  await page.getByLabel('mcp.json', { exact: true }).fill(mcp)
  const created = page.waitForResponse(r => r.url() === endpoint && r.request().method() === 'POST')
  await save.click()
  const response = await created
  expect(response.ok()).toBe(true)
  const body = response.request().postDataJSON()
  expect(body).toEqual({ id: 'review-tools', files: {
    'suite.json': { text: expect.any(String), hash: null }, 'mcp.json': { text: mcp, hash: null },
  } })
  expect(JSON.parse(body.files['suite.json'].text)).toEqual(expected)
  const row = list.getByRole('button', { name: '评审工具 · review-tools', exact: true })
  await expect(row).toContainText('OMP')
  expect(JSON.parse(fs.readFileSync(manifest, 'utf8'))).toEqual(expected)
  expect(fs.readFileSync(path.join(directory, 'mcp.json'), 'utf8')).toBe(mcp)
  await row.click()
  await edit.click()
  await expect(id).toBeDisabled()
  await expect(host).toBeDisabled()
  await expect(host).toHaveValue('omp')
  await expect(skills).toHaveValue(expected.skills.join('\n'))
  await expect(extensions).toHaveValue(expected.extensions.join('\n'))
  await expect(page.getByLabel('mcp.json', { exact: true })).toHaveValue(mcp)
  const updated = { ...expected, name: '新的评审工具', skills: ['../other', './individual/review'] }
  await name.fill(updated.name)
  await skills.fill(updated.skills.join('\n'))
  await save.click()
  await expect(list.getByRole('button', { name: '新的评审工具 · review-tools', exact: true })).toBeVisible()
  expect(JSON.parse(fs.readFileSync(manifest, 'utf8'))).toEqual(updated)
  expect(await (await page.request.get(endpoint)).json()).toEqual({ ...catalog, suites: [{ id: 'review-tools', ...updated }] })
  fs.writeFileSync(path.join(directory, 'entry.ts'), 'user-owned extension')
  await edit.click()
  page.once('dialog', dialog => dialog.accept())
  await page.getByRole('button', { name: '删除 Suite', exact: true }).click()
  await expect(list.getByRole('region', { name: 'OMP 工具集' })).toContainText('尚未定义 Suite')
  await expect(fixed.getByRole('listitem')).toHaveCount(catalog.fixedExtensions.length)
  expect(fs.readdirSync(directory)).toEqual(['entry.ts'])
  expect(fs.readFileSync(path.join(directory, 'entry.ts'), 'utf8')).toBe('user-owned extension')
  expect(await (await page.request.get(endpoint)).json()).toEqual(catalog)
})

for (const harness of ['pi', 'omp']) {
  test(`P1 P2 ${harness} Suite preserves ordered \${cwd} skills without binding the server directory`, async ({ page }) => {
    server = await startServer({ separateCwd: true })
    const id = `project-${harness}`
    const endpoint = `${server.baseURL}/api/suites`
    const directory = path.join(path.dirname(server.configPath), 'meta-data', 'suites', id)
    const manifest = path.join(directory, 'suite.json')
    const project = '${cwd}/.omp/rust-skills'
    const original = [project, './team skills']
    const edited = ['./team skills', project, '${cwd}/.agents/skills']

    async function expectSaved(skills: string[]) {
      const catalog = await (await page.request.get(endpoint)).json()
      expect(catalog.suites).toEqual([expect.objectContaining({ id, harness, skills })])
      const text = fs.readFileSync(manifest, 'utf8')
      expect(JSON.parse(text).skills).toEqual(skills)
      return text
    }

    async function check() {
      const response = page.waitForResponse(`${endpoint}/${id}/check`)
      await page.getByRole('button', { name: '检查配置', exact: true }).click()
      const result = await response
      expect(result.ok()).toBe(true)
      return result.json()
    }

    await page.goto(`${server.baseURL}?layout=expanded`)
    await page.getByTestId('tab-suite').click()
    await page.getByRole('button', { name: '创建 Suite', exact: true }).click()
    await page.getByLabel('适用宿主', { exact: true }).selectOption(harness)
    await page.getByLabel('Suite ID', { exact: true }).fill(id)
    await page.getByLabel('Suite 名称', { exact: true }).fill('项目技能')
    const skills = page.getByRole('textbox', { name: 'skill 路径', exact: true })
    const edit = page.getByRole('button', { name: '编辑 Suite', exact: true })
    for (const paths of [original, edited]) {
      await skills.fill(paths.join('\n'))
      await page.getByRole('button', { name: '保存 Suite', exact: true }).click()
      await expect(edit).toBeVisible()
      await expectSaved(paths)
      await edit.click()
      await expect(skills).toHaveValue(paths.join('\n'))
    }
    await page.getByRole('button', { name: '取消编辑', exact: true }).click()

    const before = fs.readFileSync(manifest, 'utf8')
    expect(await check()).toEqual({ warnings: [expect.stringContaining('./team skills')] })
    fs.mkdirSync(path.join(directory, 'team skills'))
    expect(await check()).toEqual({ warnings: [] })
    const decoy = path.join(server.cwd, '.omp', 'rust-skills', 'server-only')
    fs.mkdirSync(decoy, { recursive: true })
    fs.writeFileSync(path.join(decoy, 'SKILL.md'), '---\nname: server-only\ndescription: Server decoy\n---\n')
    expect(await check()).toEqual({ warnings: [] })
    expect(await expectSaved(edited)).toBe(before)
  })
}

test('P4 reload and restart both use the configured package directory rather than process cwd', async ({ page }) => {
  server = await startServer({ separateCwd: true })
  const root = path.dirname(server.configPath)
  const directory = path.join(root, 'shared definitions with spaces', 'external')
  fs.mkdirSync(directory, { recursive: true })
  const manifest = path.join(directory, 'suite.json')
  const external = '{"name":"外部定义","harness":"omp","skills":["../skills/independent"]}\n'
  fs.writeFileSync(manifest, external)
  const shadow = writeSuite(server, { id: 'external', name: '默认目录副本', harness: 'omp' })
  const shadowBytes = fs.readFileSync(path.join(shadow, 'suite.json'))
  fs.appendFileSync(server.localConfigPath, `authority = '${root}'\n`)
  fs.appendFileSync(server.configPath, "\n[suites]\ndirectory = '${core.roots.authority}/shared definitions with spaces'\n")
  await server.restart()
  await page.goto(`${server.baseURL}?layout=expanded`)
  await page.getByTestId('tab-suite').click()
  await page.getByRole('button', { name: '外部定义 · external', exact: true }).click()
  const edit = page.getByRole('button', { name: '编辑 Suite', exact: true })
  const skills = page.getByRole('textbox', { name: 'skill 路径', exact: true })
  await edit.click()
  await expect(skills).toHaveValue('../skills/independent')
  expect(fs.readFileSync(manifest, 'utf8')).toBe(external)
  await page.getByRole('button', { name: '取消编辑', exact: true }).click()
  const changed = { name: '外部更新', harness: 'omp', skills: ['./collections', './individual'], extensions: ['./agent.ts'] }
  const bytes = JSON.stringify(changed, null, 4) + '\n'
  fs.writeFileSync(manifest, bytes)
  await page.getByRole('button', { name: '重新读取 Suite', exact: true }).click()
  const revised = page.getByRole('button', { name: '外部更新 · external', exact: true })
  await revised.click()
  await edit.click()
  await expect(skills).toHaveValue('./collections\n./individual')
  await server.restart()
  await page.goto(`${server.baseURL}?layout=expanded`)
  await page.getByTestId('tab-suite').click()
  await revised.click()
  await edit.click()
  await expect(skills).toHaveValue('./collections\n./individual')
  expect(fs.readFileSync(manifest, 'utf8')).toBe(bytes)
  await page.getByLabel('Suite 名称', { exact: true }).fill('界面更新')
  await page.getByRole('button', { name: '保存 Suite', exact: true }).click()
  await expect(page.getByRole('button', { name: '界面更新 · external', exact: true })).toBeVisible()
  expect(JSON.parse(fs.readFileSync(manifest, 'utf8'))).toEqual({ ...changed, name: '界面更新' })
  expect(fs.readFileSync(path.join(shadow, 'suite.json'))).toEqual(shadowBytes)
  expect(fs.existsSync(path.join(server.cwd, 'shared definitions with spaces'))).toBe(false)
})

test('P25 Pi paths, prompts and explicit codemode round-trip independently of a same-named OMP package', async ({ page }) => {
  server = await startServer({ separateCwd: true })
  const omp = writeSuite(server, { id: 'first-omp', name: '同名工具', harness: 'omp', extensions: ['./omp.ts'] })
  const sibling = fs.readFileSync(path.join(omp, 'suite.json'))
  const directory = path.join(path.dirname(omp), 'first-pi')
  const manifest = path.join(directory, 'suite.json')
  await page.goto(`${server.baseURL}?layout=expanded`)
  await page.getByTestId('tab-suite').click()
  const list = page.getByRole('region', { name: 'Suite 列表', exact: true })
  const create = page.getByRole('button', { name: '创建 Suite', exact: true })
  await create.click()
  const host = page.getByLabel('适用宿主', { exact: true })
  const only = page.getByLabel('Codemode only', { exact: true })
  const prompts = page.getByRole('textbox', { name: 'Prompt templates', exact: true })
  const skills = page.getByRole('textbox', { name: 'skill 路径', exact: true })
  const extensions = page.getByRole('textbox', { name: 'extension 路径', exact: true })
  const mcp = page.getByLabel('mcp.json', { exact: true })
  const edit = page.getByRole('button', { name: '编辑 Suite', exact: true })
  const save = page.getByRole('button', { name: '保存 Suite', exact: true })
  await expect(only).toHaveCount(0)
  await expect(page.getByText(/Pi 递归查找，OMP 只检查当前目录和直接子目录.*留空不加载 skill/)).toBeVisible()
  for (const file of ['lsp.json', 'dap.json']) await expect(page.getByLabel(file, { exact: true })).toBeVisible()
  await host.selectOption('pi')
  for (const file of ['lsp.json', 'dap.json']) await expect(page.getByLabel(file, { exact: true })).toHaveCount(0)
  await expect(only).not.toBeChecked()
  const expected = {
    name: '同名工具', harness: 'pi', skills: ['./team skills', '../review'], extensions: ['../shared/entry.ts', './second.ts'],
    prompts: ['../prompts/review.md', './local prompt.md'], codemode: 'only',
  }
  const raw = '{"mcpServers":{"search":{"command":"./pi-search"}}}\n'
  await page.getByLabel('Suite ID', { exact: true }).fill('first-pi')
  await page.getByLabel('Suite 名称', { exact: true }).fill(expected.name)
  await skills.fill(expected.skills.join('\n'))
  await extensions.fill(expected.extensions.join('\n'))
  await prompts.fill(expected.prompts.join('\n'))
  await only.check()
  await mcp.fill(raw)
  await save.click()
  const pi = list.getByRole('button', { name: '同名工具 · first-pi', exact: true })
  await expect(pi).toContainText('Pi')
  expect(JSON.parse(fs.readFileSync(manifest, 'utf8'))).toEqual(expected)
  expect(fs.readdirSync(directory).sort()).toEqual(['mcp.json', 'suite.json'])
  await pi.click()
  await edit.click()
  await expect(host).toBeDisabled()
  await expect(host).toHaveValue('pi')
  await expect(prompts).toHaveValue(expected.prompts.join('\n'))
  await expect(only).toBeChecked()
  await expect(skills).toHaveValue(expected.skills.join('\n'))
  await expect(mcp).toHaveValue(raw)
  await only.uncheck()
  await skills.fill('')
  await save.click()
  await expect(edit).toBeVisible()
  expect(JSON.parse(fs.readFileSync(manifest, 'utf8'))).toEqual({ ...expected, skills: [], codemode: 'on' })
  expect(fs.readFileSync(path.join(omp, 'suite.json'))).toEqual(sibling)
  expect(fs.existsSync(path.join(omp, 'mcp.json'))).toBe(false)
  await page.setViewportSize({ width: 390, height: 844 })
  const back = page.getByRole('button', { name: '返回 Suite 列表', exact: true })
  await back.click()
  await list.getByRole('button', { name: 'Pi', exact: true }).click()
  await expect(list.getByRole('button', { name: '同名工具 · first-omp', exact: true })).toHaveCount(0)
  await pi.click()
  await edit.click()
  await expect(list).toBeHidden()
  await expect(extensions).toHaveValue(expected.extensions.join('\n'))
  await expect(skills).toHaveValue('')
  await expect(only).not.toBeChecked()
  await expectNoHorizontalOverflow(page)
  await back.click()
  await expect(pi).toBeFocused()
  await create.click()
  await expect(host).toHaveValue('pi')
})
