import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, test } from '@playwright/test'
import { startServer } from '../../support/support'
import { jsonPost, zoneRowFor } from '../../support/ui'

test('pi-durable:auth_errors shows a real structured authentication refusal in the launch dialog', async ({ page }, testInfo) => {
  const server = await startServer()
  const secret = 'owned-browser-auth-sentinel'
  try {
    const directory = path.dirname(server.localConfigPath)
    fs.writeFileSync(path.join(directory, 'auth.json'), JSON.stringify({ unrelated: { type: 'api_key', key: secret } }))
    fs.writeFileSync(path.join(directory, 'models.json'), JSON.stringify({ providers: { fixture: {
      baseUrl: `${server.baseURL}/unavailable-model-api`, api: 'openai-completions', models: [{ id: 'mechanical' }],
    } } }))
    const project = fileURLToPath(new URL('../../../../', import.meta.url))
    fs.appendFileSync(server.localConfigPath, `project = ${JSON.stringify(project)}\n[core.chat.pi-durable]\nnode = ${JSON.stringify(process.execPath)}\nauth_file = 'auth.json'\ndata_directory = 'durable'\n`)
    await server.restart()
    const zone = 'owned-auth-errors'
    await jsonPost(server.baseURL, '/api/zones', { id: zone, path: directory })
    await jsonPost(server.baseURL, '/api/tasks', {
      name: 'Auth feedback', chatName: 'Auth feedback', agent: 'omp', model: 'default', thinking: 'default', skill: null, prompt: '',
    })
    const { tasks } = await server.getTasks()
    const task = tasks.find(entry => entry.name === 'Auth feedback')!

    // Exercise the existing launch UI's response handling in real Chrome. At
    // the network seam deliver the actual failure from the public direct-Chat
    // endpoint; Task routing and the new durable workspace are separate work.
    await page.route('**/api/chats', async route => {
      if (route.request().method() !== 'POST') return route.continue()
      const response = await route.fetch({
        url: `${server.baseURL}/api/chats/pi-durable`,
        postData: { zoneId: zone, name: 'Owned browser Chat', model: 'fixture/mechanical' },
      })
      await route.fulfill({ response })
    })

    await page.goto(server.baseURL)
    await page.getByTestId('tab-files').click()
    await zoneRowFor(page, zone).getByTestId('zone-create-chat').click()
    const dialog = page.getByTestId('chat-creation-dialog')
    await dialog.getByRole('combobox', { name: 'Task', exact: true }).selectOption(task.id)
    const submission = page.waitForResponse(response => response.url() === `${server.baseURL}/api/chats` && response.request().method() === 'POST')
    await dialog.getByTestId('chat-create-submit').click()
    const response = await submission
    expect(response.status()).toBe(502)
    expect(await response.json()).toMatchObject({ status: 'failed', failure: { code: 'auth-missing' } })
    await expect(dialog.getByTestId('chat-request-error')).toHaveText('指定的 Pi 认证文件没有所选 provider 的凭据。')
    await expect(dialog.getByTestId('chat-create-success')).toHaveCount(0)
    await expect(page.locator('body')).not.toContainText(secret)
    expect(server.diagnostics().includes(secret)).toBe(false)
    const screenshot = testInfo.outputPath('launch-auth-failure.png')
    await page.screenshot({ path: screenshot })
    await testInfo.attach('launch-auth-failure', { path: screenshot, contentType: 'image/png' })
  } finally {
    await server.cleanup()
  }
})
