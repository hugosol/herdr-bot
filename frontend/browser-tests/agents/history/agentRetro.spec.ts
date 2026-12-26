import { expect, test } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { registerAgent, retireAgent, startServer, type AgentConnection, type E2EServer } from '../../support/support'
import { clickMainTab, selectAgentOption } from '../../support/ui'

let server: E2EServer | null = null
test.afterEach(async () => { await server?.cleanup(); server = null })

async function post(endpoint: string, body: unknown) {
  const response = await fetch(`${server!.baseURL}${endpoint}`, {
    method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body),
  })
  expect(response.ok, await response.clone().text()).toBe(true)
  return response.json()
}

for (const [harness, width] of [['pi', 1280], ['omp', 390]] as const) {
  test(`session-identity-fork-groups: Retro and Resume select one same-name ${harness} record at ${width}px`, async ({ page }, info) => {
    await page.setViewportSize({ width, height: 900 })
    server = await startServer({ herdr: {} })
    const root = path.dirname(server.configPath)
    fs.writeFileSync(server.storageFile, JSON.stringify({ tasks: [{
      id: 'task-retro', name: 'Retro review', taskType: 'normal',
      harness: 'omp', model: 'default', thinking: 'default', skill: null, prompt: '', suite: null,
    }] }))
    await server.restart()
    const docks = await post('/api/docks', { id: 'test/history', path: root })
    const cwd = docks.docks[0].path as string
    const id = `same-native-prefix-original-${harness}`
    const fork = `same-native-prefix-fork-${harness}`
    const sourceFile = path.join(root, `${id}.jsonl`)
    const forkFile = path.join(root, `${fork}.jsonl`)
    const header = (sessionId: string) => `${JSON.stringify({ type: 'session', version: 3, id: sessionId, cwd })}\n`
    fs.writeFileSync(sourceFile, header(id))
    fs.writeFileSync(forkFile, header(fork))
    const connection = await registerAgent(server, id, { harness, cwd, sessionName: 'Same conversation title', sessionFile: sourceFile })
    await retireAgent(server, connection)
    const branch = await registerAgent(server, fork, { harness, cwd, sessionName: 'Same conversation title', sessionFile: forkFile,
      forkSources: [{ kind: 'fork', sessionId: fork, parentSessionId: id }] })
    expect(branch.agentId).toBe(connection.agentId)
    const definitions = (await server.getTasks()).tasks
    await page.goto(server.baseURL)
    await clickMainTab(page, 'agent')
    await page.getByRole('button', { name: '查看 Agent 历史' }).click()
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
    await page.screenshot({ path: info.outputPath(`retro-history-${harness}.png`), fullPage: true })
    await retro.click()
    const dialog = page.getByTestId('agent-launch-dialog')
    await expect(dialog).toBeVisible()
    await expect(dialog.getByTestId('task')).toHaveJSProperty('value', 'task-retro')
    await expect(dialog.getByTestId('agent-dock')).toHaveJSProperty('value', 'test/history')
    const source = dialog.getByLabel('复盘记录')
    await expect(source.getByText(id, { exact: true })).toBeVisible()
    await expect(source.getByText(cwd, { exact: true })).toBeVisible()
    await expect(source.getByText(sourceFile, { exact: true })).toBeVisible()
    await expect(source).not.toContainText(fork)
    expect(server.herdrTabs()).toEqual([])
    await dialog.getByTestId('agent-input').fill('仅分析失败原因。')
    await dialog.getByTestId('agent-launch-close').click()
    expect(server.herdrTabs()).toEqual([])
    await retro.click()
    await expect(dialog.getByTestId('agent-input')).toHaveValue('')
    await dialog.getByTestId('agent-input').fill('用户确认的要求')
    await expect(dialog.getByTestId('agent-launch-submit')).toBeEnabled()
    await page.screenshot({ path: info.outputPath(`retro-${harness}.png`), fullPage: true })
    const launch = page.waitForResponse(r => r.url().endsWith('/api/agents') && r.request().method() === 'POST')
    await dialog.getByTestId('agent-launch-submit').click()
    const accepted = await launch
    expect(accepted.request().postDataJSON().retro).toEqual({ agentId: connection.agentId, sessionId: id, harness })
    await expect(dialog.getByTestId('agent-launch-success')).toHaveText('发起成功，初始指示已提交', { timeout: 15_000 })
    const prompts = server.herdrCalls().filter(call => call.kind === 'connect_input').map(call => call.input)
    expect(prompts).toEqual([expect.stringContaining('用户确认的要求')])
    expect(prompts[0]).toContain(id)
    expect(prompts[0]).not.toContain(fork)
    const history = await (await fetch(`${server.baseURL}/api/agents/history`)).json()
    expect(history.sessions).toHaveLength(2)
    const original = history.sessions.find((agent: { agentId: string }) => agent.agentId === connection.agentId)
    expect(original?.records).toHaveLength(2)
    expect(original?.records).toEqual(expect.arrayContaining([
      expect.objectContaining({ sessionId: id, harness, sessionFile: sourceFile }),
      expect.objectContaining({ sessionId: fork, harness, sessionFile: forkFile }),
    ]))
    expect(server.herdrTabs()).toHaveLength(1)
    expect((await server.getTasks()).tasks).toEqual(definitions)

    await dialog.getByTestId('agent-launch-close').click()
    await retireAgent(server, branch)
    server.setHerdrBehavior({ native_session: { source: `herdr:${harness}`, agent: harness, kind: 'path', value: forkFile } })
    const resume = records.getByRole('listitem').filter({ has: page.getByText(fork, { exact: true }) })
    const resumeButton = resume.getByRole('button', { name: 'Resume', exact: true })
    for (const [replacement, code] of [[null, 'native-session-file-missing'], [header(id), 'native-session-mismatch']] as const) {
      if (replacement === null) fs.unlinkSync(forkFile)
      else fs.writeFileSync(forkFile, replacement)
      const rejected = page.waitForResponse(r => r.url().endsWith('/api/agents/resume') && r.request().method() === 'POST')
      await resumeButton.click()
      const reply = await rejected
      expect(reply.request().postDataJSON()).toEqual({ agentId: connection.agentId, sessionId: fork, harness })
      expect(reply.ok()).toBe(false)
      expect((await reply.json()).code).toBe(code)
      await expect(resume.getByRole('alert')).toBeVisible()
      await expect(selected.getByRole('alert')).toHaveCount(0)
      expect(server.herdrTabs()).toHaveLength(1)

      await resume.getByRole('button', { name: 'Retro', exact: true }).click()
      const rejectedRetro = page.waitForResponse(r => r.url().endsWith('/api/agents') && r.request().method() === 'POST')
      await dialog.getByTestId('agent-launch-submit').click()
      const retroReply = await rejectedRetro
      expect(retroReply.request().postDataJSON().retro).toEqual({ agentId: connection.agentId, sessionId: fork, harness })
      expect(retroReply.ok()).toBe(false)
      expect((await retroReply.json()).code).toBe(code)
      await expect(dialog.getByTestId('agent-request-error')).toBeVisible()
      expect(server.herdrTabs()).toHaveLength(1)
      await dialog.getByTestId('agent-launch-close').click()
    }
    fs.writeFileSync(forkFile, header(fork))
    // The selected native session is acquired after the user clicks but before
    // the request reaches the backend. Other ordinary siblings remain independent.
    let reclaimed: AgentConnection | undefined
    await page.route('**/api/agents/resume', async route => {
      reclaimed = await registerAgent(server!, fork, { harness, cwd, sessionName: 'Same conversation title', sessionFile: forkFile })
      await route.continue()
    }, { times: 1 })
    const occupied = page.waitForResponse(r => r.url().endsWith('/api/agents/resume') && r.request().method() === 'POST')
    await resumeButton.click()
    const occupiedReply = await occupied
    expect(occupiedReply.request().postDataJSON()).toEqual({ agentId: connection.agentId, sessionId: fork, harness })
    expect(occupiedReply.status()).toBe(409)
    expect((await occupiedReply.json()).code).toBe('session-occupied')
    await expect(resume.getByRole('alert')).toHaveText('此会话仍被占用，请结束接入或等待登记释放后再恢复。')
    expect(server.herdrTabs()).toHaveLength(1)
    if (reclaimed === undefined) throw new Error('The controlled sibling never acquired the group')
    await retireAgent(server, reclaimed)

    const resumed = page.waitForResponse(r => r.url().endsWith('/api/agents/resume') && r.request().method() === 'POST')
    await resumeButton.click()
    const restored = await resumed
    expect(restored.request().postDataJSON()).toEqual({ agentId: connection.agentId, sessionId: fork, harness })
    expect((await restored.json()).outcome).toBe('restored')
    await expect(resume.getByRole('status')).toContainText('默认环境')
    const starts = server.herdrCalls().filter(call => call.kind === 'agent_start')
    expect(starts.at(-1)?.args).toEqual(expect.arrayContaining([harness === 'pi' ? '--session' : '--resume', forkFile]))
    expect(server.herdrTabs()).toHaveLength(2)
    await page.screenshot({ path: info.outputPath(`resume-selected-${harness}.png`), fullPage: true })
  })
}

