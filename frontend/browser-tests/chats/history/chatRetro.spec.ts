import { expect, test } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { registerChat, retireChat, startServer, type ChatConnection, type E2EServer } from '../../support/support'

let server: E2EServer | null = null
test.afterEach(async () => { await server?.cleanup(); server = null })

async function post(endpoint: string, body: unknown) {
  const response = await fetch(`${server!.baseURL}${endpoint}`, {
    method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body),
  })
  expect(response.ok, await response.clone().text()).toBe(true)
  return response.json()
}

for (const [agent, width] of [['pi', 1280], ['omp', 390]] as const) {
  test(`session-identity-fork-groups: Retro and Resume select one same-name ${agent} record at ${width}px`, async ({ page }, info) => {
    await page.setViewportSize({ width, height: 900 })
    server = await startServer({ herdr: {} })
    const root = path.dirname(server.configPath)
    fs.writeFileSync(server.storageFile, JSON.stringify({ tasks: [{
      id: 'task-retro', name: 'Retro review', chatName: 'Retro {chat.no}', taskType: 'normal',
      agent: 'omp', model: 'default', thinking: 'default', skill: null, prompt: '', suite: null,
    }] }))
    await server.restart()
    const zones = await post('/api/zones', { id: 'test/history', path: root })
    const cwd = zones.zones[0].path as string
    const id = `same-native-prefix-original-${agent}`
    const fork = `same-native-prefix-fork-${agent}`
    const sourceFile = path.join(root, `${id}.jsonl`)
    const forkFile = path.join(root, `${fork}.jsonl`)
    const header = (sessionId: string) => `${JSON.stringify({ type: 'session', version: 3, id: sessionId, cwd })}\n`
    fs.writeFileSync(sourceFile, header(id))
    fs.writeFileSync(forkFile, header(fork))
    const connection = await registerChat(server, id, { agentType: agent, cwd, sessionName: 'Same conversation title', sessionFile: sourceFile })
    await retireChat(server, connection)
    const branch = await registerChat(server, fork, { agentType: agent, cwd, sessionName: 'Same conversation title', sessionFile: forkFile,
      forkSources: [{ kind: 'fork', sessionId: fork, parentSessionId: id }] })
    expect(branch.chatId).toBe(connection.chatId)
    const definitions = (await server.getTasks()).tasks
    await page.goto(server.baseURL)
    await page.getByRole('tab', { name: 'chat', exact: true }).click()
    await page.getByRole('button', { name: '查看历史会话' }).click()
    const records = page.getByRole('list', { name: '原生会话记录' })
    await expect(records.getByRole('listitem')).toHaveCount(2)
    for (const summary of await records.getByText('会话详情', { exact: true }).all()) await summary.click()
    const selected = records.getByRole('listitem').filter({ has: page.getByText(id, { exact: true }) })
    await expect(selected.getByText(id, { exact: true })).toBeVisible()
    await expect(selected.getByRole('button', { name: 'Resume' })).toBeEnabled()
    await expect(records.getByRole('listitem').filter({ has: page.getByText(fork, { exact: true }) }).getByRole('button', { name: 'Resume' })).toBeDisabled()
    const retro = selected.getByRole('button', { name: 'Retro', exact: true })
    await expect(retro).toBeEnabled()
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
    await page.screenshot({ path: info.outputPath(`retro-history-${agent}.png`), fullPage: true })
    await retro.click()
    const dialog = page.getByTestId('chat-creation-dialog')
    await expect(dialog).toBeVisible()
    await expect(dialog.getByTestId('task')).toHaveValue('task-retro')
    await expect(dialog.getByTestId('chat-zone')).toHaveValue('test/history')
    const source = dialog.getByLabel('复盘记录')
    await expect(source.getByText(id, { exact: true })).toBeVisible()
    await expect(source.getByText(cwd, { exact: true })).toBeVisible()
    await expect(source.getByText(sourceFile, { exact: true })).toBeVisible()
    await expect(source).not.toContainText(fork)
    expect(server.herdrTabs()).toEqual([])
    await dialog.getByTestId('chat-input').fill('仅分析失败原因。')
    await dialog.getByTestId('chat-create-close').click()
    expect(server.herdrTabs()).toEqual([])
    await retro.click()
    await expect(dialog.getByTestId('chat-input')).toHaveValue('')
    await dialog.getByTestId('chat-input').fill('用户确认的要求')
    await dialog.locator('#chat-workspace-target').selectOption('default')
    await expect(dialog.getByTestId('chat-create-submit')).toBeEnabled()
    await page.screenshot({ path: info.outputPath(`retro-${agent}.png`), fullPage: true })
    const creation = page.waitForResponse(r => r.url().endsWith('/api/chats') && r.request().method() === 'POST')
    await dialog.getByTestId('chat-create-submit').click()
    const accepted = await creation
    expect(accepted.request().postDataJSON().retro).toEqual({ chatId: connection.chatId, sessionId: id, agentType: agent })
    await expect(dialog.getByTestId('chat-create-success')).toHaveText('创建成功，初始指示已提交', { timeout: 15_000 })
    const prompts = server.herdrCalls().filter(call => call.kind === 'connect_input').map(call => call.input)
    expect(prompts).toEqual([expect.stringContaining('用户确认的要求')])
    expect(prompts[0]).toContain(id)
    expect(prompts[0]).not.toContain(fork)
    const history = await (await fetch(`${server.baseURL}/api/chats/history`)).json()
    expect(history.sessions).toHaveLength(2)
    const original = history.sessions.find((chat: { chatId: string }) => chat.chatId === connection.chatId)
    expect(original?.records).toHaveLength(2)
    expect(original?.records).toEqual(expect.arrayContaining([
      expect.objectContaining({ sessionId: id, agentType: agent, sessionFile: sourceFile }),
      expect.objectContaining({ sessionId: fork, agentType: agent, sessionFile: forkFile }),
    ]))
    expect(server.herdrTabs()).toHaveLength(1)
    expect((await server.getTasks()).tasks).toEqual(definitions)

    await dialog.getByTestId('chat-create-close').click()
    await retireChat(server, branch)
    server.setHerdrBehavior({ native_session: { source: `herdr:${agent}`, agent, kind: 'path', value: forkFile } })
    const resume = records.getByRole('listitem').filter({ has: page.getByText(fork, { exact: true }) })
    const resumeButton = resume.getByRole('button', { name: 'Resume', exact: true })
    for (const [replacement, code] of [[null, 'native-session-file-missing'], [header(id), 'native-session-mismatch']] as const) {
      if (replacement === null) fs.unlinkSync(forkFile)
      else fs.writeFileSync(forkFile, replacement)
      const rejected = page.waitForResponse(r => r.url().endsWith('/api/chats/resume') && r.request().method() === 'POST')
      await resumeButton.click()
      const reply = await rejected
      expect(reply.request().postDataJSON()).toEqual({ chatId: connection.chatId, sessionId: fork, agentType: agent })
      expect(reply.ok()).toBe(false)
      expect((await reply.json()).code).toBe(code)
      await expect(resume.getByRole('alert')).toBeVisible()
      await expect(selected.getByRole('alert')).toHaveCount(0)
      expect(server.herdrTabs()).toHaveLength(1)

      await resume.getByRole('button', { name: 'Retro', exact: true }).click()
      const rejectedRetro = page.waitForResponse(r => r.url().endsWith('/api/chats') && r.request().method() === 'POST')
      await dialog.locator('#chat-workspace-target').selectOption('default')
      await dialog.getByTestId('chat-create-submit').click()
      const retroReply = await rejectedRetro
      expect(retroReply.request().postDataJSON().retro).toEqual({ chatId: connection.chatId, sessionId: fork, agentType: agent })
      expect(retroReply.ok()).toBe(false)
      expect((await retroReply.json()).code).toBe(code)
      await expect(dialog.getByTestId('chat-request-error')).toBeVisible()
      expect(server.herdrTabs()).toHaveLength(1)
      await dialog.getByTestId('chat-create-close').click()
    }
    fs.writeFileSync(forkFile, header(fork))
    // The selected native session is acquired after the user clicks but before
    // the request reaches the backend. Other ordinary siblings remain independent.
    let reclaimed: ChatConnection | undefined
    await page.route('**/api/chats/resume', async route => {
      reclaimed = await registerChat(server!, fork, { agentType: agent, cwd, sessionName: 'Same conversation title', sessionFile: forkFile })
      await route.continue()
    }, { times: 1 })
    const occupied = page.waitForResponse(r => r.url().endsWith('/api/chats/resume') && r.request().method() === 'POST')
    await resumeButton.click()
    const occupiedReply = await occupied
    expect(occupiedReply.request().postDataJSON()).toEqual({ chatId: connection.chatId, sessionId: fork, agentType: agent })
    expect(occupiedReply.status()).toBe(409)
    expect((await occupiedReply.json()).code).toBe('session-occupied')
    await expect(resume.getByRole('alert')).toHaveText('此会话仍被占用，请结束接入或等待登记释放后再恢复。')
    expect(server.herdrTabs()).toHaveLength(1)
    if (reclaimed === undefined) throw new Error('The controlled sibling never acquired the group')
    await retireChat(server, reclaimed)

    const resumed = page.waitForResponse(r => r.url().endsWith('/api/chats/resume') && r.request().method() === 'POST')
    await resumeButton.click()
    const restored = await resumed
    expect(restored.request().postDataJSON()).toEqual({ chatId: connection.chatId, sessionId: fork, agentType: agent })
    expect((await restored.json()).outcome).toBe('restored')
    await expect(resume.getByRole('status')).toContainText('默认环境')
    const starts = server.herdrCalls().filter(call => call.kind === 'agent_start')
    expect(starts.at(-1)?.args).toEqual(expect.arrayContaining([agent === 'pi' ? '--session' : '--resume', forkFile]))
    expect(server.herdrTabs()).toHaveLength(2)
    await page.screenshot({ path: info.outputPath(`resume-selected-${agent}.png`), fullPage: true })
  })
}

