import { spawn } from 'node:child_process'
import { once } from 'node:events'
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, type Locator, type Page, type Request, test } from '@playwright/test'
import { startLoopbackHttpServer, startServer } from '../../support/support'
import { jsonPost, selectAgentOption } from '../../support/ui'

const AGENTS = '/api/agents/console'
const A = 'Alpha fixed draft'
const B = 'Beta fixed draft'
const FOLLOW_UP = 'Alpha second question'
const FIXTURE_KEY = 'owned-browser-interaction-key'
const OTHER_AGENTS = ['Gamma', 'Delta', 'Epsilon', 'Zeta']

function consoleTab(page: Page) {
  return page.getByRole('tab', { name: 'console', exact: true })
}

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

test('console:history_resume opens persisted history, restores the same conversation and focuses an already open Agent', async ({ page }, testInfo) => {
  const captured: string[][] = []
  const table = '| 名称 | 状态 | 数量 | 单价 | 小计 | 日期 | 负责人 | 备注 |\n| :--- | --- | ---: | ---: | ---: | --- | --- | --- |\n| 示例 | 完成 | 2 | 20 | 40 | 12月 | Chief | 已核对 |'
  const answer = ['Committed browser answer.', table, '```javascript\nconst total = 40\n```'].join('\n\n')
  const provider = await startLoopbackHttpServer(async (request, response) => {
    if (request.method !== 'POST' || request.url !== '/v1/chat/completions' || request.headers.authorization !== 'Bearer ' + FIXTURE_KEY) {
      response.writeHead(400).end()
      return
    }
    const input: Buffer[] = []
    for await (const buffer of request) input.push(buffer)
    const body = JSON.parse(Buffer.concat(input).toString('utf8')) as { messages: { role: string; content: string }[] }
    captured.push(body.messages.filter(message => message.role === 'user').map(message => message.content))
    response.writeHead(200, { 'content-type': 'text/event-stream' })
    response.end(chunk(answer) + chunk('', true) + 'data: [DONE]\n\n')
  })
  const held: (() => Promise<void>)[] = []
  try {
    const server = await startServer()
    try {
      const directory = path.dirname(server.localConfigPath)
      const dock = path.join(directory, 'owned-history-dock')
      fs.mkdirSync(dock)
      fs.writeFileSync(path.join(directory, 'auth.json'), JSON.stringify({ fixture: { type: 'api_key', key: FIXTURE_KEY } }))
      fs.writeFileSync(path.join(directory, 'models.json'), JSON.stringify({ providers: { fixture: {
        baseUrl: provider.baseURL + '/v1', api: 'openai-completions', models: [{ id: 'mechanical' }],
      } } }))
      const project = fileURLToPath(new URL('../../../../', import.meta.url))
      fs.appendFileSync(server.localConfigPath, '\nproject = ' + JSON.stringify(project) + '\n[core.agent.pi-durable]' + "\nauth_file = 'auth.json'\n")
      await server.restart()
      await jsonPost(server.baseURL, '/api/docks', { id: 'history-dock', path: dock })
      const launch = await page.request.post(server.baseURL + AGENTS, { data: {
        dockId: 'history-dock', name: 'Browser history Agent', model: 'fixture/mechanical',
      } })
      expect(launch.status(), await launch.text()).toBe(201)
      const original = await launch.json() as { agentId: string; conversationId: number; runId: string; pid: number }
      held.push(await holdNode(original.pid))
      const name = 'Browser history Agent'
      const pathFor = AGENTS + '/' + original.agentId
      const history = page.getByRole('region', { name: 'Console 历史' })
      const agentTab = page.getByRole('tab', { name, exact: true })
      const active = page.getByRole('tabpanel', { name, exact: true })
      const resume = async (expected: number) => {
        const receipt = page.waitForResponse(response => response.url() === server.baseURL + pathFor + '/resume')
        await history.getByRole('button', { name: `Resume ${name}` }).click()
        const response = await receipt
        expect(response.status(), await response.text()).toBe(expected)
        return await response.json() as typeof original
      }
      const release = async () => {
        const receipt = page.waitForResponse(response => response.url() === server.baseURL + pathFor + '/release')
        await active.getByRole('button', { name: '释放会话' }).click()
        expect((await receipt).status()).toBe(200)
        await expect(agentTab).toHaveCount(0)
      }

      await page.goto(server.baseURL)
      await consoleTab(page).click()
      await page.getByRole('tab', { name: '历史', exact: true }).click()
      const row = history.getByRole('list', { name: '历史 Agent' }).getByRole('listitem')
      const title = row.locator('.console-history-title')
      await expect(title).toHaveText(name)
      await expect(row.locator('time')).toHaveText(/^\d{2}:\d{2}$/)
      await expect(row.getByText('Chat', { exact: true })).toBeVisible()
      await expect(row.getByTitle('已打开')).toBeVisible()
      await expect(row.getByText('history-dock', { exact: true })).toBeVisible()
      await expect(row.getByText('fixture/mechanical', { exact: true })).toBeVisible()
      await expect(row).toContainText('off')
      await expect(row).not.toContainText(original.agentId)
      await expect(row.getByRole('button', { name: `Resume ${name}`, exact: true })).toBeVisible()
      const memo = '待核对\n仅供用户查看 <review>'
      await row.getByRole('button', { name: '新增备注' }).click()
      await row.getByRole('textbox').fill(memo)
      await row.getByRole('button', { name: '保存', exact: true }).click()
      await expect(row.getByText(memo)).toBeVisible()
      expect(await resume(200)).toMatchObject(original)
      await expect(active.getByText('模型：fixture/mechanical', { exact: true })).toBeVisible()
      await expect(active.getByText('思考强度：off', { exact: true })).toBeVisible()
      await page.reload()
      await consoleTab(page).click()
      await expect(active.getByText('模型：fixture/mechanical', { exact: true })).toBeVisible()
      await expect(active.getByText('思考强度：off', { exact: true })).toBeVisible()
      const text = 'Persisted browser question'
      await active.getByRole('textbox', { name: '消息' }).fill(text)
      await active.getByRole('button', { name: '发送' }).click()
      await expect(active.getByText('Committed browser answer.')).toBeVisible()
      const copyTable = active.getByRole('button', { name: '复制 Markdown' })
      const copyCode = active.getByRole('button', { name: '复制代码' })
      const grid = active.getByRole('table')
      await expect(grid.getByRole('cell', { name: '已核对' })).toBeVisible()
      await expect(active.locator('pre .token.keyword')).toHaveText('const')
      await expect(copyTable).toHaveCSS('opacity', '0')
      await grid.hover()
      await expect(copyTable).toHaveCSS('opacity', '1')
      await copyTable.focus()
      await page.keyboard.press('Tab')
      await expect(copyCode).toBeFocused()
      await expect(copyCode).toHaveCSS('opacity', '1')
      await page.screenshot({ path: testInfo.outputPath('markdown-desktop.png') })
      await page.setViewportSize({ width: 390, height: 844 })
      await active.getByRole('textbox', { name: '消息' }).focus()
      await page.mouse.move(0, 0)
      await expect(copyTable).toHaveCSS('opacity', '1')
      await expect(copyCode).toHaveCSS('opacity', '1')
      expect(await grid.evaluate(element => element.parentElement!.scrollWidth > element.parentElement!.clientWidth)).toBe(true)
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
      await page.screenshot({ path: testInfo.outputPath('markdown-mobile.png') })
      await page.setViewportSize({ width: 1280, height: 900 })
      await release()
      await held.shift()!()
      await page.getByRole('tab', { name: '历史', exact: true }).click()
      await expect(title).toHaveText(name)
      await expect(row).not.toContainText(/已打开|已释放/)
      await expect(history).not.toContainText(text)
      await expect(history).not.toContainText('Committed browser answer.')
      await expect(history.getByRole('article')).toHaveCount(0)
      for (const width of [1440, 768, 390]) {
        await page.setViewportSize({ width, height: width === 390 ? 844 : 900 })
        await expect(title).toBeVisible()
        expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true)
        const rowBox = await row.boundingBox()
        const actionBox = await row.getByRole('button', { name: `Resume ${name}` }).boundingBox()
        expect(actionBox!.x + actionBox!.width).toBeLessThanOrEqual(rowBox!.x + rowBox!.width)
        const search = history.getByRole('searchbox', { name: '查找历史' })
        await search.fill('BROWSER')
        await expect(history.getByText('匹配 1 条 Agent')).toBeVisible()
        await history.getByRole('button', { name: '清空搜索' }).click()
        await expect(history.getByText('1 条 Agent', { exact: true })).toBeVisible()
        await expect(title).toHaveText(name)
        const screenshot = testInfo.outputPath(`released-history-${width}.png`)
        await page.screenshot({ path: screenshot, fullPage: true })
        await testInfo.attach(`released-history-${width}`, { path: screenshot, contentType: 'image/png' })
      }
      await page.setViewportSize({ width: 1280, height: 900 })
      expect(captured).toEqual([[text]])

      await server.restart()
      await page.goto(server.baseURL)
      await consoleTab(page).click()
      await page.getByRole('tab', { name: '历史', exact: true }).click()
      await expect(title).toHaveText(name)
      await expect(row.getByText(memo)).toBeVisible()
      await expect(history).not.toContainText('Committed browser answer.')
      const restored = await resume(201)
      held.push(await holdNode(restored.pid))
      expect(restored.agentId).toBe(original.agentId)
      expect(restored.conversationId).toBe(original.conversationId)
      expect(restored.runId).not.toBe(original.runId)
      await expect(active.getByText('模型：fixture/mechanical', { exact: true })).toBeVisible()
      await expect(active.getByText('思考强度：off', { exact: true })).toBeVisible()
      await expect(agentTab).toHaveAttribute('aria-selected', 'true')
      await expect(active.getByText('Committed browser answer.')).toBeVisible()
      await expect(grid.getByRole('cell', { name: '已核对' })).toBeVisible()
      await active.getByRole('textbox', { name: '消息' }).fill('keep this draft')
      await page.getByRole('tab', { name: '历史', exact: true }).click()
      const search = history.getByRole('searchbox', { name: '查找历史' })
      await search.fill('待核对')
      await expect(history.getByText('匹配 1 条 Agent')).toBeVisible()
      await row.getByRole('button', { name: '编辑备注' }).click()
      await expect(row.getByRole('textbox')).toHaveValue(memo)
      await row.getByRole('textbox').fill('已核对')
      await row.getByRole('button', { name: '保存', exact: true }).click()
      await expect(history.getByText(/没有匹配的历史/)).toBeVisible()
      await history.getByRole('button', { name: '清空搜索' }).click()
      await expect(row.getByText('已核对', { exact: true })).toBeVisible()
      expect(await resume(200)).toMatchObject(restored)
      await expect(agentTab).toHaveCount(1)
      await expect(active.getByRole('textbox', { name: '消息' })).toHaveValue('keep this draft')
      expect(captured).toEqual([[text]])
      await release()
      await held.shift()!()

      fs.renameSync(dock, path.join(directory, 'moved-history-dock'))
      await page.getByRole('tab', { name: '历史', exact: true }).click()
      await resume(502)
      await expect(row.getByRole('alert')).toContainText('原工作目录不可用')
      await expect(row.getByRole('button', { name: `Resume ${name}`, exact: true })).toBeEnabled()
      await expect(history).not.toContainText('Committed browser answer.')
      await expect(agentTab).toHaveCount(0)
      expect(captured).toEqual([[text]])
      const refusedScreenshot = testInfo.outputPath('history-resume-refused.png')
      await page.screenshot({ path: refusedScreenshot })
      await testInfo.attach('history-resume-refused', { path: refusedScreenshot, contentType: 'image/png' })
    } finally {
      await server.stop()
      await Promise.all(held.splice(0).map(confirm => confirm()))
      await server.cleanup()
    }
  } finally {
    await provider.close()
  }
})