test('Retro leaves missing defaults unselected and matches a newly registered Dock by directory', async ({ page }) => {
  server = await startServer({ herdr: {} })
  const root = path.dirname(server.configPath)
  const other = path.join(root, 'other')
  fs.mkdirSync(other)
  await post('/api/docks', { id: 'test/other', path: other })
  const saved = await post('/api/tasks', { name: 'Other task', harness: 'omp', model: 'default', thinking: 'default', skill: null, prompt: '' })
  await registerAgent(server, 'missing-defaults', { harness: 'pi', cwd: root, sessionName: 'Missing defaults' })
  await page.goto(server.baseURL)
  await page.getByRole('tab', { name: 'agent', exact: true }).click()
  await page.getByRole('button', { name: '查看 Agent 历史' }).click()
  const retro = page.getByRole('row').filter({ hasText: 'Missing defaults' }).getByRole('button', { name: 'Retro', exact: true })
  await retro.click()
  const dialog = page.getByTestId('agent-launch-dialog')
  await expect(dialog.getByTestId('task')).toHaveJSProperty('value', '')
  await expect(dialog.getByTestId('agent-dock')).toHaveJSProperty('value', '')
  await expect(dialog.getByText('missing-defaults', { exact: true })).toBeVisible()
  await expect(dialog.getByTestId('agent-input')).toHaveValue('')
  await expect(dialog.getByTestId('agent-launch-submit')).toBeDisabled()
  await expect(dialog.getByText('历史目录未唯一匹配已登记 Dock，请选择。')).toBeVisible()
  await selectAgentOption(dialog.getByTestId('task'), saved.tasks[0].id)
  await selectAgentOption(dialog.getByTestId('agent-dock'), 'test/other')
  await expect(dialog.getByTestId('agent-launch-submit')).toBeEnabled()
  await dialog.getByTestId('agent-launch-close').click()
  await post('/api/docks', { id: 'test/history', path: root })
  await retro.click()
  await expect(dialog.getByTestId('agent-dock')).toHaveJSProperty('value', 'test/history')
  await expect(dialog.getByTestId('task')).toHaveJSProperty('value', '')
  await expect(dialog.getByTestId('agent-launch-submit')).toBeDisabled()
  expect(server.herdrTabs()).toEqual([])
})