test('Retro leaves missing Task and missing or ambiguous zone unselected', async ({ page }) => {
  server = await startServer({ herdr: {} })
  const root = path.dirname(server.configPath)
  const saved = await post('/api/tasks', { name: 'Other task', agent: 'omp', chatName: 'Other {chat.no}', model: 'default', thinking: 'default', skill: null, prompt: '' })
  await registerChat(server, 'missing-defaults', { agentType: 'pi', cwd: root, sessionName: 'Missing defaults' })
  await page.goto(server.baseURL)
  await page.getByRole('tab', { name: 'chat', exact: true }).click()
  await page.getByRole('button', { name: '查看历史会话' }).click()
  const retro = page.getByRole('row').filter({ hasText: 'Missing defaults' }).getByRole('button', { name: 'Retro', exact: true })
  await retro.click()
  const dialog = page.getByTestId('chat-creation-dialog')
  await expect(dialog.getByTestId('task')).toHaveValue('')
  await expect(dialog.getByTestId('chat-zone')).toHaveValue('')
  await expect(dialog.getByText('missing-defaults', { exact: true })).toBeVisible()
  await expect(dialog.getByTestId('chat-input')).toHaveValue('')
  await expect(dialog.getByTestId('chat-create-submit')).toBeDisabled()
  await dialog.getByTestId('chat-create-close').click()
  await post('/api/zones', { id: 'test/one', path: root })
  await post('/api/zones', { id: 'test/two', path: root })
  await retro.click()
  await expect(dialog.getByText('历史目录未唯一匹配已登记 zone，请选择。')).toBeVisible()
  await expect(dialog.getByTestId('chat-zone')).toHaveValue('')
  await dialog.getByTestId('task').selectOption(saved.tasks[0].id)
  await dialog.getByTestId('chat-zone').selectOption('test/two')
  await expect(dialog.getByTestId('chat-create-submit')).toBeEnabled()
  expect(server.herdrTabs()).toEqual([])
})
