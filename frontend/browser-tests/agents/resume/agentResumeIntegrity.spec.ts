import fs from 'node:fs'
import path from 'node:path'
import { expect, test, type Page, type TestInfo, type Locator } from '@playwright/test'
import { fixtureAgentId, startServer, type E2EServer } from '../../support/support'
import { historyAgent, historySnapshot, seedHistory } from '../../support/history'

let server: E2EServer | null = null
test.afterEach(async () => { await server?.cleanup(); server = null })
type Policy = 'filtered' | 'discovery'
type Scenario = {
  harness: 'omp' | 'pi'; policy: Policy; root: string; cwd: string; fixed: string; connect: string
  optional: string; id: string; agentId: string; native: string; name: string
  identity: { native_session: { agent: string; source: string; kind: string; value: string }; native_cwd: string }
}

async function post(endpoint: string, body: unknown) {
  return fetch(`${server!.baseURL}${endpoint}`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) })
}
async function accepted(endpoint: string, body: unknown) {
  const response = await post(endpoint, body)
  expect(response.ok, await response.clone().text()).toBe(true)
  return response.json()
}

// Approved seams: S1 delivered page, S2 real HTTP/files/restart, S3 production
// CLI adapter with only external Herdr controlled. Never execute a fixture .ts.
async function prepare(harness: 'omp' | 'pi', policy: Policy): Promise<Scenario> {
  server = await startServer({ herdr: { workspaces: [{ workspace_id: 'w-target', label: 'isolated integrity cwd' }] } })
  const root = path.dirname(server.configPath)
  const cwd = path.join(root, 'isolated integrity cwd')
  fs.mkdirSync(cwd)
  const fixed = path.join(cwd, 'identity-fixed.ts')
  const optional = path.join(cwd, 'optional.ts')
  fs.writeFileSync(fixed, "throw new Error('do not import fixture')\n")
  fs.writeFileSync(optional, "throw new Error('do not import fixture')\n")
  const connect = path.join(root, 'extensions', `${harness}-connect-argo.ts`)
  fs.writeFileSync(server.metadataFile, `skills = []\n[[harnesses]]\nid = '${harness}'\nlabel = '${harness}'\n[[models]]\nid = 'default'\nlabel = 'Default'\n[[extensions]]\nid = 'identity-fixed'\nlabel = 'Identity fixed'\nharness = '${harness}'\nkind = 'fixed'\nentrypoint = '${fixed}'\n[[extensions]]\nid = 'optional'\nlabel = 'Secondary fixed marker'\nharness = '${harness}'\nkind = 'fixed'\nentrypoint = '${optional}'\n[[extensions]]\nid = '${harness}-connect-argo'\nlabel = 'connect-argo'\nharness = '${harness}'\nkind = 'fixed'\nentrypoint = '${connect}'\n`)
  const id = `${harness}-integrity-history`
  const native = path.join(cwd, 'original.jsonl')
  fs.writeFileSync(native, `${JSON.stringify({ type: 'session', version: 3, id, cwd })}\n`)
  const identity = { native_session: { agent: harness, source: `herdr:${harness}`, kind: 'id', value: id }, native_cwd: cwd }
  const name = `Integrity ${harness}`
  if (policy === 'filtered') {
    server.setHerdrBehavior({ native_session: { agent: harness, source: `herdr:${harness}`, kind: 'path', value: native } })
    await accepted('/api/docks', { id: 'test/dock', path: cwd })
    const saved = await accepted('/api/tasks', { name, harness, model: 'default', thinking: 'default', prompt: 'INITIAL ONLY' })
    const taskId = saved.tasks[0].id
    const preview = await accepted('/api/agents/preview', { dock: 'test/dock', taskId: taskId })
    const job = await accepted('/api/agents', { dock: 'test/dock', taskId: taskId, agentNo: preview.agentNo, input: 'SEED ONLY' })
    await expect.poll(async () => (await (await fetch(`${server!.baseURL}/api/agents/${job.launchId}`)).json()).stage).toBe('succeeded')
    await expect.poll(async () => (await (await fetch(`${server!.baseURL}/api/agents/history`)).json()).total).toBe(1)
    fs.unlinkSync(optional)
  } else {
    // Independently seeded history; no source is invented by reads.
    seedHistory(server, [historyAgent({ sessionId: id, sessionName: name, harness, cwd, sessionFile: native, firstRecordedAt: 123 })])
  }
  await server.restart()
  server.setHerdrBehavior(identity)
  const agentId = policy === 'filtered' ? fixtureAgentId(server, id) : `agent-${id}`
  return { harness, policy, root, cwd, fixed, connect, optional, id, agentId, native, identity, name }
}
async function openHistory(page: Page, scenario: Scenario) {
  await page.goto(server!.baseURL)
  await page.getByRole('tab', { name: 'agent', exact: true }).click()
  await page.getByRole('button', { name: '查看 Agent 历史' }).click()
  return page.getByRole('row').filter({ hasText: scenario.name })
}
async function clickResume(page: Page, row: Locator) {
  const response = page.waitForResponse(r => r.url().endsWith('/api/agents/resume') && r.request().method() === 'POST')
  await row.getByRole('button', { name: 'Resume', exact: true }).click()
  return response
}
async function saveEvidence(page: Page, info: TestInfo, label: string, evidence: unknown) {
  await page.screenshot({ path: info.outputPath(`${label}.png`), fullPage: true })
  const file = info.outputPath(`${label}.json`)
  fs.writeFileSync(file, JSON.stringify({ boundary: 'Controlled external Herdr; not real harness extension loading', evidence }, null, 2))
  await info.attach(label, { path: file, contentType: 'application/json' })
}

