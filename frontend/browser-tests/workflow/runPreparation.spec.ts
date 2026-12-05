import fs from 'node:fs'
import path from 'node:path'
import { test, expect } from '@playwright/test'
import { startServer, type E2EServer } from '../support/support'
import { expectNoHorizontalOverflow } from '../support/ui'

let server: E2EServer | null = null
test.afterEach(async () => { await server?.cleanup(); server = null })

test('prepared Run survives restart, previews external edits and freezes only a validated launch', async ({ page }, info) => {
  page.setDefaultTimeout(10_000)
  server = await startServer({ separateCwd: true, herdr: { behavior: { native_session: { source: 'herdr:omp', agent: 'omp', kind: 'id', value: 'prepared-browser-manager' } } } })
  const root = path.dirname(server.configPath)
  const zonePath = path.join(root, 'bot-playground')
  fs.mkdirSync(zonePath)
  const zone = 'test/preparation'
  const zoneReply = await page.request.post(`${server.baseURL}/api/zones`, { data: { id: zone, path: zonePath } })
  expect(zoneReply.status()).toBe(200)
  const ids: Record<string, string> = {}
  for (const role of ['manager', 'normal']) {
    const reply = await page.request.post(`${server.baseURL}/api/tasks`, { data: { name: role, taskType: role, agent: 'omp', chatName: '{chat.no}', model: 'default', thinking: 'default', skill: null, prompt: 'ROLE' } })
    expect(reply.status()).toBe(200)
    ids[role] = (await reply.json()).tasks.find((task: { name: string }) => task.name === role).id
  }
  const maps = path.join(server.cwd, 'meta-data/workflow-maps')
  const bots = path.join(server.cwd, 'meta-data/bots')
  fs.mkdirSync(maps, { recursive: true })
  fs.mkdirSync(bots, { recursive: true })
  const source = { title: '预启动验收图', description: '', nodes: { A: { title: '原节点', bot_id: 'worker', input: 'ORIGINAL', zone, blocked_by: [] } } }
  const sourcePath = path.join(maps, 'prepared.json')
  fs.writeFileSync(sourcePath, JSON.stringify(source))
  fs.writeFileSync(path.join(bots, 'worker.json'), JSON.stringify({ id: 'worker', name: '', when: '', description: '', input_rule: '', output_rule: '', task_id: ids.normal }))

  await page.goto(`${server.baseURL}?layout=expanded`)
  await page.getByRole('tab', { name: 'scheduler', exact: true }).click()
  await page.getByRole('button', { name: source.title, exact: true }).click()
  await page.getByRole('button', { name: '开始', exact: true }).click()
  await page.getByRole('button', { name: '预启动', exact: true }).click({ timeout: 5_000 })
  await expect(page.getByRole('heading', { name: 'Run 详情', exact: true })).toBeVisible()
  const id = page.url().split('#workflow/')[1]
  const detailURL = () => `${server!.baseURL}/api/workflow/runs/${id}`
  const prepared = await (await page.request.get(detailURL())).json()
  expect(prepared.kind).toBe('prepared')
  expect(prepared.preparation.id).toBe(id)
  expect(server.herdrCalls()).toEqual([])
  const candidate = prepared.preparation.mapPath
  expect(JSON.parse(fs.readFileSync(candidate, 'utf8'))).toEqual(source)

  const form = page.getByRole('form', { name: 'Run 发起配置', exact: true })
  await form.getByRole('combobox', { name: '管理者 Task', exact: true }).selectOption(ids.manager)
  await form.getByRole('combobox', { name: '管理者 zone', exact: true }).selectOption(zone)
  await form.getByRole('textbox', { name: '本次要求', exact: true }).fill('本次副本运行要求')
  const saved = page.waitForResponse(response => response.request().method() === 'PUT' && response.url().endsWith(`/runs/${id}/launch-options`))
  await form.getByRole('button', { name: '保存发起配置', exact: true }).click()
  expect((await saved).ok()).toBe(true)
  await server.restart()
  await page.goto(`${server.baseURL}/#workflow/${id}`)
  await expect(form.getByRole('textbox', { name: '本次要求', exact: true })).toHaveValue('本次副本运行要求')
  await expect(form.getByRole('combobox', { name: '管理者 Task', exact: true })).toHaveValue(ids.manager)
  expect(server.herdrCalls()).toEqual([])

  fs.writeFileSync(candidate, '{ broken')
  await page.getByRole('button', { name: '刷新 Run', exact: true }).click()
  await expect(page.getByText(/Run Map 不可用/)).toBeVisible()
  await expect(form).toBeVisible()
  const rejected = page.waitForResponse(response => response.request().method() === 'POST' && response.url().endsWith(`/runs/${id}/launch-preview`))
  await form.getByRole('button', { name: '正式启动', exact: true }).click()
  expect((await rejected).ok()).toBe(false)
  expect((await (await page.request.get(detailURL())).json()).kind).toBe('prepared')
  expect(server.herdrCalls()).toEqual([])

  const edited = { ...source, title: '本次已改写', nodes: { B: { ...source.nodes.A, title: '新节点', input: 'EDITED FOR THIS RUN' } } }
  fs.writeFileSync(candidate, JSON.stringify(edited))
  await page.getByRole('button', { name: '刷新 Run', exact: true }).click()
  await expect(page.getByRole('region', { name: 'Run Map 只读预览', exact: true })).toContainText('新节点')
  const checked = page.waitForResponse(response => response.request().method() === 'POST' && response.url().endsWith(`/runs/${id}/validate`))
  await form.getByRole('button', { name: '校验', exact: true }).click()
  expect((await checked).ok()).toBe(true)
  expect(server.herdrCalls()).toEqual([])
  await expectNoHorizontalOverflow(page)
  await page.screenshot({ path: info.outputPath('prepared-map-desktop.png'), fullPage: true })
  await page.setViewportSize({ width: 390, height: 844 })
  await expectNoHorizontalOverflow(page)
  await page.screenshot({ path: info.outputPath('prepared-map-mobile.png'), fullPage: true })

  const started = page.waitForResponse(response => response.request().method() === 'POST' && response.url().endsWith(`/runs/${id}/launch-preview`))
  await form.getByRole('button', { name: '正式启动', exact: true }).click()
  expect((await started).ok()).toBe(true)
  expect(server.herdrCalls()).toEqual([])
  await page.getByRole('dialog').getByRole('button', { name: '批准本次操作', exact: true }).click()
  await expect(form).toHaveCount(0)
  const execution = await (await page.request.get(detailURL())).json()
  expect(execution.run.id).toBe(id)
  expect(Object.keys(execution.run.nodes)).toEqual(['B'])
  expect(execution.run.mapInput.runInput).toBe('本次副本运行要求')
  fs.writeFileSync(candidate, JSON.stringify(source))
  const frozen = await (await page.request.get(`${detailURL()}/map`)).json()
  expect(frozen.nodes.B.input).toBe('EDITED FOR THIS RUN')
  expect(frozen.nodes.A).toBeUndefined()
  expect(JSON.parse(fs.readFileSync(sourcePath, 'utf8'))).toEqual(source)
  expect(server.herdrCalls().filter(call => call.kind === 'agent_start')).toHaveLength(1)
})
