import { expect, test, type Page } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { historyCatalog, historyChat, startServer, writeSuite, type E2EServer } from '../../support/support'

let server: E2EServer | null = null
test.afterEach(async () => { await server?.cleanup(); server = null })

async function post(endpoint: string, body: unknown) {
  const response = await fetch(`${server!.baseURL}${endpoint}`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) })
  expect(response.ok, await response.clone().text()).toBe(true)
  return response.json()
}
async function resumeOnPage(page: Page, name: string) {
  await page.goto(server!.baseURL)
  await page.getByRole('tab', { name: 'chat', exact: true }).click()
  await page.getByRole('button', { name: '查看历史会话' }).click()
  const row = page.getByRole('row').filter({ hasText: name })
  const response = page.waitForResponse(r => r.url().endsWith('/api/chats/resume') && r.request().method() === 'POST')
  await row.getByRole('button', { name: 'Resume', exact: true }).click()
  return { row, response: await response }
}
const preset = (agent: string) => ({ name: 'Same name', chatName: 'Same name', agent, model: 'default', thinking: 'default', prompt: '' })

// Approved public HTTP, delivered page, real disk/process and CLI adapter seams.
// P7/P15: a fixed-only fallback or a guessed source would expose explicit flags.
// This checks submitted discovery policy, NOT real native extension loading.
for (const agent of ['pi', 'omp'] as const) {
  for (const scenario of ['legacy', 'external', 'deleted']) {
    const behavior = scenario === 'deleted' ? 'restores saved launch options' : 'displays native discovery reason'
    test(`${agent} ${scenario} ${behavior} without binding a decoy Task`, async ({ page }) => {
      server = await startServer({ herdr: {} })
      const root = path.dirname(server.configPath)
      fs.writeFileSync(path.join(root, 'herdr', 'workspaces.json'), JSON.stringify([{ workspace_id: 'w-target', label: path.basename(root) }]))
      const id = `${agent}-independent-discovery-001`
      const file = path.join(root, `${id}.jsonl`)
      fs.writeFileSync(file, `${JSON.stringify({ type: 'session', version: 3, id, cwd: root })}\n`)
      const name = `${agent} ${scenario} history`
      const source = (await post('/api/tasks', preset(agent))).tasks[0].id
      server.setHerdrBehavior({ native_session: { agent, source: `herdr:${agent}`, kind: 'path', value: file } })
      const historyFile = path.join(root, 'session-history.json')
      if (scenario === 'legacy') {
        fs.writeFileSync(historyFile, JSON.stringify(historyCatalog([historyChat({ sessionId: id, sessionName: name, agentType: agent, cwd: root, sessionFile: file, firstRecordedAt: 123 })])))
      } else if (scenario === 'external') {
        const data = { sessionName: name, agentType: agent, cwd: root, sessionFile: file }
        const rejected = await fetch(`${server.baseURL}/api/sessions/events`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ sessionId: id, kind: 'register', data: { ...data, sourceTaskId: source } }) })
        expect(rejected.status).toBe(400)
        await post('/api/sessions/events', { sessionId: id, kind: 'register', data: { ...data, forkSources: [{ kind: 'root', sessionId: id }] } })
      } else {
        const zone = (await post('/api/zones', { id: 'test/zone', path: root })).zones[0].id
        const preview = await post('/api/chats/preview', { zone, taskId: source })
        const created = await post('/api/chats', { zone, taskId: source, chatNo: preview.chatNo, input: 'INITIAL ONLY' })
        await expect.poll(async () => (await (await fetch(`${server!.baseURL}/api/chats/${created.id}`)).json()).stage).toBe('succeeded')
        await expect.poll(async () => (await (await fetch(`${server!.baseURL}/api/chats/history`)).json()).total).toBe(1)
        expect((await fetch(`${server.baseURL}/api/tasks/${source}`, { method: 'DELETE' })).status).toBe(200)
        await post('/api/tasks', preset(agent))
      }
      const before = fs.readFileSync(historyFile)
      const nativeBefore = fs.readFileSync(file)
      await server.restart()
      const offset = server.herdrCalls().length
      const { row, response } = await resumeOnPage(page, scenario === 'deleted' ? 'Same name' : name)
      expect(response.status()).toBe(200)
      const result = await response.json()
      expect(result.outcome).toBe('restored')
      const status = row.getByRole('status')
      const connect = path.join(root, 'extensions', `${agent}-connect-bot.ts`)
      const args: string[] = []
      if (scenario === 'deleted') {
        args.push('--no-extensions')
        expect(result.degradations ?? []).toEqual([])
        await expect(status).toHaveText('已恢复会话。')
        if (agent === 'pi') args.push('--extension', 'builtin:mcp', '--extension', 'builtin:tool-search', '--extension', 'builtin:codemode')
        const fixed = [`${agent}-herdr-agent-state`, `${agent}-model-cost`, ...(agent === 'pi' ? ['pi-suite'] : [])]
        for (const id of fixed) args.push('--extension', path.join(root, 'extensions', `${id}.ts`))
      } else {
        expect(result.degradations).toEqual([expect.objectContaining({ element: 'extensions', reason: expect.stringContaining('缺少来源 Task') })])
        await expect(status).toHaveText('未记录会话环境配置，已使用默认环境恢复。')
      }
      const calls = server.herdrCalls().slice(offset)
      expect(calls.find(call => call.kind === 'agent_start')!.args).toEqual([...args, '--extension', connect, agent === 'pi' ? '--session' : '--resume', file])
      expect(calls.some(call => ['agent_prompt', 'agent_input'].includes(String(call.kind)))).toBe(false)
      expect(fs.readFileSync(historyFile)).toEqual(before)
      expect(fs.readFileSync(file)).toEqual(nativeBefore)
      await page.screenshot({ path: test.info().outputPath(`${agent}-${scenario}-native-discovery.png`), fullPage: true })
    })
  }

  // S1 / B1 (P34): corrupt source config is not deletion. The real page
  // must keep the same policy and exact reason after either success or failure.
  for (const mechanism of ['tasks-corrupt', 'tasks-unreadable', 'catalog-parse', 'catalog-unreadable', 'suite-invalid', 'suite-resource']) {
    const missingExtension = mechanism === 'suite-resource'
    const outcome = missingExtension ? 'passes the missing extension to the host' : 'displays native discovery'
    test(`${agent} ${mechanism} ${outcome} and preserves the source`, async ({ page }) => {
      server = await startServer({ herdr: {} })
      const root = path.dirname(server.configPath)
      fs.writeFileSync(path.join(root, 'herdr', 'workspaces.json'), JSON.stringify([{ workspace_id: 'w-target', label: path.basename(root) }]))
      const invalidSuite = mechanism === 'suite-invalid'
      const suite = invalidSuite || missingExtension ? `original-suite-${agent}` : null
      const entry = path.join(root, 'declared-suite-extension.ts')
      const directory = suite && writeSuite(server, { id: suite, name: 'Original Suite', harness: agent, extensions: [entry] })
      if (suite) fs.writeFileSync(entry, 'export default function () {}\n')
      const source = (await post('/api/tasks', { ...preset(agent), suite })).tasks[0].id
      const id = `${agent}-error-independent-001`
      const native = path.join(root, `${id}.jsonl`)
      fs.writeFileSync(native, `${JSON.stringify({ type: 'session', version: 3, id, cwd: root })}\n`)
      const historyFile = path.join(root, 'session-history.json')
      const bytes = JSON.stringify(historyCatalog([historyChat({ sessionId: id, sessionName: 'Source read error', agentType: agent, cwd: root, sessionFile: native, firstRecordedAt: 123 }, { sourceTaskId: source })]))
      fs.writeFileSync(historyFile, bytes)
      const affected = directory ? path.join(directory, 'suite.json') : mechanism.startsWith('tasks') ? server.storageFile : server.metadataFile
      const damaged = '{ independently invalid !!!'
      const authorityBefore = missingExtension ? fs.readFileSync(affected) : null
      const nativeBefore = fs.readFileSync(native)
      if (missingExtension) {
        fs.unlinkSync(entry)
      } else if (mechanism.endsWith('unreadable')) {
        fs.unlinkSync(affected)
        fs.mkdirSync(affected)
        fs.writeFileSync(path.join(affected, 'preserve.txt'), 'Do not repair')
      } else fs.writeFileSync(affected, damaged)
      const requiredCatalogMissing = mechanism.startsWith('catalog')
      server.setHerdrBehavior({ native_session: { agent, source: `herdr:${agent}`, kind: 'path', value: native } })
      const { row, response } = await resumeOnPage(page, 'Source read error')
      if (requiredCatalogMissing) {
        expect(response.status()).toBe(502)
        expect(await response.json()).toMatchObject({ outcome: 'failed', stage: 'settings', code: 'connect-bot-unavailable' })
        await expect(row.getByRole('alert')).toContainText('恢复失败，connect-bot 不可用。')
        expect(server.herdrTabs()).toHaveLength(0)
        expect(server.herdrCalls().some(call => ['tab_create', 'agent_start', 'agent_prompt'].includes(String(call.kind)))).toBe(false)
        expect(fs.readFileSync(historyFile, 'utf8')).toBe(bytes)
        expect(fs.readFileSync(native)).toEqual(nativeBefore)
        expect(fs.readFileSync(mechanism.endsWith('unreadable') ? path.join(affected, 'preserve.txt') : affected, 'utf8')).toBe(mechanism.endsWith('unreadable') ? 'Do not repair' : damaged)
        await page.screenshot({ path: test.info().outputPath(`${agent}-${mechanism}.png`), fullPage: true })
        return
      }
      if (missingExtension) {
        expect(response.status()).toBe(200)
        const restored = await response.json()
        expect(restored.outcome).toBe('restored')
        expect(restored.degradations ?? []).toEqual([])
        await expect(row.getByRole('status')).toHaveText('已恢复会话。')
        expect(server.herdrTabs()).toHaveLength(1)
        expect(server.herdrCalls().filter(call => call.kind === 'agent_start')).toEqual([
          expect.objectContaining({ agent_kind: agent, args: expect.arrayContaining(['--no-skills', entry, native]) }),
        ])
        expect(server.herdrCalls().some(call => ['agent_prompt', 'agent_input'].includes(String(call.kind)))).toBe(false)
        expect(fs.readFileSync(affected)).toEqual(authorityBefore)
        expect(fs.readFileSync(historyFile, 'utf8')).toBe(bytes)
        expect(fs.readFileSync(native)).toEqual(nativeBefore)
        await page.screenshot({ path: test.info().outputPath(`${agent}-${mechanism}.png`), fullPage: true })
        return
      }
      expect(response.status()).toBe(200)
      expect((await response.json()).outcome).toBe('restored')
      await expect(row.getByRole('status')).toHaveText(invalidSuite
        ? '原 Suite 不可用，已使用默认环境恢复。'
        : '无法读取来源 Task，已使用默认环境恢复。')
      expect(server.herdrTabs()).toHaveLength(1)
      expect(server.herdrCalls().filter(call => call.kind === 'agent_start').map(call => call.args)).toEqual([['--extension', path.join(root, 'extensions', `${agent}-connect-bot.ts`), agent === 'pi' ? '--session' : '--resume', native]])
      expect(server.herdrCalls().some(call => ['agent_prompt', 'agent_input'].includes(String(call.kind)))).toBe(false)
      expect(fs.readFileSync(historyFile, 'utf8')).toBe(bytes)
      expect(fs.readFileSync(mechanism.endsWith('unreadable') ? path.join(affected, 'preserve.txt') : affected, 'utf8')).toBe(mechanism.endsWith('unreadable') ? 'Do not repair' : damaged)
      await page.screenshot({ path: test.info().outputPath(`${agent}-${mechanism}.png`), fullPage: true })
    })
  }
}