// P15: restore the selected native file while composing the extension and
// Workspace degradations. Neither fallback can replace the native target.
for (const harness of ['pi', 'omp'] as const) {
  for (const policy of ['filtered', 'discovery'] as const) {
    test(`${harness} ${policy} retains the exact native file through Workspace and extension degradations`, async ({ page }, info) => {
      const s = await prepare(harness, policy)
      const nativeBefore = fs.readFileSync(s.native)
      server!.setHerdrBehavior({ ...s.identity, native_session: { ...s.identity.native_session, kind: 'path', value: s.native } })
      fs.writeFileSync(path.join(s.root, 'herdr', 'workspaces.json'), JSON.stringify([{ workspace_id: 'w-fallback', label: 'bot-playground', focused: true }]))
      const historyBefore = historySnapshot(server!)
      const row = await openHistory(page, s)
      const offset = server!.herdrCalls().length
      const response = await clickResume(page, row)
      const result = await response.json()
      expect(response.status()).toBe(200)
      expect(result.outcome).toBe('restored')
      expect(result.degradations.map((d: { element: string }) => d.element)).toEqual([policy === 'filtered' ? 'extension' : 'extensions'])
      const status = row.getByRole('status')

      await expect(status).toContainText(policy === 'filtered' ? '以下扩展未加载：Secondary fixed marker' : '默认环境')
      await expect(status).not.toContainText(/w-target|w-fallback|仍关闭扩展自动发现|connect-argo/)
      expect(server!.herdrTabs().at(-1)!.workspace).toBe('w-fallback')
      const calls = server!.herdrCalls().slice(offset)
      expect(calls.filter(c => c.kind === 'agent_start')).toHaveLength(1)
      expect(calls.find(c => c.kind === 'agent_start')!.args).toEqual([...(policy === 'filtered' ? ['--no-extensions', ...(harness === 'pi' ? ['--extension', 'builtin:mcp', '--extension', 'builtin:tool-search', '--extension', 'builtin:codemode'] : []), '--extension', s.fixed] : []), '--extension', s.connect, harness === 'pi' ? '--session' : '--resume', s.native])
      const effects = calls.filter(c => c.kind !== 'workspace_list')
      expect(effects[0].kind).toBe('tab_create')
      expect(effects[1].kind).toBe('agent_start')
      expect(effects.slice(2, -1).map(c => c.kind)).toEqual(expect.arrayContaining(['agent_get']))
      expect(effects.slice(2, -1).every(c => c.kind === 'agent_get')).toBe(true)
      expect(effects.at(-1)?.kind).toBe('agent_focus')
      expect(historySnapshot(server!)).toEqual(historyBefore)
      expect(fs.readFileSync(s.native)).toEqual(nativeBefore)
      await saveEvidence(page, info, `${harness}-${policy}-combined`, { result, calls, historyUnchanged: true, nativeUnchanged: true })
    })
  }
}

