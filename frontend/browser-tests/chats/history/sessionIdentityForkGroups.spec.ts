import { expect, test } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { registerChat, retireChat, startServer, type E2EServer } from '../../support/support'

let server: E2EServer | null = null
test.afterEach(async () => { await server?.cleanup(); server = null })

test('session-identity-fork-groups: P12 P13 P14 P47 groups, separate ungrouped rows and shared memo after reload', async ({ page }, info) => {
  const host = server = await startServer({ herdr: {} })
  const root = path.dirname(host.configPath)
  const registration = (sessionId: string, sessionName: string) => {
    const cwd = path.join(root, sessionId)
    const sessionFile = path.join(cwd, 'session.jsonl')
    fs.mkdirSync(cwd)
    fs.writeFileSync(sessionFile, JSON.stringify({ type: 'session', id: sessionId, cwd }) + '\n')
    return { agentType: 'omp', cwd, sessionName, sessionFile }
  }
  const main = registration('memo-main', 'Main branch')
  const first = await registerChat(host, 'memo-main', main)
  await retireChat(host, first)
  const fork = registration('memo-fork', 'Edited branch')
  const branch = await registerChat(host, 'memo-fork', {
    ...fork, forkSources: [{ kind: 'fork', sessionId: 'memo-fork', parentSessionId: 'memo-main' }],
  })
  expect(branch.chatId).toBe(first.chatId)
  const other = await registerChat(host, 'other-root', registration('other-root', 'Other group'))
  for (const sessionId of ['unresolved-one', 'unresolved-two']) {
    const reply = await fetch(`${host.baseURL}/api/sessions/events`, {
      method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({
        kind: 'register', sessionId, data: { ...registration(sessionId, sessionId), forkSources: [{ kind: 'unknown', sessionId }] },
      }),
    })
    expect(reply.status).toBe(409)
    expect((await reply.json()).code).toBe('session-ungrouped')
  }

  const tokens = [first.token, branch.token, other.token]
  const containsCredential = (text: string) => tokens.some(token => text.includes(token))
  const browserDiagnostics: string[] = []
  page.on('console', message => browserDiagnostics.push(message.text()))
  page.on('pageerror', error => browserDiagnostics.push(error.message))
  const read = async () => {
    const reply = await page.request.get(`${host.baseURL}/api/chats/history`)
    expect(reply.ok()).toBe(true)
    const text = await reply.text()
    expect(containsCredential(text), 'history response exposes a registration credential').toBe(false)
    return JSON.parse(text).sessions
  }
  const before = await read()
  const group = before.find((entry: { chatId?: string }) => entry.chatId === first.chatId)
  expect(group.records.map((record: { sessionId: string }) => record.sessionId).sort()).toEqual(['memo-fork', 'memo-main'])
  expect(before.filter((entry: { chatId?: string }) => entry.chatId === undefined).map((entry: { records: { sessionId: string }[] }) => entry.records.map(record => record.sessionId))).toEqual(expect.arrayContaining([['unresolved-one'], ['unresolved-two']]))

  await page.goto(host.baseURL)
  await page.getByRole('button', { name: '查看历史会话' }).click()
  const table = page.getByRole('table', { name: '历史会话目录' })
  const row = table.getByRole('row').filter({ has: page.getByRole('cell', { name: 'Main branch', exact: true }) })
  await expect(table.getByRole('row')).toHaveCount(5)
  for (const record of [main, fork]) {
    const item = row.getByRole('listitem').filter({ hasText: record.sessionName })
    await expect(item.getByText(record.cwd, { exact: true })).toBeVisible()
    await expect(item.getByText(record.sessionFile, { exact: true })).toBeVisible()
  }
  for (const name of ['unresolved-one', 'unresolved-two']) {
    const standalone = table.getByRole('row').filter({ has: page.getByText(name, { exact: true }) })
    await expect(standalone.getByRole('listitem')).toHaveCount(1)
    await expect(standalone.getByRole('cell', { name: '未分组', exact: true })).toBeVisible()
    await expect(standalone.getByRole('button', { name: '新增备忘' })).toHaveCount(0)
  }

  await row.getByRole('button', { name: '新增备忘' }).click()
  const memo = 'Shared for both branches\n第二行'
  await row.getByRole('textbox').fill(memo)
  await row.getByRole('button', { name: '保存', exact: true }).click()
  await expect(row.locator('.history-memo__text')).toHaveText(memo)
  const after = await read()
  expect(after.find((entry: { chatId?: string }) => entry.chatId === first.chatId)).toEqual({ ...group, memo })
  expect(after.filter((entry: { chatId?: string }) => entry.chatId !== first.chatId)).toEqual(before.filter((entry: { chatId?: string }) => entry.chatId !== first.chatId))
  await page.reload()
  await page.getByRole('button', { name: '查看历史会话' }).click()
  await expect(row.locator('.history-memo__text')).toHaveText(memo)
  await expect(row.getByRole('listitem')).toHaveCount(2)
  expect(containsCredential(await page.content()), 'history page exposes a registration credential').toBe(false)
  expect(containsCredential(browserDiagnostics.join('\n') + host.diagnostics()), 'diagnostics expose a registration credential').toBe(false)
  await page.screenshot({ path: info.outputPath('grouped-history-memo-reloaded.png'), fullPage: true })
})
