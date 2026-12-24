import fs from 'node:fs'
import path from 'node:path'
import { expect, test } from '@playwright/test'
import { fixtureAgentConnection, retireAgent, startServer, type E2EServer } from '../../support/support'

let server: E2EServer | null = null
test.afterEach(async () => { await server?.cleanup(); server = null })

// Approved S1/S2/S3, P5/P6/P15: the normal launch establishes the trusted source;
// real isolated files then disappear. A successful partial recovery must identify
// the skipped item, while an empty explicit set without identity stays unconfirmed.
// Herdr is controlled here: these argv observations do NOT prove real loading.
for (const harness of ['pi', 'omp']) {
  test(`${harness} page shows each filtered extension and preserves empty-set uncertainty`, { tag: '@time-contract' }, async ({ page }, info) => {
    server = await startServer({ herdr: { workspaces: [{ workspace_id: 'w-target', label: `filter-${harness}` }] } })
    const root = path.dirname(server.configPath)
    const cwd = path.join(root, `filter-${harness}`)
    fs.mkdirSync(cwd)
    const fixed = path.join(cwd, 'identity-fixed.ts')
    const selected = path.join(cwd, 'secondary-fixed.ts')
    fs.writeFileSync(fixed, "throw new Error('validation must never import this fixture')\n")
    fs.writeFileSync(selected, "throw new Error('validation must never import this fixture')\n")
    const connect = path.join(root, 'extensions', `${harness}-connect-argo.ts`)
    fs.writeFileSync(server.metadataFile, `skills = []\n[[harnesses]]\nid = '${harness}'\nlabel = '${harness}'\n[[models]]\nid = 'default'\nlabel = 'Default'\n[[extensions]]\nid = 'identity-fixed'\nlabel = 'Identity fixed'\nharness = '${harness}'\nkind = 'fixed'\nentrypoint = '${fixed}'\n[[extensions]]\nid = 'secondary-fixed'\nlabel = 'Secondary fixed'\nharness = '${harness}'\nkind = 'fixed'\nentrypoint = '${selected}'\n[[extensions]]\nid = '${harness}-connect-argo'\nlabel = 'connect-argo'\nharness = '${harness}'\nkind = 'fixed'\nentrypoint = '${connect}'\n`)
    const nativeBuiltins = harness === 'pi' ? ['--extension', 'builtin:mcp', '--extension', 'builtin:tool-search', '--extension', 'builtin:codemode'] : []
    const id = `page-${harness}-filter-native`
    const native = path.join(cwd, 'original.jsonl')
    fs.writeFileSync(native, `${JSON.stringify({ type: 'session', version: 3, id, cwd })}\n`)
    const identity = { native_session: { source: `herdr:${harness}`, agent: harness, kind: 'path', value: native } }
    server.setHerdrBehavior(identity)
    const post = (endpoint: string, body: unknown) => fetch(`${server!.baseURL}${endpoint}`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) })
    expect((await post('/api/docks', { id: 'test/dock', path: cwd })).status).toBe(200)
    const saved = await post('/api/tasks', { name: `Filter ${harness}`, harness, model: 'default', thinking: 'default', skill: null, prompt: 'ONLY INITIAL' })
    expect(saved.status).toBe(200)
    const taskId = (await saved.json()).tasks[0].id
    const preview = await (await post('/api/agents/preview', { dock: 'test/dock', taskId: taskId })).json()
    const launch = await post('/api/agents', { dock: 'test/dock', taskId: taskId, agentNo: preview.agentNo, input: 'seed' })
    expect(launch.status).toBe(202)
    const job = await launch.json()
    await expect.poll(async () => {
      const state = await (await fetch(`${server!.baseURL}/api/agents/${job.launchId}`)).json()
      expect(state.stage, JSON.stringify({ state, diagnostics: server!.diagnostics() })).not.toBe('failed')
      return state.stage
    }).toBe('succeeded')
    await expect.poll(async () => (await (await fetch(`${server!.baseURL}/api/agents/history`)).json()).total).toBe(1)
    await retireAgent(server, fixtureAgentConnection(server, { sessionId: id }))
    fs.unlinkSync(selected)
    const before = server.herdrCalls().length
    await page.goto(server.baseURL)
    await page.getByRole('tab', { name: 'agent', exact: true }).click()
    await page.getByRole('button', { name: '查看 Agent 历史' }).click()
    const row = page.getByRole('row').filter({ hasText: `Filter ${harness}` })
    const response = page.waitForResponse(r => r.url().endsWith('/api/agents/resume') && r.request().method() === 'POST')
    await row.getByRole('button', { name: 'Resume', exact: true }).click()
    const partial = await (await response).json()
    expect(partial.outcome).toBe('restored')
    expect(partial.degradations).toHaveLength(1)
    expect(partial.degradations[0].element).toBe('extension')
    await expect(row.getByRole('status')).toHaveText('已恢复，以下扩展未加载：Secondary fixed。')
    const resumed = server.herdrCalls().slice(before)
    expect(resumed.find(c => c.kind === 'agent_start')!.args).toEqual(['--no-extensions', ...nativeBuiltins, '--extension', fixed, '--extension', connect, harness === 'omp' ? '--resume' : '--session', native])
    expect(resumed.some(c => ['agent_prompt', 'agent_input'].includes(String(c.kind)))).toBe(false)
    await page.screenshot({ path: info.outputPath(`${harness}-partial-filter.png`), fullPage: true })

    await retireAgent(server, fixtureAgentConnection(server, { sessionId: id }))
    fs.unlinkSync(fixed)
    server.setHerdrBehavior({ ...identity, manual_launch_events: true })
    const emptyBefore = server.herdrCalls().length
    const emptyResponse = page.waitForResponse(r => r.url().endsWith('/api/agents/resume') && r.request().method() === 'POST')
    await row.getByRole('button', { name: 'Resume', exact: true }).click()
    const response2 = await emptyResponse
    expect(response2.status()).toBe(502)
    const empty = await response2.json()
    expect(empty.outcome).toBe('unconfirmed')
    expect(empty.stage).toBe('confirm')
    expect(empty.degradations).toHaveLength(2)
    await expect(row.getByRole('alert')).toHaveText('恢复结果未确认，请先检查 Herdr，避免重复启动。')
    const emptyCalls = server.herdrCalls().slice(emptyBefore)
    expect(emptyCalls.filter(c => c.kind === 'agent_start')).toHaveLength(1)
    expect(emptyCalls.find(c => c.kind === 'agent_start')!.args).toEqual(['--no-extensions', ...nativeBuiltins, '--extension', connect, harness === 'omp' ? '--resume' : '--session', native])
    expect(emptyCalls.some(c => ['agent_prompt', 'agent_input', 'agent_focus'].includes(String(c.kind)))).toBe(false)
    await page.screenshot({ path: info.outputPath(`${harness}-empty-unconfirmed.png`), fullPage: true })
    const evidence = info.outputPath(`${harness}-extension-filter-NOT-real-loading.json`)
    fs.writeFileSync(evidence, JSON.stringify({ scope: 'Controlled Herdr; not real extension loading', harness, cwd, native, taskId: taskId, partial, empty, partialCalls: resumed, emptyCalls }, null, 2))
    await info.attach('extension-filter-NOT-real-loading', { path: evidence, contentType: 'application/json' })
  })
}