// P16: independently specified refusal, wrong identity, absent identity and
// failed focus must remain failed/unconfirmed, never generic degraded success.
// Missing optional file is real; only Herdr supplies each external condition.
for (const harness of ['pi', 'omp'] as const) {
  for (const fault of ['start', 'mismatch', 'confirm', 'focus']) {
    test(`${harness} filtered ${fault} keeps authoritative result and prior degradation on HTTP and page`, { tag: fault === 'confirm' ? '@time-contract' : [] }, async ({ page }, info) => {
      const s = await prepare(harness, 'filtered')
      server!.setHerdrBehavior({ ...s.identity,
        ...(fault === 'start' ? { fail_agent_start: true } : {}),
        ...(fault === 'mismatch' ? { native_session: { agent: harness, source: `herdr:${harness}`, kind: 'id', value: 'different-native-agent' } } : {}),
        ...(fault === 'confirm' ? { manual_launch_events: true } : {}),
        ...(fault === 'focus' ? { fail_agent_focus: true, native_session: { ...s.identity.native_session, kind: 'path', value: s.native } } : {}),
      })
      const historyBefore = historySnapshot(server!)
      const nativeBefore = fs.readFileSync(s.native)
      const row = await openHistory(page, s)
      const offset = server!.herdrCalls().length
      const response = await clickResume(page, row)
      const result = await response.json()
      expect(response.status()).toBe(502)
      expect(result.outcome).toBe(fault === 'confirm' ? 'unconfirmed' : 'failed')
      expect(result.stage).toBe(fault === 'mismatch' ? 'confirm' : fault)
      expect(result.code).toBe(fault === 'confirm' ? 'restore-unconfirmed' : fault === 'mismatch' ? 'native-session-mismatch' : 'herdr-command-failed')
      expect(result.degradations).toHaveLength(1)
      expect(result.degradations[0].element).toBe('extension')
      const message = fault === 'confirm' ? '恢复结果未确认，请先检查 Herdr，避免重复启动。'
        : fault === 'focus' ? '会话已恢复，但无法定位到对应终端。请手动检查终端。'
        : fault === 'mismatch' ? '恢复失败，实际会话与所选记录不一致。'
        : '恢复失败，无法启动 Harness。'
      await expect(row.getByRole('alert')).toHaveText(message)
      await expect(row.getByRole('status')).toHaveCount(0)
      const calls = server!.herdrCalls().slice(offset)
      expect(calls.filter(c => c.kind === 'tab_create')).toHaveLength(1)
      expect(calls.filter(c => c.kind === 'agent_start')).toHaveLength(1)
      expect(calls.filter(c => c.kind === 'agent_focus')).toHaveLength(fault === 'focus' ? 1 : 0)
      expect(calls.every(c => ['workspace_list', 'agent_list', 'tab_create', 'agent_start', 'agent_get', 'agent_focus'].includes(String(c.kind)))).toBe(true)
      expect(result.target).toBeUndefined()
      if (fault === 'confirm') {
        expect(result.progress).toEqual({ startSubmitted: true, conversationConfirmed: false, focused: false })
        expect(calls.some(c => c.kind === 'agent_focus')).toBe(false)
      }
      expect(historySnapshot(server!)).toEqual(historyBefore)
      expect(fs.readFileSync(s.native)).toEqual(nativeBefore)
      await saveEvidence(page, info, `${harness}-filtered-${fault}`, { result, calls, retainedTabs: server!.herdrTabs(), historyUnchanged: true, nativeUnchanged: true })
    })
  }
}

