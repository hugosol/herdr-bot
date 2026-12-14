import { expect, test } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { historyCatalog, historyChat, registerChat, retireChat, startServer, type E2EServer } from '../../support/support'

// S1/P20/P24: real page receives backend failures, not client-side fabricated
// success. Each external fault remains on the production adapter path.
test('delivered mobile page reports the selected record mismatch without trying another record', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 })
  server = await startServer({ herdr: {} })
  const cwd = server.cwd
  const native = path.join(cwd, 'changed.jsonl')
  fs.writeFileSync(native, `${JSON.stringify({ type: 'session', id: 'other-native', cwd })}\n`)
  const record = historyChat({ sessionId: 'native-browser', cwd, agentType: 'pi', sessionName: 'Failure Chat', firstRecordedAt: 1, sessionFile: native })
  const later = { sessionId: 'later-native', cwd, agentType: 'pi' as const, sessionName: 'Another record', firstRecordedAt: 2 }
  fs.writeFileSync(path.join(path.dirname(server.configPath), 'session-history.json'), JSON.stringify(historyCatalog([record, historyChat(later, { chatId: record.chatId })])))
  await page.goto(server.baseURL)
  await page.getByRole('tab', { name: 'chat', exact: true }).click()
  await page.getByRole('button', { name: '查看历史会话' }).click()
  const selected = page.getByRole('listitem').filter({ hasText: 'Failure Chat' })
  const response = page.waitForResponse(r => r.url().endsWith('/api/chats/resume') && r.request().method() === 'POST')
  await selected.getByRole('button', { name: 'Resume', exact: true }).click()
  const result = await response
  expect(result.request().postDataJSON()).toEqual({ chatId: record.chatId, sessionId: 'native-browser', agentType: 'pi' })
  expect((await result.json()).code).toBe('native-session-mismatch')
  await expect(selected.getByRole('alert')).toHaveText('恢复失败，记录的文件属于另一个会话。')
  await expect(page.getByRole('listitem').filter({ hasText: 'Another record' }).getByRole('alert')).toHaveCount(0)
  expect(server.herdrCalls().some(call => ['tab_create', 'agent_start', 'agent_prompt'].includes(String(call.kind)))).toBe(false)
  expect(server.herdrTabs()).toEqual([])
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
  await page.screenshot({ path: test.info().outputPath('resume-mobile-failure.png'), fullPage: true })
})

let server: E2EServer | null = null
test.afterEach(async () => { await server?.cleanup(); server = null })
test('retired Chat permits Resume after restart while unsupported records remain visible but disabled', async ({ page }) => {
  server = await startServer({ herdr: {} })
  const cwd = server.cwd
  const connection = await registerChat(server, 'native-browser', { cwd, agentType: 'pi', sessionName: 'Connected Chat' })
  await retireChat(server, connection)
  const historyFile = path.join(path.dirname(server.configPath), 'session-history.json')
  const saved = JSON.parse(fs.readFileSync(historyFile, 'utf8'))
  const unsupported = historyCatalog([historyChat({ sessionId: 'legacy-native', sessionName: 'Legacy Chat', agentType: 'unknown', cwd, firstRecordedAt: 1 })])
  saved.chats.push(...unsupported.chats)
  saved.sessions.push(...unsupported.sessions)
  fs.writeFileSync(historyFile, JSON.stringify(saved))
  await server.restart()
  server.setHerdrBehavior({ native_session: { agent: 'pi', source: 'herdr:pi', kind: 'id', value: 'native-browser' } })
  const missing = await fetch(`${server.baseURL}/api/chats/resume`, {
    method: 'POST', headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ chatId: connection.chatId, sessionId: 'different-record', agentType: 'pi' }),
  })
  expect(missing.status).toBe(404)
  expect((await missing.json()).code).toBe('unknown-chat')
  await page.goto(server.baseURL)
  await page.getByRole('tab', { name: 'chat', exact: true }).click()
  await page.getByRole('button', { name: '查看历史会话' }).click()
  const history = page.getByRole('region', { name: '历史会话' })
  const row = history.getByRole('row').filter({ hasText: 'Connected Chat' })
  await row.getByRole('button', { name: 'Resume', exact: true }).click()
  await expect(row.getByRole('status')).toContainText('默认环境')
  expect(server.herdrCalls().some(call => call.kind === 'agent_list')).toBe(false)
  expect(server.herdrTabs()).toHaveLength(1)
  const legacy = history.getByRole('row').filter({ hasText: 'Legacy Chat' })
  await expect(legacy.getByRole('button', { name: 'Resume', exact: true })).toBeDisabled()
  await expect(legacy.getByRole('button', { name: 'Retro', exact: true })).toBeDisabled()
  await expect(legacy).toContainText('未记录受支持的 agent 类型')
  await page.screenshot({ path: test.info().outputPath('resume-multiple-and-unknown.png'), fullPage: true })
})

