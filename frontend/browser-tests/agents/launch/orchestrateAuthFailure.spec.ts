import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, test } from '@playwright/test'
import { startServer } from '../../support/support'
import { jsonPost, selectAgentOption, dockRowFor } from '../../support/ui'

test('orchestrate:auth_errors shows a real structured authentication refusal in the launch dialog', async ({ page }, testInfo) => {
  const server = await startServer()
  const secret = 'owned-browser-auth-sentinel'
  try {
    const directory = path.dirname(server.localConfigPath)
    fs.writeFileSync(path.join(directory, 'auth.json'), JSON.stringify({ unrelated: { type: 'api_key', key: secret } }))
    fs.writeFileSync(path.join(directory, 'models.json'), JSON.stringify({ providers: { fixture: {
      baseUrl: `${server.baseURL}/unavailable-model-api`, api: 'openai-completions', models: [{ id: 'mechanical' }],
    } } }))
    const project = fileURLToPath(new URL('../../../../', import.meta.url))
    fs.appendFileSync(server.localConfigPath, `project = ${JSON.stringify(project)}\n[core.agent.pi-durable]\nauth_file = 'auth.json'\n`)
    fs.writeFileSync(server.metadataFile, fs.readFileSync(server.metadataFile, 'utf8')
      .replace('openai-codex/gpt-6.2-sol', 'fixture/mechanical'))
    await server.restart()
    const dock = 'owned-auth-errors'
    await jsonPost(server.baseURL, '/api/docks', { id: dock, path: directory })
    await jsonPost(server.baseURL, '/api/tasks', {
      name: 'Auth feedback', harness: 'pi-durable', model: 'gpt-6.2-sol', thinking: 'medium', skill: null, prompt: '',
    })
    const { tasks } = await server.getTasks()
    const task = tasks.find(entry => entry.name === 'Auth feedback')!

    await page.goto(server.baseURL)
    await page.getByTestId('tab-files').click()
    await dockRowFor(page, dock).getByTestId('dock-launch-agent').click()
    const dialog = page.getByTestId('agent-launch-dialog')
    await selectAgentOption(dialog.getByTestId('task'), task.id)
    const submission = page.waitForResponse(response => response.url() === `${server.baseURL}/api/agents/orchestrate` && response.request().method() === 'POST')
    await dialog.getByTestId('agent-launch-submit').click()
    const response = await submission
    expect(response.status()).toBe(502)
    expect(await response.json()).toMatchObject({ status: 'failed', failure: { code: 'auth-missing' } })
    await expect(dialog.getByTestId('agent-request-error')).toHaveText('指定的 Pi 认证文件没有所选 provider 的凭据。')
    await expect(dialog.getByTestId('agent-launch-success')).toHaveCount(0)
    await expect(page.locator('body')).not.toContainText(secret)
    expect(server.diagnostics().includes(secret)).toBe(false)
    const screenshot = testInfo.outputPath('launch-auth-failure.png')
    await page.screenshot({ path: screenshot })
    await testInfo.attach('launch-auth-failure', { path: screenshot, contentType: 'image/png' })
  } finally {
    await server.cleanup()
  }
})