// P16: the contract permits reporting selected strategies, not future ones.
// A real native mismatch stops before environment selection; failed original
// lookup or missing default stops before a Workspace replacement is selected.
for (const harness of ['pi', 'omp'] as const) {
  for (const { stop, stage, code, detail } of [
    { stop: 'session', stage: 'session', code: 'native-session-mismatch', detail: '记录的文件属于另一个会话。' },
    { stop: 'workspace-query', stage: 'workspace', code: 'workspace-query-failed', detail: expect.stringMatching(/无法查询.*Herdr TUI Workspace/) },
    { stop: 'missing-default', stage: 'workspace', code: 'workspace-not-found',
      detail: '找不到名为「bot-playground」的 Herdr TUI Workspace。请先创建该 Workspace，或修改默认 Workspace 配置后重试。' },
  ]) {
    test(`${harness} ${stop} does not invent unreached fallback strategies`, async ({ page }, info) => {
      const s = await prepare(harness, 'filtered')
      if (stop === 'session') {
        fs.writeFileSync(s.native, `${JSON.stringify({ type: 'session', version: 3, id: 'another-native-agent', cwd: s.cwd })}\n`)
      } else {
        if (stop === 'workspace-query') server!.setHerdrBehavior({ ...s.identity, fail_workspace_list: true })
        else fs.writeFileSync(path.join(s.root, 'herdr', 'workspaces.json'), JSON.stringify([{ workspace_id: 'w-other', label: 'Not the configured default' }]))
      }
      const row = await openHistory(page, s)
      const offset = server!.herdrCalls().length
      const response = await clickResume(page, row)
      const result = await response.json()
      expect(response.status()).toBe(502)
      expect(result).toMatchObject({ outcome: 'failed', stage, code, detail, harnessStartOutcome: 'not_started', fallback: false })
      expect(result.degradations.map((d: { element: string }) => d.element)).toEqual(stop === 'session' ? [] : ['extension'])
      expect(result.message).toBe(`恢复失败，${result.detail}`)
      await expect(row.getByRole('alert')).toHaveText(result.message)
      await expect(row.getByRole('button', { name: 'Resume', exact: true })).toBeEnabled()
      const calls = server!.herdrCalls().slice(offset)
      expect(calls.map(c => c.kind)).toEqual(stop === 'session' ? [] : ['workspace_list'])
      await saveEvidence(page, info, `${harness}-${stop}-unreached`, { result, calls, noMutatingCalls: true })
    })
  }
}