for (const agent of ['omp', 'pi'] as const) {
  test(`${agent} deleted cwd renders default-workspace degradation and actual directory without rewriting history`, async ({ page }) => {
    server = await startServer({ herdr: { workspaces: [
      { workspace_id: 'w-original', label: 'Original workspace' },
      { workspace_id: 'w-default', label: 'bot-playground' },
      { workspace_id: 'w-focused', label: 'Focused decoy', focused: true },
    ] } })
    const root = path.dirname(server.configPath)
    const deleted = path.join(root, 'deleted historical checkout')
    fs.mkdirSync(deleted)
    fs.rmdirSync(deleted)
    const actual = path.join(root, 'Herdr default actual directory')
    fs.mkdirSync(actual)
    const native = path.join(root, 'preserved native conversation.jsonl')
    const id = `${agent}-deleted-cwd-exact-native`
    const nativeBytes = `${JSON.stringify({ type: 'session', version: 3, id, cwd: deleted })}\n`
    fs.writeFileSync(native, nativeBytes)
    const historyFile = path.join(root, 'session-history.json')
    const bytes = `  ${JSON.stringify(historyCatalog([historyChat({ sessionId: id, sessionName: 'Deleted cwd history', agentType: agent, cwd: deleted, sessionFile: native, firstRecordedAt: 123 }, { originalWorkspaceId: 'w-original', memo: 'Keep exact bytes' })]))}\n`
    fs.writeFileSync(historyFile, bytes)
    await server.restart()
    server.setHerdrBehavior({ default_cwd: actual, native_session: { agent, source: `herdr:${agent}`, kind: 'path', value: native } })
    await page.goto(server.baseURL)
    await page.getByRole('tab', { name: 'chat', exact: true }).click()
    await page.getByRole('button', { name: '查看历史会话' }).click()
    const row = page.getByRole('row').filter({ hasText: 'Deleted cwd history' })
    const response = page.waitForResponse(r => r.url().endsWith('/api/chats/resume') && r.request().method() === 'POST')
    await row.getByRole('button', { name: 'Resume', exact: true }).click()
    const reply = await response
    expect(reply.status()).toBe(200)
    const result = await reply.json()
    expect(result.outcome).toBe('restored')
    expect(path.resolve(result.actualCwd).toLowerCase()).toBe(path.resolve(actual).toLowerCase())
    await expect(row.getByRole('status')).toContainText(`原工作目录不可用，已在 \`${result.actualCwd}\` 恢复。`)
    await expect(row.getByRole('status')).not.toContainText('默认 Workspace')
    const calls = server.herdrCalls()
    const tab = calls.find(c => c.kind === 'tab_create')!
    expect(tab.workspace).toBe('w-default')
    expect(tab.argv).not.toContain('--cwd')
    const args = calls.find(c => c.kind === 'agent_start')!.args as string[]
    expect(args.slice(-2)).toEqual([agent === 'pi' ? '--session' : '--resume', native])
    expect(args).toContain(path.join(root, 'extensions', `${agent}-connect-bot.ts`))
    expect(calls.some(c => c.kind === 'agent_prompt')).toBe(false)
    expect(fs.readFileSync(historyFile, 'utf8')).toBe(bytes)
    expect(fs.readFileSync(native, 'utf8')).toBe(nativeBytes)
    await page.screenshot({ path: test.info().outputPath(`${agent}-deleted-cwd-degradation.png`), fullPage: true })
  })
}
