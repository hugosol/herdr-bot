import { expect, test } from '@playwright/test'
import path from 'node:path'
import { selectChatOption } from '../../support/ui'
import { registerChat, startServer, type E2EServer } from '../../support/support'

let server: E2EServer | null = null
test.afterEach(async () => { await server?.cleanup(); server = null })

async function request(endpoint: string, body: unknown, method = 'POST') {
  const response = await fetch(`${server!.baseURL}${endpoint}`, {
    method, headers: { 'content-type': 'application/json' }, body: JSON.stringify(body),
  })
  expect(response.ok, await response.clone().text()).toBe(true)
  return response.json()
}

const taskInput = {
  name: 'Rerun source', taskType: 'normal',
  agent: 'omp', model: 'default', thinking: 'default', skill: null, suite: null,
  prompt: 'Original fixed instruction\nSecond line',
}

test('AH19 Rerun preserves recorded launch settings after Task edits and creates an independent Chat', async ({ page }, info) => {
  server = await startServer({ herdr: {} })
  const zone = 'test/rerun'
  await request('/api/zones', { id: zone, path: path.dirname(server.configPath) })
  const saved = await request('/api/tasks', taskInput)
  const taskId = saved.tasks[0].id as string
  const quickTitle = 'Release {task.name}'
  const preview = await request('/api/chats/preview', { zone, taskId })
  const original = await request('/api/chats', {
    zone, taskId, chatNo: preview.chatNo, expectedName: '[Rerun source] rerun · Release {task.name}',
    quickTitle, input: 'Original user input',
  })
  await expect.poll(async () => {
    const response = await fetch(`${server!.baseURL}/api/chats/${original.id}`)
    return (await response.json()).stage
  }).toBe('succeeded')
  await request(`/api/tasks/${encodeURIComponent(taskId)}`, { ...taskInput, prompt: 'Changed Task instruction' }, 'PUT')

  await page.goto(server.baseURL)
  await page.getByRole('tab', { name: 'chat', exact: true }).click()
  await page.getByRole('button', { name: '查看历史会话' }).click()
  const row = page.getByRole('row').filter({ hasText: '[Rerun source] rerun · Release {task.name}' })
  await row.getByRole('button', { name: 'Rerun', exact: true }).click()
  const dialog = page.getByTestId('chat-creation-dialog')
  await expect(dialog).toBeVisible()
  await expect(dialog.getByTestId('task')).toHaveJSProperty('value', taskId)
  await expect(dialog.getByTestId('chat-zone')).toHaveJSProperty('value', zone)
  await expect(dialog.getByTestId('chat-zone')).toContainText(zone)
  await expect(dialog.getByTestId('chat-input')).toHaveValue('Original user input')
  await expect(dialog.getByLabel('Herdr Workspace')).toHaveCount(0)
  await expect(dialog.getByTestId('chat-quick-title')).toHaveValue(quickTitle)
  await expect(dialog.getByTestId('chat-name-preview')).toHaveText('[Rerun source] rerun · Release {task.name}')
  const prompt = dialog.locator('details').filter({ has: page.locator('summary', { hasText: 'Task prompt' }) })
  await expect(prompt).not.toHaveAttribute('open', '')
  await prompt.locator('summary').click()
  await expect(prompt).toContainText(taskInput.prompt)
  await expect(prompt).not.toContainText('Changed Task instruction')
  await dialog.getByTestId('chat-input').fill('Edited rerun input')
  await expect(dialog.getByTestId('chat-create-submit')).toBeEnabled()
  await page.screenshot({ path: info.outputPath('rerun-prefilled.png'), fullPage: true })
  const response = page.waitForResponse(r => r.url().endsWith('/api/chats') && r.request().method() === 'POST')
  await dialog.getByTestId('chat-create-submit').click()
  const accepted = await response
  const submitted = accepted.request().postDataJSON()
  expect(submitted.prompt).toBe(taskInput.prompt)
  expect(submitted.input).toBe('Edited rerun input')
  expect(submitted.quickTitle).toBe(quickTitle)
  expect(submitted.chatNo).toMatch(/^[0-9a-f]{6}$/)
  expect(submitted.chatNo).not.toBe(preview.chatNo)
  expect(submitted).not.toHaveProperty('role')
  expect(submitted).not.toHaveProperty('workspaceTarget')
  await expect(dialog.getByTestId('chat-create-success')).toHaveText('创建成功，初始指示已提交')
  expect(server.herdrCalls().filter(call => call.kind === 'connect_input').map(call => call.input)).toEqual([
    `${taskInput.prompt}\n\nOriginal user input`,
    `${taskInput.prompt}\n\nEdited rerun input`,
  ])
  const history = await (await fetch(`${server.baseURL}/api/chats/history`)).json()
  expect(history.sessions).toHaveLength(2)
  expect(new Set(history.sessions.map((chat: { chatId: string }) => chat.chatId)).size).toBe(2)
  expect((await server.getTasks()).tasks[0].prompt).toBe('Changed Task instruction')
})

test('Rerun without launch metadata opens the shared dialog for manual completion', async ({ page }, info) => {
  await page.setViewportSize({ width: 390, height: 900 })
  server = await startServer({ herdr: {} })
  const zone = 'test/manual-rerun'
  const root = path.dirname(server.configPath)
  await request('/api/zones', { id: zone, path: root })
  const saved = await request('/api/tasks', taskInput)
  await registerChat(server, 'external-rerun', { agentType: 'omp', cwd: root, sessionName: 'External Chat' })
  await page.goto(server.baseURL)
  await page.getByRole('tab', { name: 'chat', exact: true }).click()
  await page.getByRole('button', { name: '查看历史会话' }).click()
  await page.getByRole('row').filter({ hasText: 'External Chat' }).getByRole('button', { name: 'Rerun', exact: true }).click()
  const dialog = page.getByTestId('chat-creation-dialog')
  await expect(dialog).toBeVisible()
  await expect(dialog.getByTestId('chat-input')).toHaveValue('')
  await expect(dialog.getByTestId('chat-quick-title')).toHaveValue('')
  await selectChatOption(dialog.getByTestId('task'), saved.tasks[0].id)
  await selectChatOption(dialog.getByTestId('chat-zone'), zone)
  await dialog.getByTestId('chat-input').fill('Manually supplied input')
  await expect(dialog.getByTestId('chat-name-preview')).toHaveText(/^\[Rerun source\] manual-rerun · [0-9a-f]{6}$/)
  await expect(dialog.getByTestId('chat-create-submit')).toBeEnabled()
  expect(server.herdrTabs()).toEqual([])
  await page.screenshot({ path: info.outputPath('rerun-missing-metadata-mobile.png'), fullPage: true })
})