async function expectPlainAgent(agent: Locator) {
  const navigation = { name: /会话树|执行详情/, includeHidden: true }
  await expect(agent.getByRole('button', navigation)).toHaveCount(0)
  await expect(agent.getByRole('region', navigation)).toHaveCount(0)
  await expect(agent.getByRole('separator', { name: '调整执行详情宽度' })).toHaveCount(0)
  await expect(agent.getByRole('dialog', { name: '编排详情', includeHidden: true })).toHaveCount(0)
}

test('console:interaction follows two real Agents across tab switches, streamed text and background outcomes', async ({ browser, page }, testInfo) => {
  const focusRequests: string[] = []
  const recordFocus = (request: Request) => {
    const { pathname } = new URL(request.url())
    if (pathname.startsWith(AGENTS + '/') && pathname.endsWith('/focus')) focusRequests.push(pathname)
  }
  page.on('request', recordFocus)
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
      fs.appendFileSync(server.localConfigPath, '\nproject = ' + JSON.stringify(project) + '\n[core.agent.pi-durable]' + "\nauth_file = 'auth.json'\n")
      fs.writeFileSync(server.metadataFile, fs.readFileSync(server.metadataFile, 'utf8').replace('openai-codex/gpt-6.2-sol', 'fixture/mechanical'))
      await server.restart()
      const dock = 'owned-browser-parallel'
      await jsonPost(server.baseURL, '/api/docks', { id: dock, path: directory })
      for (const name of ['Alpha', 'Beta', ...OTHER_AGENTS]) await jsonPost(server.baseURL, '/api/tasks', {
        name, harness: 'pi-durable', defaultDock: dock, model: 'gpt-6.2-sol', thinking: 'medium', skill: null, prompt: '',
      })
      const { tasks } = await server.getTasks()
      await page.goto(server.baseURL)
      await consoleTab(page).click()
      const title = (name: string) => `Agent · Parallel ${name}`
      const tab = (name: string) => page.getByRole('tab', { name: title(name), exact: true })
      const panel = (name: string) => page.getByRole('tabpanel', { name: title(name), exact: true })
      const draft = (name: string) => panel(name).getByRole('textbox', { name: '消息' })
      const send = (name: string) => panel(name).getByRole('button', { name: '发送' }).click()
      const openAgent = async (name: string) => {
        await page.getByRole('button', { name: '发起 Agent' }).click()
        const dialog = page.getByTestId('agent-launch-dialog')
        await selectAgentOption(dialog.getByTestId('task'), tasks.find(task => task.name === name)!.id)
        await dialog.getByTestId('agent-quick-title').fill(`Parallel ${name}`)
        await expect(dialog.getByTestId('agent-name-preview')).toHaveText(title(name))
        // Allow the backend's 30-second initialization deadline to settle before ending the scenario.
        const receipt = page.waitForResponse(reply => reply.url() === server.baseURL + AGENTS && reply.request().method() === 'POST', { timeout: 35_000 })
        await dialog.getByTestId('agent-launch-submit').click()
        const response = await receipt
        const launch = await response.json()
        expect(response.status(), JSON.stringify(launch)).toBe(201)
        expect(response.request().postDataJSON().quickTitle).toBe(`Parallel ${name}`)
        expect(launch.name).toBe(title(name))
        nodes.push(await holdNode(launch.pid))
        await expect(tab(name)).toHaveAttribute('aria-selected', 'true')
        await expect(draft(name)).toHaveValue('')
        await expect(panel(name).getByText('模型：fixture/mechanical', { exact: true })).toBeVisible()
        await expect(panel(name).getByText('思考强度：medium', { exact: true })).toBeVisible()
        if (name === 'Alpha') for (const width of [1440, 768, 390]) {
          await page.setViewportSize({ width, height: 900 })
          const metadata = panel(name).locator('.console-model-settings')
          await expect(metadata).toBeVisible()
          expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
          await page.screenshot({ path: testInfo.outputPath(`model-settings-${width}.png`) })
        }
        await page.setViewportSize({ width: 1280, height: 900 })
        return launch.agentId as string
      }
      const alphaId = await openAgent('Alpha')
      await draft('Alpha').fill(A)
      await openAgent('Beta')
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
        const observed = await page.request.get(server.baseURL + AGENTS + '/' + alphaId)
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
      for (const name of OTHER_AGENTS) await openAgent(name)
      await tab('Alpha').click()
      await expectPlainAgent(panel('Alpha'))
      const mobile = await browser.newContext({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true })
      try {
        const touch = await mobile.newPage()
        touch.on('request', recordFocus)
        await touch.goto(server.baseURL)
        await consoleTab(touch).tap()
        await touch.getByRole('button', { name: '切换会话' }).tap()
        await touch.getByRole('tab', { name: title('Alpha'), exact: true }).tap()
        const alpha = touch.getByRole('tabpanel', { name: title('Alpha'), exact: true })
        await expect(alpha.getByText('Alpha partial and final.', { exact: true })).toBeVisible()
        await expectPlainAgent(alpha)
        const touchDraft = alpha.getByRole('textbox', { name: '消息' })
        await touchDraft.tap()
        await expect(touchDraft).toBeFocused()
        await touchDraft.fill('Alpha unsent touch draft')

        await draft('Alpha').fill(FOLLOW_UP)
        await send('Alpha')
        await expect(panel('Alpha').getByText('Alpha follow-up answer.', { exact: true })).toBeVisible()
        await expect(alpha.getByText('Alpha follow-up answer.', { exact: true })).toBeVisible()
        await expect(touchDraft).toHaveValue('Alpha unsent touch draft')
        await expectPlainAgent(alpha)
        await touch.screenshot({ path: testInfo.outputPath('07-plain.png') })
      } finally {
        await mobile.close()
      }
      expect(focusRequests).toEqual([])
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

test('console:reconnect refreshes, reconnects and reopens a real page without restarting or replaying input', async ({ page, context }, testInfo) => {
  const name = 'Owned reconnect Agent'
  const initial = 'Owned reconnect initial instruction'
  const question = 'Identical bytes, independent input after recovery'
  const firstReply = 'Initial browser reply.'
  const toolReply = 'Reply committed during the SSE gap.'
  const nextReply = 'A separate browser reply.'
  const captured: string[][] = []
  const provider = await startLoopbackHttpServer(async (request, response) => {
    if (request.method !== 'POST' || request.url !== '/v1/chat/completions' || request.headers.authorization !== 'Bearer ' + FIXTURE_KEY) {
      response.writeHead(400).end()
      return
    }
    const buffers: Buffer[] = []
    for await (const buffer of request) buffers.push(buffer)
    const { messages } = JSON.parse(Buffer.concat(buffers).toString()) as { messages: { role: string; content: string }[] }
    const users = messages.filter(message => message.role === 'user').map(message => message.content)
    captured.push(users)
    response.writeHead(200, { 'content-type': 'text/event-stream' })
    if (users.length === 2 && !messages.some(message => message.role === 'tool')) {
      const frame = (delta: object, finish: string | null) => 'data: ' + JSON.stringify({ id: 'owned-reconnect', object: 'chat.completion.chunk',
        created: 1, model: 'mechanical', choices: [{ index: 0, delta, finish_reason: finish }] }) + '\n\n'
      response.end(frame({ role: 'assistant', tool_calls: [{ index: 0, id: 'owned-read', type: 'function',
        function: { name: 'read', arguments: '{"path":"owned.txt"}' } }] }, null) + frame({}, 'tool_calls') + 'data: [DONE]\n\n')
      return
    }
    response.end(chunk(users.length === 1 ? firstReply : users.length === 2 ? toolReply : nextReply) + chunk('', true) + 'data: [DONE]\n\n')
  })
  try {
    const server = await startServer()
    let confirmExit: (() => Promise<void>) | undefined
    try {
      const directory = path.dirname(server.localConfigPath)
      fs.writeFileSync(path.join(directory, 'owned.txt'), 'reconnect fixture\n')
      fs.writeFileSync(path.join(directory, 'auth.json'), JSON.stringify({ fixture: { type: 'api_key', key: FIXTURE_KEY } }))
      fs.writeFileSync(path.join(directory, 'models.json'), JSON.stringify({ providers: { fixture: {
        baseUrl: provider.baseURL + '/v1', api: 'openai-completions', models: [{ id: 'mechanical' }],
      } } }))
      const project = fileURLToPath(new URL('../../../../', import.meta.url))
      fs.appendFileSync(server.localConfigPath, '\nproject = ' + JSON.stringify(project) + '\n[core.agent.pi-durable]' + "\nauth_file = 'auth.json'\n")
      fs.writeFileSync(server.metadataFile, fs.readFileSync(server.metadataFile, 'utf8').replace('openai-codex/gpt-6.2-sol', 'fixture/mechanical'))
      await server.restart()
      await jsonPost(server.baseURL, '/api/docks', { id: 'owned-reconnect', path: directory })
      await jsonPost(server.baseURL, '/api/tasks', {
        name, harness: 'pi-durable', defaultDock: 'owned-reconnect',
        model: 'gpt-6.2-sol', thinking: 'medium', skill: null, prompt: initial,
      })
      const { tasks } = await server.getTasks()

      // The page uses real HTTP. Only the browser-facing connections are
      // interrupted; no injected SSE frames or substitute product responses.
      const streams = new Set<() => void>()
      let gate: PromiseWithResolvers<void> | undefined
      let streamAttempts = 0
      let lostReceipt = false
      let lostStatus: number | undefined
      const inputs: { requestId: string; runId: string; text: string }[] = []
      let launches = 0
      let resumes = 0
      const relay = await startLoopbackHttpServer(async (request, response) => {
        const pathname = request.url ?? '/'
        const isStream = pathname.startsWith(AGENTS + '/events?')
        const isInput = request.method === 'POST' && pathname.endsWith('/input')
        if (request.method === 'POST' && pathname === AGENTS) launches++
        if (request.method === 'POST' && pathname.endsWith('/resume')) resumes++
        const controller = new AbortController()
        const disconnect = () => response.destroy()
        response.once('close', () => { controller.abort(); streams.delete(disconnect) })
        try {
          if (isStream) {
            streamAttempts++
            await gate?.promise
            if (controller.signal.aborted) return
            streams.add(disconnect)
          }
          const headers = new Headers()
          if (request.headers['content-type']) headers.set('content-type', request.headers['content-type'])
          const buffers: Buffer[] = []
          if (request.method === 'POST') for await (const buffer of request) buffers.push(buffer)
          const body = buffers.length ? Buffer.concat(buffers) : undefined
          if (isInput) inputs.push(JSON.parse(body!.toString()))
          const upstream = await fetch(server.baseURL + pathname, { method: request.method, headers, body, signal: controller.signal })
          if (isInput && lostReceipt) {
            lostReceipt = false
            lostStatus = upstream.status
            const receipt = await upstream.text()
            // Forward the genuine status and start of the body, then drop
            // the connection. Chrome cannot retry an unstarted response.
            response.writeHead(upstream.status, {
              'content-type': upstream.headers.get('content-type')!, 'content-length': Buffer.byteLength(receipt),
            })
            response.write(receipt.slice(0, 1), () => response.socket?.end())
            return
          }
          response.writeHead(upstream.status, { 'content-type': upstream.headers.get('content-type') ?? 'application/octet-stream' })
          if (upstream.body) for await (const data of upstream.body) response.write(data)
          response.end()
        } catch (error) {
          if (!controller.signal.aborted) response.destroy(error instanceof Error ? error : undefined)
        }
      })
      let current = page
      try {
        const panel = () => current.getByRole('tabpanel', { name: /^Agent · [0-9a-f]{6}$/ })
        const screenshot = async (stage: string) => {
          const output = testInfo.outputPath(stage + '.png')
          await current.screenshot({ path: output, fullPage: true })
          await testInfo.attach(stage, { path: output, contentType: 'image/png' })
        }
        await current.goto(relay.baseURL)
        await consoleTab(current).click()
        await current.getByRole('button', { name: '发起 Agent' }).click()
        const dialog = current.getByTestId('agent-launch-dialog')
        await selectAgentOption(dialog.getByTestId('task'), tasks.find(task => task.name === name)!.id)
        const receipt = current.waitForResponse(reply => reply.url() === relay.baseURL + AGENTS && reply.request().method() === 'POST', { timeout: 35_000 })
        await dialog.getByTestId('agent-launch-submit').click()
        const launch = await receipt
        expect(launch.status(), await launch.text()).toBe(201)
        const { agentId, runId, conversationId, pid } = await launch.json()
        confirmExit = await holdNode(pid)
        const identity = { agentId, runId, conversationId, pid }
        const agentUrl = server.baseURL + AGENTS + '/' + agentId
        const expectRun = async () => {
          const active = await context.request.get(agentUrl)
          expect(active.ok(), await active.text()).toBe(true)
          expect(await active.json()).toMatchObject(identity)
          expect([launches, resumes]).toEqual([1, 0])
        }
        const history = async () => {
          const result = await context.request.get(server.baseURL + AGENTS + '/history/' + agentId)
          expect(result.ok(), await result.text()).toBe(true)
          return await result.json() as { messages: { role: string; text: string }[]; tools?: { path: string; status: string }[] }
        }
        const nativeInputs = async () => (await history()).messages.filter(message => message.role === 'user').map(message => message.text)
        await expect(panel().getByText(firstReply)).toBeVisible()
        expect(captured).toEqual([[initial]])
        expect(await nativeInputs()).toEqual([initial])

        await current.reload()
        await consoleTab(current).click()
        await expect(panel().getByText(initial, { exact: true })).toBeVisible()
        await expect(panel().getByText(firstReply)).toBeVisible()
        await expectRun()
        expect(captured).toEqual([[initial]])
        expect(await nativeInputs()).toEqual([initial])
        await screenshot('after-refresh')

        await expect.poll(() => streams.size).toBe(1)
        const previousAttempts = streamAttempts
        gate = Promise.withResolvers<void>()
        for (const disconnect of streams) disconnect()
        lostReceipt = true
        await panel().getByRole('textbox', { name: '消息' }).fill(question)
        await panel().getByRole('button', { name: '发送' }).click()
        await expect(panel().getByRole('alert')).toContainText('未确认输入是否提交')
        expect(lostStatus).toBe(202)
        await expect.poll(async () => (await history()).messages.at(-1)?.text).toBe(toolReply)
        await expect(panel().getByText(toolReply)).toHaveCount(0)
        await expect.poll(() => streamAttempts).toBeGreaterThan(previousAttempts)
        const recovered = current.waitForResponse(result => result.url() === relay.baseURL + AGENTS + '/history/' + agentId)
        gate.resolve()
        gate = undefined
        expect((await recovered).ok()).toBe(true)
        await expect(panel().getByText(toolReply)).toBeVisible()
        const expectTool = async () => {
          const tool = panel().getByRole('listitem').filter({ hasText: 'owned.txt' })
          const showTools = panel().getByRole('button', { name: '显示工具详情', exact: true })
          await expect(showTools).toBeVisible()
          await expect(tool).toBeHidden()
          await showTools.click()
          await expect(tool.getByText('done', { exact: true })).toBeVisible()
        }
        await expectTool()
        const firstRounds = [[initial], [initial, question], [initial, question]]
        await expectRun()
        expect(captured).toEqual(firstRounds)
        expect(await nativeInputs()).toEqual([initial, question])
        expect(inputs).toHaveLength(1)
        await screenshot('after-event-reconnect')

        // Reopen with the unresolved input saved by the previous release.
        await current.evaluate(key => {
          const pending = localStorage.getItem('console:pending:' + key)
          if (!pending) throw new Error('Missing unconfirmed input')
          localStorage.setItem('orchestrate:pending:' + key, pending)
          localStorage.removeItem('console:pending:' + key)
        }, `${agentId}:${runId}:${conversationId}`)
        await current.close()
        current = await context.newPage()
        await current.goto(relay.baseURL)
        await consoleTab(current).click()
        await expect(panel().getByText(firstReply)).toBeVisible()
        await expect(panel().getByText(toolReply)).toBeVisible()
        await expectTool()
        await expect(panel().getByRole('alert')).toContainText('未确认输入是否提交')
        await expectRun()
        expect(captured).toEqual(firstRounds)
        expect(await nativeInputs()).toEqual([initial, question])
        expect(inputs).toHaveLength(1)
        await screenshot('after-page-reopen')

        await panel().getByRole('button', { name: '按同一请求重传' }).click()
        await expect(panel().getByRole('alert')).toHaveCount(0)
        expect(inputs).toEqual([inputs[0], inputs[0]])
        expect(captured).toEqual(firstRounds)
        expect(await nativeInputs()).toEqual([initial, question])
        await panel().getByRole('textbox', { name: '消息' }).fill(question)
        await panel().getByRole('button', { name: '发送' }).click()
        await expect(panel().getByText(nextReply)).toBeVisible()
        expect(inputs[2]).toMatchObject({ runId, text: question })
        expect(inputs[2].requestId).not.toBe(inputs[0].requestId)
        expect(captured).toEqual([...firstRounds, [initial, question, question]])
        expect(await nativeInputs()).toEqual([initial, question, question])
        await expectRun()
        await panel().getByRole('button', { name: '释放会话' }).click()
        await expect(panel()).toHaveCount(0)
      } finally {
        gate?.resolve()
        await current.close()
        await relay.close()
      }
    } finally {
      try { await server.stop() }
      finally {
        await confirmExit?.()
        await server.cleanup()
      }
    }
  } finally {
    await provider.close()
  }
})
