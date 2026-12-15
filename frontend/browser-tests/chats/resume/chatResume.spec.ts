import { expect, test } from '@playwright/test'
import fs from 'node:fs'
import { execFileSync } from 'node:child_process'
import { currentSnapshot } from '../history/zoneHistoryLaunch'
import path from 'node:path'
import { historyCatalog, historyChat, registerChat, retireChat, startServer, type E2EServer } from '../../support/support'

// S1/P20/P24: real page receives backend failures, not client-side fabricated
// success. Each external fault remains on the production adapter path.
test('AH31 delivered mobile page reports the selected record mismatch without trying another record', async ({ page }) => {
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

// AH20 P15 (S1/S2/S5/S6): a real SDK host journals every request and starts
// one short-lived probe. Recreating the original directory is the positive control.
for (const configured of [false, true]) {
  test(`AH20 rejects Resume before launch when the default is ${configured ? 'gone' : 'unset'}`, async ({ page }) => {
    server = await startServer({ herdr: {} })
    const root = path.dirname(server.configPath)
    const cwd = path.join(root, 'removed checkout')
    const fallback = path.join(root, 'removed default')
    const host = path.join(root, 'observer.ts')
    const requests = path.join(root, 'requests.jsonl')
    const processes = path.join(root, 'processes.jsonl')
    fs.writeFileSync(host, `
      import { appendFileSync } from 'node:fs'
      import { execFileSync } from 'node:child_process'
      export default { launch({ cwd }: { cwd: string }) {
        appendFileSync(${JSON.stringify(requests)}, JSON.stringify(cwd) + '\\n')
        execFileSync(process.execPath, ['-e', 'require("node:fs").appendFileSync(process.argv[1],JSON.stringify(process.cwd()))', ${JSON.stringify(processes)}], { cwd, windowsHide: true })
        return { effect: 'unknown' }
      } }
    `)
    const settings = [`core.node = '${process.execPath}'`, "core.agent_host.active = 'observer'",
      `core.agent_host.implementations.observer.entry = '${host}'`]
    if (configured) settings.push(`sessions.default_resume_directory = '${fallback}'`)
    fs.writeFileSync(server.localConfigPath, [...settings, fs.readFileSync(server.localConfigPath, 'utf8')].join('\n'))
    const record = historyChat({ sessionId: 'no-directory', agentType: 'pi', cwd, sessionName: 'Lost checkout', firstRecordedAt: 1 })
    fs.writeFileSync(path.join(root, 'session-history.json'), JSON.stringify(historyCatalog([record])))
    await server.restart()
    await page.goto(server.baseURL)
    await page.getByRole('tab', { name: 'chat', exact: true }).click()
    await page.getByRole('button', { name: '查看历史会话' }).click()
    const row = page.getByRole('listitem').filter({ hasText: 'Lost checkout' })
    const resume = async () => {
      const reply = page.waitForResponse(r => r.url().endsWith('/api/chats/resume'))
      await row.getByRole('button', { name: 'Resume', exact: true }).click()
      return (await reply).json()
    }
    expect(await resume()).toMatchObject({ outcome: 'failed', stage: 'cwd', agentStartOutcome: 'not_started' })
    await expect(row.getByRole('alert')).toContainText(configured ? '全局缺省恢复目录不可用' : '未配置全局缺省恢复目录')
    await expect(page.getByRole('dialog')).toHaveCount(0)
    const snapshot = await page.evaluate(() => new Promise<unknown>((resolve, reject) => {
      const feed = new EventSource('/api/sessions/events')
      feed.addEventListener('snapshot', event => { feed.close(); resolve(JSON.parse(event.data)) })
      feed.onerror = () => { feed.close(); reject(new Error('missing session snapshot')) }
    }))
    expect(snapshot).toMatchObject({ sessions: [] })
    expect(fs.existsSync(requests)).toBe(false)
    expect(fs.existsSync(processes)).toBe(false)
    expect(server.herdrCalls()).toEqual([])
    const available = configured ? fallback : cwd
    fs.mkdirSync(available)
    await resume()
    expect(fs.readFileSync(requests, 'utf8').trim()).toBe(JSON.stringify(available))
    expect(JSON.parse(fs.readFileSync(processes, 'utf8'))).toBe(available)
  })
}

// S1/S2: distinguish all five choices on the delivered page. The real
// installed process and the second Resume after restoration are checked at S6.
for (const [agent, tier, reason] of [
  ['pi', 'original', null],
  ['pi', 'header', '原生会话文件头目录'],
  ['pi', 'main', '主工作树'],
  ['pi', 'zone', '原 zone 当前绑定目录'],
  ['pi', 'global', '全局缺省恢复目录'],
  ['omp', 'global', '全局缺省恢复目录'],
] as const) {
  test(`AH20 AH31 ${agent} ${tier} Resume reports the selected directory without rewriting history`, async ({ page }) => {
    server = await startServer({ herdr: { workspaces: [
      { workspace_id: 'w-original', label: 'Original workspace' },
      { workspace_id: 'w-default', label: 'bot-playground' },
      { workspace_id: 'w-focused', label: 'Focused decoy', focused: true },
    ] } })
    const root = path.dirname(server.configPath)
    const dirs = { original: path.join(root, 'historical checkout'), header: path.join(root, 'native cwd'),
      main: path.join(root, 'main'), zone: path.join(root, 'rebound'), global: path.join(root, 'global resume directory') }
    const actual = dirs[tier]
    fs.mkdirSync(dirs.global)
    if (tier !== 'global') fs.mkdirSync(dirs.zone)
    if (tier === 'original' || tier === 'header') fs.mkdirSync(dirs.header)
    if (tier === 'original') fs.mkdirSync(dirs.original)
    if (tier === 'main') {
      const git = (...args: string[]) => execFileSync('git', args, { cwd: dirs.main, windowsHide: true })
      fs.mkdirSync(dirs.main)
      git('init', '--quiet')
      git('-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid', '-c', 'commit.gpgSign=false', 'commit', '--allow-empty', '-m', 'fixture')
      git('worktree', 'add', '--detach', dirs.original)
      fs.rmSync(dirs.original, { recursive: true })
    }
    fs.writeFileSync(path.join(root, 'zones.json'), JSON.stringify({ zones: [
      { id: 'repo', path: dirs.main }, { id: 'original-zone', path: dirs.zone },
    ] }))
    fs.writeFileSync(server.localConfigPath, `sessions.default_resume_directory = '${dirs.global}'\n` + fs.readFileSync(server.localConfigPath, 'utf8'))
    const native = path.join(root, 'preserved native conversation.jsonl')
    const id = `${agent}-deleted-cwd-exact-native`
    const nativeBytes = `${JSON.stringify({ type: 'session', version: 3, id, cwd: dirs.header })}\n`
    fs.writeFileSync(native, nativeBytes)
    const historyFile = path.join(root, 'session-history.json')
    const record = historyChat({ sessionId: id, sessionName: 'Deleted cwd history', agentType: agent, cwd: dirs.original,
      sessionFile: native, firstRecordedAt: 123 }, { memo: 'Keep exact bytes' })
    const launchOptions = { agent, taskType: 'normal', role: 'standalone', zoneId: 'original-zone',
      trigger: { model: 'default', thinking: 'default', prompt: 'never replay' }, providerModel: null, suite: null }
    const bytes = `  ${JSON.stringify(historyCatalog([{ ...record, launchOptions }]))}\n`
    fs.writeFileSync(historyFile, bytes)
    await server.restart()
    server.setHerdrBehavior({ default_cwd: root, native_session: { agent, source: `herdr:${agent}`, kind: 'path', value: native } })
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
    expect((await currentSnapshot(server)).sessions).toMatchObject([{ chatId: record.chatId, sessionId: id, agentType: agent, online: true }])
    if (reason) await expect(row.getByRole('status')).toContainText(`原工作目录不可用，已在${reason} \`${result.actualCwd}\` 恢复。`)
    else await expect(row.getByRole('status')).not.toContainText('原工作目录不可用')
    await expect(row.getByRole('status')).toContainText('默认 Workspace')
    const calls = server.herdrCalls()
    const tab = calls.find(c => c.kind === 'tab_create')!
    expect(tab.workspace).toBe('w-default')
    expect(tab.argv).toContain('--cwd')
    expect(tab.argv).toContain(actual)
    const args = calls.find(c => c.kind === 'agent_start')!.args as string[]
    expect(args.slice(-2)).toEqual([agent === 'pi' ? '--session' : '--resume', native])
    expect(args).toContain(path.join(root, 'extensions', `${agent}-connect-bot.ts`))
    expect(calls.some(c => c.kind === 'agent_prompt')).toBe(false)
    expect(fs.readFileSync(historyFile, 'utf8')).toBe(bytes)
    expect(fs.readFileSync(native, 'utf8')).toBe(nativeBytes)
    await page.screenshot({ path: test.info().outputPath(`${agent}-deleted-cwd-degradation.png`), fullPage: true })
  })
}