// P8: names are transient display data keyed by persisted ID, even after rename,
// failed lookup and restart. A read-repair writer changes bytes or mtime.
test('history reads and page ignore Workspace changes without persistent enrichment', async ({ page }) => {
  server = await startServer({ herdr: {} })
  const root = path.dirname(server.configPath)
  const historyFile = path.join(root, 'session-history.json')
  const bytes = JSON.stringify(historyCatalog([historyChat({ sessionId: 'read-only-native-001', sessionName: 'Read only legacy', agentType: 'pi', cwd: root, firstRecordedAt: 123 })]))
  fs.writeFileSync(historyFile, bytes)
  const modified = fs.statSync(historyFile).mtimeMs
  for (const label of ['Original name', 'Renamed name', null]) {
    fs.writeFileSync(path.join(root, 'herdr', 'workspaces.json'), JSON.stringify([{ workspace_id: 'w-stable', label: label ?? 'Unavailable' }, { workspace_id: 'decoy', label: 'Original name' }]))
    server.setHerdrBehavior({ fail_workspace_list: label === null })
    await server.restart()
    for (let i = 0; i < 3; i++) {
      const response = await fetch(`${server.baseURL}/api/chats/history`)
      expect(response.status).toBe(200)
      const row = (await response.json()).sessions[0].records[0]
      expect(row).not.toHaveProperty("originalWorkspaceId")
      expect(row).not.toHaveProperty("originalWorkspaceName")
    }
    await page.goto(server.baseURL)
    await page.getByRole('tab', { name: 'chat', exact: true }).click()
    await page.getByRole('button', { name: '查看历史会话' }).click()
    const entry = page.getByRole('row').filter({ hasText: 'Read only legacy' })
    await expect(entry.locator('[data-label="Workspace"]')).toHaveCount(0)
    await expect(entry).not.toContainText('w-stable')
    expect(fs.readFileSync(historyFile, 'utf8')).toBe(bytes)
    expect(fs.statSync(historyFile).mtimeMs).toBe(modified)
    expect(fs.existsSync(server.storageFile)).toBe(false)
  }
  await page.screenshot({ path: test.info().outputPath('read-only-workspace-name-unavailable.png'), fullPage: true })
})
