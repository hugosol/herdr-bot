import fs from 'node:fs'
import path from 'node:path'
import { expect, test } from '@playwright/test'
import { startServer, type E2EServer } from '../support/support'
import { switchToTaskList } from '../support/ui'

let server: E2EServer | null = null
test.afterEach(async () => { await server?.cleanup(); server = null })

// S1/S2/S3, P25/P26/P40. Independent labels and mappings are prewritten below.
// Violation: editor only refreshes on tab activation, or launch still uses compiled mappings.
test('同一真实进程重新打开编辑、保存和创建各自读取当前独立元数据', async ({ page }) => {
  server = await startServer({ herdr: {} })
  const current = server
  const original = fs.readFileSync(current.metadataFile, 'utf8')
  const literal = { name: '动态模型 Bot', chatName: '{zone.name}-{chat.no}', agent: 'omp', model: 'gpt-6.1-sol', thinking: 'high', skill: 'teach', prompt: '固定第一行\n固定第二行' }
  async function post(endpoint: string, body: unknown) {
    return fetch(`${current.baseURL}${endpoint}`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) })
  }
  const savedResponse = await post('/api/tasks', literal)
  expect(savedResponse.ok).toBe(true)
  const saved = (await savedResponse.json()).tasks[0]
  await page.goto(`${current.baseURL}?layout=expanded`)
  await page.getByTestId('tab-tasks').click()
  await switchToTaskList(page)
  await page.getByTestId('task-edit').click()
  await expect(page.getByTestId('task-prompt')).toHaveValue('固定第一行\n固定第二行')
  await page.getByTestId('task-cancel').click()

  // No tab change, page reload or process restart: reopening itself must fetch current choices.
  fs.writeFileSync(current.metadataFile, original.replace("label = 'GPT-6.1-Sol'", "label = '当前 GPT 显示名'") + `
[[models]]
id = 'lab-model'
label = '新增实验模型'
provider_model = 'example/new-model'
thinking = { omp = ['low', 'high'], pi = ['off'] }
`)
  const refreshedCatalog = page.waitForResponse(response => response.url().endsWith('/api/tasks') && response.request().method() === 'GET')
  await page.getByTestId('task-edit').click()
  const catalogResponse = await refreshedCatalog
  const catalogBody = await catalogResponse.text()
  expect(catalogResponse.status(), catalogBody).toBe(200)
  expect(JSON.parse(catalogBody).options.models).toContain('lab-model')
  await expect(page.getByTestId('task-model').locator('option[value="lab-model"]')).toHaveText('新增实验模型')
  await expect(page.getByTestId('task-model').locator('option[value="gpt-6.1-sol"]')).toHaveText('当前 GPT 显示名')
  await page.getByTestId('task-model').selectOption('lab-model')
  await expect(page.getByTestId('task-thinking')).toHaveValue('high')
  await page.getByTestId('task-cancel').click()

  // Same saved identifiers, new native mappings: must not require re-saving the task.
  fs.writeFileSync(current.metadataFile, original.replace('openai-codex/gpt-6.1-sol', 'catalog-provider/updated-gpt').replace("native_name = 'teach'", "native_name = 'updated-teach'"))
  const zonePath = path.join(path.dirname(current.metadataFile), 'catalog-zone')
  fs.mkdirSync(zonePath)
  const zonesResponse = await post('/api/zones', { id: 'test/zone', path: zonePath })
  const zone = (await zonesResponse.json()).zones[0].id
  const previewResponse = await post('/api/chats/preview', { zone, taskId: saved.id })
  const preview = await previewResponse.json()
  const createdResponse = await post('/api/chats', { zone, taskId: saved.id, chatNo: preview.chatNo, input: '本次第一行\n本次第二行' })
  expect(createdResponse.status).toBe(202)
  const created = await createdResponse.json()
  await expect.poll(async () => (await (await fetch(`${current.baseURL}/api/chats/${created.id}`)).json()).stage).toBe('succeeded')
  const start = current.herdrCalls().find((call) => call.kind === 'agent_start')
  expect((start?.args as string[]).slice(0, 4)).toEqual(['--model', 'catalog-provider/updated-gpt', '--thinking', 'high'])
  const prompts = current.herdrCalls().filter((call) => call.kind === 'connect_input')
  expect(prompts).toHaveLength(1)
  // Assert the complete native Skill and user payload, not appended system guidance wording.
  expect(prompts[0].input).toEqual({ name: 'updated-teach', args: '', instructions: '固定第一行\n固定第二行\n\n本次第一行\n本次第二行' })
  expect((await current.getTasks()).tasks[0]).toEqual(saved)
  const persisted = JSON.parse(fs.readFileSync(current.storageFile, 'utf8')).tasks[0]
  expect(Object.keys(persisted).sort()).toEqual(['agent', 'chatName', 'id', 'model', 'name', 'prompt', 'skill', 'taskType', 'thinking'])

  // Saving rechecks current capabilities independently from the options previously displayed.
  const restricted = original.replace(
    /(^id = 'gpt-6\.1-sol'\r?\n(?:(?!\[\[)[^\r\n]*\r?\n)*?^thinking = \{ )omp = \[[^\]\r\n]*\]/m,
    "$1omp = ['low']",
  )
  expect(restricted).not.toBe(original)
  fs.writeFileSync(current.metadataFile, restricted)
  const rejected = await post('/api/tasks', literal)
  expect(rejected.status).toBe(400)
  const accepted = await post('/api/tasks', { ...literal, thinking: 'low', skill: null, prompt: '' })
  expect(accepted.status).toBe(200)
  const acceptedBody = await accepted.json()
  expect(acceptedBody.tasks.at(-1)).toMatchObject({ thinking: 'low', skill: null, prompt: '' })
})
