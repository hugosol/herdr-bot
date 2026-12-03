import { spawn } from 'node:child_process'
import { once } from 'node:events'
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, test } from '@playwright/test'
import { startLoopbackHttpServer, startServer } from '../../support/support'
import { jsonPost } from '../../support/ui'

const CHATS = '/api/chats/pi-durable'
const A = 'Alpha fixed draft'
const B = 'Beta fixed draft'
const FOLLOW_UP = 'Alpha second question'
const FIXTURE_KEY = 'owned-browser-interaction-key'
const OTHER_CHATS = ['Gamma', 'Delta', 'Epsilon', 'Zeta']

function chunk(content: string, stop = false) {
  const delta = stop ? {} : { role: 'assistant', content }
  return 'data: ' + JSON.stringify({ id: 'controlled', object: 'chat.completion.chunk', created: 1, model: 'mechanical',
    choices: [{ index: 0, delta, finish_reason: stop ? 'stop' : null }] }) + '\n\n'
}

async function holdNode(pid: number) {
  expect(Number.isSafeInteger(pid) && pid > 0).toBe(true)
  const script = "$ErrorActionPreference='Stop'; $p=[Diagnostics.Process]::GetProcessById(" + pid +
    "); $null=$p.Handle; [Console]::WriteLine('held'); $null=[Console]::ReadLine(); if (!$p.WaitForExit(8000)) { exit 1 }"
  const observer = spawn('powershell.exe', ['-NoProfile', '-Command', script], { windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'] })
  const finished = once(observer, 'close')
  const opened = once(observer.stdout, 'data')
  const first = await Promise.race([opened, finished])
  expect(String(first[0]).trim()).toBe('held')
  return async () => {
    observer.stdin.end()
    const [code] = await finished
    expect(code, 'pre-acquired Node process handle must signal').toBe(0)
  }
}

test('pi-durable:interaction follows two real Chats across tab switches, streamed text and background outcomes', async ({ page }, testInfo) => {
  // S1/S2/S3: the actual page and provider requests agree about the recipient,
  // even when the original tab is no longer selected; gates prevent final-only evidence.
  page.setDefaultTimeout(5000)
  const allowAlphaPartial = Promise.withResolvers<void>()
  const allowAlphaFinish = Promise.withResolvers<void>()
  const allowBetaFailure = Promise.withResolvers<void>()
  const captured: string[][] = []
  const provider = await startLoopbackHttpServer(async (request, response) => {
    if (request.method !== 'POST' || request.url !== '/v1/chat/completions' || request.headers.authorization !== 'Bearer ' + FIXTURE_KEY) {
      response.writeHead(400).end()
      return
    }
    const buffers: Buffer[] = []
    for await (const buffer of request) buffers.push(buffer)
    const body = JSON.parse(Buffer.concat(buffers).toString('utf8')) as { messages: { role: string; content: string }[] }
    const users = body.messages.filter(message => message.role === 'user').map(message => message.content)
    captured.push(users)
    if (users.at(-1) === B) {
      await allowBetaFailure.promise
      response.writeHead(400, { 'content-type': 'application/json' }).end(JSON.stringify({ error: { message: 'Controlled rejection' } }))
      return
    }
    response.writeHead(200, { 'content-type': 'text/event-stream' })
    if (users.at(-1) === A) {
      await allowAlphaPartial.promise
      response.write(chunk('Alpha partial'))
      await allowAlphaFinish.promise
      response.write(chunk(' and final.'))
    } else {
      response.write(chunk('Alpha follow-up answer.'))
    }
    response.end(chunk('', true) + 'data: [DONE]\n\n')
  })
  const nodes: (() => Promise<void>)[] = []
  try {
    const server = await startServer()
    try {
      const directory = path.dirname(server.localConfigPath)
      fs.writeFileSync(path.join(directory, 'auth.json'), JSON.stringify({ fixture: { type: 'api_key', key: FIXTURE_KEY } }))
      fs.writeFileSync(path.join(directory, 'models.json'), JSON.stringify({ providers: { fixture: {
        baseUrl: provider.baseURL + '/v1', api: 'openai-completions', models: [{ id: 'mechanical' }],
      } } }))
      const project = fileURLToPath(new URL('../../../../', import.meta.url))
      fs.appendFileSync(server.localConfigPath, '\nproject = ' + JSON.stringify(project) + '\n[core.chat.pi-durable]\nnode = ' +
        JSON.stringify(process.execPath) + "\nauth_file = 'auth.json'\ndata_directory = 'durable'\n")
      fs.writeFileSync(server.metadataFile, fs.readFileSync(server.metadataFile, 'utf8').replace('openai-codex/gpt-6.2-sol', 'fixture/mechanical'))
      await server.restart()
      const zone = 'owned-browser-parallel'
      await jsonPost(server.baseURL, '/api/zones', { id: zone, path: directory })
      for (const name of ['Alpha', 'Beta', ...OTHER_CHATS]) await jsonPost(server.baseURL, '/api/tasks', {
        name, chatName: name, agent: 'pi-durable', defaultZone: zone, model: 'gpt-6.2-sol', thinking: 'medium', skill: null, prompt: '',
      })
      const { tasks } = await server.getTasks()
      await page.goto(server.baseURL)
      await page.getByRole('tab', { name: 'pi-durable' }).click()
      const tab = (name: string) => page.getByRole('tab', { name, exact: true })
      const panel = (name: string) => page.getByRole('tabpanel', { name, exact: true })
      const draft = (name: string) => panel(name).getByRole('textbox', { name: '消息' })
      const send = (name: string) => panel(name).getByRole('button', { name: '发送' }).click()
      const openChat = async (name: string) => {
        await page.getByRole('button', { name: '发起 Chat' }).click()
        const dialog = page.getByTestId('chat-creation-dialog')
        await dialog.getByRole('combobox', { name: 'Task', exact: true }).selectOption(tasks.find(task => task.name === name)!.id)
        // Allow the backend's 30-second initialization deadline to settle before ending the scenario.
        const receipt = page.waitForResponse(reply => reply.url() === server.baseURL + CHATS && reply.request().method() === 'POST', { timeout: 35_000 })
        await dialog.getByTestId('chat-create-submit').click()
        const response = await receipt
        const launch = await response.json()
        expect(response.status(), JSON.stringify(launch)).toBe(201)
        nodes.push(await holdNode(launch.pid))
        await expect(tab(name)).toHaveAttribute('aria-selected', 'true')
        await expect(draft(name)).toHaveValue('')
        return launch.chatId as string
      }
      const alphaId = await openChat('Alpha')
      await draft('Alpha').fill(A)
      await openChat('Beta')
      await draft('Beta').fill(B)

      await tab('Alpha').click()
      await expect(draft('Alpha')).toHaveValue(A)
      await send('Alpha')
      await tab('Beta').click()
      await expect(draft('Beta')).toHaveValue(B)
      await expect.poll(() => captured).toEqual([[A]])
      await expect(tab('Alpha')).toContainText('处理中')
      allowAlphaPartial.resolve()
      await expect.poll(async () => {
        const observed = await page.request.get(server.baseURL + CHATS + '/' + alphaId)
        return (await observed.json()).streamingText
      }).toBe('Alpha partial')
      await expect(tab('Beta')).toHaveAttribute('aria-selected', 'true')
      await send('Beta')
      await tab('Alpha').click()
      await expect.poll(() => captured).toEqual([[A], [B]])
      await expect(panel('Alpha').getByText(A, { exact: true })).toBeVisible()
      await expect(panel('Alpha').getByText('Alpha partial', { exact: true })).toBeVisible()
      await expect(panel('Alpha').getByText('Alpha partial and final.', { exact: true })).toHaveCount(0)
      allowBetaFailure.resolve()
      await expect(tab('Beta')).toContainText('失败')
      await expect(tab('Alpha')).not.toContainText('失败')
      const partialScreenshot = testInfo.outputPath('partial-and-background-failure.png')
      await page.screenshot({ path: partialScreenshot })
      await testInfo.attach('partial-and-background-failure', { path: partialScreenshot, contentType: 'image/png' })

      await tab('Beta').click()
      await expect(panel('Beta').getByText(B, { exact: true })).toBeVisible()
      await expect(panel('Beta').getByRole('alert')).toHaveText('所选模型未能完成本次请求。')
      allowAlphaFinish.resolve()
      await expect(tab('Alpha')).toContainText('已完成')
      await expect(tab('Beta')).toHaveAttribute('aria-selected', 'true')
      const successScreenshot = testInfo.outputPath('background-success-on-alpha.png')
      await page.screenshot({ path: successScreenshot })
      await testInfo.attach('background-success-on-alpha', { path: successScreenshot, contentType: 'image/png' })
      await tab('Alpha').click()
      await expect(panel('Alpha').getByText('Alpha partial and final.', { exact: true })).toBeVisible()
      await expect(panel('Alpha').getByText('Alpha partial', { exact: true })).toHaveCount(0)
      // P11/P14: persistent observation must leave HTTP room for later
      // launches and turns, rather than using up Chrome's per-origin pool.
      for (const name of OTHER_CHATS) await openChat(name)
      await tab('Alpha').click()
      await draft('Alpha').fill(FOLLOW_UP)
      await send('Alpha')
      await expect(panel('Alpha').getByText('Alpha follow-up answer.', { exact: true })).toBeVisible()
      expect(captured).toEqual([[A], [B], [A, FOLLOW_UP]])
      const providerHistory = testInfo.outputPath('provider-user-history.json')
      fs.writeFileSync(providerHistory, JSON.stringify(captured, null, 2))
      await testInfo.attach('provider-user-history', { path: providerHistory, contentType: 'application/json' })
    } finally {
      try { await server.stop() }
      finally {
        await Promise.all(nodes.map(waitForExit => waitForExit()))
        await server.cleanup()
      }
    }
  } finally {
    allowAlphaPartial.resolve()
    allowAlphaFinish.resolve()
    allowBetaFailure.resolve()
    await provider.close()
  }
})