// P20: hold the real start boundary to prove concurrent rejection, then verify
// that an unconfirmed terminal cannot bypass the required connect-argo setup.
for (const harness of ['pi', 'omp'] as const) {
  for (const policy of ['filtered', 'discovery'] as const) {
    test(`${harness} ${policy} rejects overlapping requests and cannot navigate an unconfirmed target as a Resume`, async ({ page }, info) => {
      const s = await prepare(harness, policy)
      const release = path.join(s.root, 'release-start')
      server!.setHerdrBehavior({ ...s.identity, timeout_agent_start: true, agent_start_gate: { wait_for_file: release, timeout_ms: 30000 } })
      const row = await openHistory(page, s)
      const offset = server!.herdrCalls().length
      const pending = clickResume(page, row)
      await expect.poll(() => server!.herdrCalls().slice(offset).filter(c => c.kind === 'agent_start').length).toBe(1)
      await expect(row.getByRole('button', { name: '正在恢复…' })).toBeDisabled()
      await expect(row.getByRole('status')).toHaveCount(0)
      const duplicate = await fetch(`${server!.baseURL}/api/agents/resume`, {
        method: 'POST', headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ agentId: s.agentId, sessionId: s.id, harness: s.harness }), signal: AbortSignal.timeout(3000),
      })
      expect(duplicate.status).toBe(409)
      expect((await duplicate.json()).code).toBe('resume-in-progress')
      // The owner is still externally blocked when the duplicate has completed.
      expect(fs.existsSync(release)).toBe(false)
      expect(server!.herdrCalls().slice(offset).filter(c => c.kind === 'tab_create')).toHaveLength(1)
      fs.writeFileSync(release, 'release')
      const response = await pending
      const result = await response.json()
      expect(response.status()).toBe(502)
      expect(result.outcome).toBe('unconfirmed')
      expect(result.stage).toBe('start')
      expect(result.code).toBe('restore-unconfirmed')
      expect(result.progress).toEqual({ startSubmitted: true, conversationConfirmed: false, focused: false })
      expect(result.degradations.map((d: { element: string }) => d.element)).toEqual([policy === 'filtered' ? 'extension' : 'extensions'])
      await expect(row.getByRole('alert')).toHaveText('恢复结果未确认，请先检查 Herdr，避免重复启动。')
      await expect(row.getByRole('status')).toHaveCount(0)
      const startedFile = path.join(s.root, 'herdr', 'started.jsonl')
      const started = JSON.parse(fs.readFileSync(startedFile, 'utf8').trim().split('\n').at(-1)!)
      expect(result.target).toBeUndefined()
      expect(result.agentName).toBeUndefined()
      for (const value of [started.workspace_id, started.tab_id, started.pane_id]) await expect(row).not.toContainText(String(value))
      await expect(row.getByLabel('Resume 目标')).toHaveCount(0)
      await saveEvidence(page, info, `${harness}-${policy}-structured-timeout`, { result, calls: server!.herdrCalls().slice(offset), retainedTarget: started, duplicateStatus: duplicate.status })

      fs.writeFileSync(server!.metadataFile, 'independently broken catalog !!!')
      server!.setHerdrBehavior({ agents: [{ ...started, agent_session: s.identity.native_session }] })
      const retry = await clickResume(page, row)
      const failure = await retry.json()
      expect(retry.status()).toBe(502)
      expect(failure).toMatchObject({ outcome: 'failed', stage: 'settings', code: 'connect-argo-unavailable' })
      await expect(row.getByRole('alert')).toContainText('恢复失败，connect-argo 不可用。')
      await expect(row.getByRole('status')).toHaveCount(0)
      const calls = server!.herdrCalls().slice(offset)
      expect(calls.filter(c => c.kind === 'agent_list')).toHaveLength(0)
      expect(calls.filter(c => c.kind === 'tab_create')).toHaveLength(1)
      expect(calls.filter(c => c.kind === 'agent_start')).toHaveLength(1)
      expect(calls.filter(c => c.kind === 'agent_focus')).toHaveLength(0)
      expect(calls.find(c => c.kind === 'agent_start')!.args).toEqual([...(policy === 'filtered' ? ['--no-extensions', ...(harness === 'pi' ? ['--extension', 'builtin:mcp', '--extension', 'builtin:tool-search', '--extension', 'builtin:codemode'] : []), '--extension', s.fixed] : []), '--extension', s.connect, harness === 'pi' ? '--session' : '--resume', s.native])
      expect(calls.every(c => ['workspace_list', 'tab_create', 'agent_start'].includes(String(c.kind)) ||
        (c.kind === 'agent_get' && c.target === started.name))).toBe(true)
      expect(server!.herdrTabs().at(-1)!.pane_id).toBe(started.pane_id)
      await saveEvidence(page, info, `${harness}-${policy}-retry-refused`, { failure, calls, retainedTarget: started })
    })
  }
}
