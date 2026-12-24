import { execFileSync } from 'node:child_process'
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, test } from '@playwright/test'
import { fixtureAgentId, startLoopbackHttpServer, startServer, type E2EServer } from '../../support/support'

const map = 'github-repository-exploration.json'
const repository = 'local/owned-native-g2'
const remote = `git@github.com:${repository}.git`
const commit = '0123456789012345678901234567890123456789'
const fixtureKey = 'owned-native-g2'
const project = fileURLToPath(new URL('../../../../', import.meta.url))

// Actual product scripts, Rust script host and dock registration. Only Git/SSH and model decisions are controlled.
test('native scheduler hands original W1/W2 Script Bot outputs to a W3 end Agent', async ({ page }, info) => {
  const module = process.env.NATIVE_WORKFLOW_MODULE
  if (!module || !path.isAbsolute(module) || !fs.existsSync(module)) throw new Error('Set NATIVE_WORKFLOW_MODULE to the candidate bundle')
  const request = 'Explore the cloned repository.'
  const plan = [
    ...['W1', 'W2'].flatMap(nodeId => [
      { name: 'run', args: { action: 'dispatch', nodeId } },
      { name: 'collect', args: {} },
      { name: 'run', args: { action: 'complete', nodeId, reason: 'Accept the reported artifact.' } },
    ]),
    { name: 'run', args: { action: 'dispatch', nodeId: 'W3' } },
    { name: 'run', args: { action: 'finish' } },
  ]
  const transcripts: { role: string; content: unknown; tool_calls?: unknown[] }[][] = []
  const provider = await startLoopbackHttpServer(async (request, response) => {
    if (request.method !== 'POST' || request.url !== '/v1/chat/completions' || request.headers.authorization !== `Bearer ${fixtureKey}`) {
      response.writeHead(400).end()
      return
    }
    const chunks: Buffer[] = []
    for await (const chunk of request) chunks.push(chunk)
    const { messages } = JSON.parse(Buffer.concat(chunks).toString('utf8')) as { messages: typeof transcripts[number] }
    const count = messages.reduce((sum, message) => sum + (message.tool_calls?.length ?? 0), 0)
    transcripts.push(messages)
    const command = plan[count]
    const delta = command ? { role: 'assistant', tool_calls: [{ index: 0, id: `g2-${count}`, type: 'function',
      function: { name: command.name, arguments: JSON.stringify(command.args) } }] }
      : { role: 'assistant', content: 'Observed the end node handoff.' }
    const frame = (value: object, reason: string | null) => 'data: ' + JSON.stringify({ id: 'native-g2', object: 'chat.completion.chunk',
      created: 1, model: 'mechanical', choices: [{ index: 0, delta: value, finish_reason: reason }] }) + '\n\n'
    response.writeHead(200, { 'content-type': 'text/event-stream' })
    response.end(frame(delta, null) + frame({}, command ? 'tool_calls' : 'stop') + 'data: [DONE]\n\n')
  })
  const pathKey = Object.keys(process.env).find(key => key.toUpperCase() === 'PATH') ?? 'PATH'
  const originalPath = process.env[pathKey]
  const originalTrace = process.env.NATIVE_G2_GIT_TRACE
  let server: E2EServer | undefined
  try {
    server = await startServer({ herdr: {} })
    const directory = path.dirname(server.localConfigPath)
    const dock = path.join(directory, 'g2-dock')
    const bin = path.join(directory, 'g2-tools')
    const trace = path.join(directory, 'git-calls.jsonl')
    const source = path.join(bin, 'fixture.ts')
    fs.mkdirSync(dock)
    fs.mkdirSync(bin)
    const sessionId = 'g3-end-agent'
    const sessionFile = path.join(dock, 'session.jsonl')
    const repositoryDirectory = path.join(dock, 'owned-native-g2')
    fs.writeFileSync(sessionFile, JSON.stringify({ type: 'session', version: 3, id: sessionId, cwd: repositoryDirectory }) + '\n')
    server.setHerdrBehavior({ native_session: { source: 'herdr:pi', agent: 'pi', kind: 'path', value: sessionFile }, native_cwd: repositoryDirectory })
    fs.writeFileSync(source, `
import { appendFileSync, mkdirSync } from 'node:fs';
import { join } from 'node:path';
const args = process.argv.slice(2);
const trace = process.env.NATIVE_G2_GIT_TRACE;
if (!trace) process.exit(95);
appendFileSync(trace, JSON.stringify(args) + '\\n');
if (args.includes('clone')) {
  if (!args.includes('--depth=1') || !args.includes(${JSON.stringify(remote)})) process.exit(96);
  mkdirSync(join(args.at(-1), '.git'));
} else if (args.includes('--show-toplevel')) console.log(args[args.indexOf('-C') + 1]);
else if (args.includes('--get-all')) console.log(${JSON.stringify(remote)});
else if (args.includes('--verify')) console.log(${JSON.stringify(commit)});
else if (args.includes('--is-shallow-repository')) console.log('true');
else process.exit(97);
`)
    const git = path.join(bin, 'git.exe')
    const bun = execFileSync('bun', ['--print', 'process.execPath'], { encoding: 'utf8', timeout: 5_000 }).trim()
    execFileSync(bun, ['build', '--compile', source, '--outfile', git], { cwd: bin, timeout: 30_000 })
    fs.linkSync(git, path.join(bin, 'ssh.exe'))
    const systemRoot = process.env.SystemRoot
    if (!systemRoot) throw new Error('SystemRoot is required for Windows fixture cleanup')
    process.env[pathKey] = [bin, path.dirname(bun), path.join(systemRoot, 'System32')].join(path.delimiter)
    process.env.NATIVE_G2_GIT_TRACE = trace

    const definitions = path.join(server.cwd, 'meta-data')
    const files = [
      `workflow-maps/${map}`, 'scripts/github-clone.ts', 'scripts/register-dock.ts',
      'bots/bot-1795076297417918500-2236-0.json', 'bots/bot-1795076713839930400-2236-1.json',
      'bots/bot-1795076981245555700-2236-2.json',
    ]
    for (const file of files) {
      const target = path.join(definitions, file)
      fs.mkdirSync(path.dirname(target), { recursive: true })
      fs.copyFileSync(path.join(project, 'meta-data', file), target)
    }
    fs.writeFileSync(path.join(directory, 'auth.json'), JSON.stringify({ fixture: { type: 'api_key', key: fixtureKey } }))
    fs.writeFileSync(path.join(directory, 'models.json'), JSON.stringify({ providers: { fixture: {
      baseUrl: provider.baseURL + '/v1', api: 'openai-completions', models: [{ id: 'mechanical' }],
    } } }))
    fs.appendFileSync(server.metadataFile, '\n[[models]]\nid = "native-g2"\nlabel = "G2 fixture model"\nprovider_model = "fixture/mechanical"\nthinking = { pi-durable = ["off"] }\n')
    fs.appendFileSync(server.localConfigPath, '\nproject = ' + JSON.stringify(project) +
      '\n[core.agent.pi-durable]' +
      '\nauth_file = "auth.json"\n[core.agent.pi-durable.native_workflow]\nmodule = ' + JSON.stringify(module) + '\n')
    await server.restart()
    const endpoint = server.baseURL
    const registered = await page.request.post(endpoint + '/api/docks', { data: { id: 'default/bot-playground', path: dock } })
    expect(registered.ok(), await registered.text()).toBe(true)
    const created = await page.request.post(endpoint + '/api/tasks', { data: { name: 'G2 manager', taskType: 'manager', harness: 'pi-durable',
      model: 'native-g2', thinking: 'off', skill: null, prompt: '' } })
    expect(created.ok(), await created.text()).toBe(true)
    const manager = (await created.json()).tasks.find((task: { name: string }) => task.name === 'G2 manager').id as string
    const mapPath = path.join(definitions, 'workflow-maps', map)
    fs.writeFileSync(mapPath, JSON.stringify({ ...JSON.parse(fs.readFileSync(mapPath, 'utf8')), default_manager_task_id: manager }))
    const endCreated = await page.request.post(endpoint + '/api/tasks', { data: { name: 'G3 end task', taskType: 'normal', harness: 'pi',
      model: 'default', thinking: 'default', skill: null, prompt: '' } })
    expect(endCreated.ok(), await endCreated.text()).toBe(true)
    const endTask = (await endCreated.json()).tasks.find((task: { name: string }) => task.name === 'G3 end task').id as string
    const endBot = path.join(definitions, 'bots', 'bot-1795076981245555700-2236-2.json')
    fs.writeFileSync(endBot, JSON.stringify({ ...JSON.parse(fs.readFileSync(endBot, 'utf8')), task_id: endTask }))

    await page.goto(endpoint)
    await page.getByRole('tab', { name: 'scheduler', exact: true }).click()
    await page.getByRole('button', { name: 'GitHub 仓库拉取与探索', exact: true }).click()
    await page.getByRole('button', { name: '发起 Map', exact: true }).click()
    await page.getByRole('combobox', { name: '管理者 Task' }).selectOption(manager)
    await page.getByRole('combobox', { name: '管理者 Dock' }).selectOption('default/bot-playground')
    const dialog = page.getByRole('dialog')
    await expect(dialog.getByRole('group', { name: '参数 github_url' })).toContainText('未提供，管理者可稍后补交')
    await expect(dialog.getByRole('button', { name: '确认发起' })).toBeEnabled()
    await page.getByRole('textbox', { name: '本次要求', exact: true }).fill(request)
    await page.getByRole('textbox', { name: '文本输入 github_url' }).fill(`https://github.com/${repository}`)
    await page.getByRole('textbox', { name: '文本输入 parent_directory' }).fill(dock)
    await page.screenshot({ path: info.outputPath('launch-parameters.png') })
    await expect(dialog.getByRole('textbox', { name: '文本输入 parent_directory' })).toHaveValue(dock)
    await expect(dialog.getByRole('textbox', { name: '文本输入 github_url' })).toHaveValue(`https://github.com/${repository}`)
    expect(fs.existsSync(trace)).toBe(false)
    const preview = page.waitForResponse(`${endpoint}/api/scheduler/maps/${map}/launch-preview`)
    const commitResponse = page.waitForResponse(response => response.url().startsWith(endpoint + '/api/workflow/launches/') &&
      response.url().endsWith('/commit') && response.request().method() === 'POST')
    await dialog.getByRole('button', { name: '确认发起', exact: true }).click()
    const checked = await preview
    expect(checked.request().postDataJSON()).toMatchObject({ expectedMapSource: fs.readFileSync(mapPath, 'utf8'),
      parameters: { github_url: `https://github.com/${repository}`, parent_directory: dock }, userInput: request })
    const committed = await commitResponse
    expect(committed.url()).toBe(`${endpoint}/api/workflow/launches/${(await checked.json()).previewId}/commit`)
    expect(committed.ok(), await committed.text()).toBe(true)
    const launch = await committed.json()
    const agentUrl = `${endpoint}/api/agents/console/${launch.agent.agentId}`
    await expect.poll(async () => {
      const response = await page.request.get(agentUrl)
      if (!response.ok()) return response.status()
      return (await response.json()).workflow.calls[0]?.status
    }).toBe('finished')
    const observed = await page.request.get(agentUrl)
    expect(observed.ok(), await observed.text()).toBe(true)
    const state = await observed.json()
    expect(state.confirmations).toEqual([])
    expect(state.workflow.calls).toEqual([expect.objectContaining({ mapTitle: map, status: 'finished', nodes: [
      expect.objectContaining({ nodeId: 'W1', status: 'completed', approved: 'auto', collected: true, outputs: [{ id: 'cloned_repository', path: expect.any(String) }] }),
      expect.objectContaining({ nodeId: 'W2', status: 'completed', approved: 'auto', collected: true, outputs: [{ id: 'registered_dock', path: expect.any(String) }] }),
      expect.objectContaining({ nodeId: 'W3', status: 'completed' }),
    ] })])
    const title = 'GitHub 仓库拉取与探索'
    expect(launch.agent.name).toMatch(/^GitHub 仓库拉取与探索 · [0-9a-f]{6}$/)
    await expect(page.getByRole('heading', { name: launch.agent.name, exact: true })).toBeVisible()
    const details = page.getByRole('region', { name: '执行详情' })
    await expect(details.getByRole('heading', { name: title + ' · 已结束' })).toBeVisible()
    await expect(details).not.toContainText(map)
    const endAgentId = fixtureAgentId(server, sessionId)
    expect(endAgentId).not.toBe('')
    const calls = server.herdrCalls()
    expect(calls.filter(call => call.kind === 'agent_start')).toMatchObject([{ agent_kind: 'pi' }])
    const inputs = calls.filter(call => call.kind === 'connect_input')
    expect(inputs).toMatchObject([{ agentId: endAgentId, sessionId, input: expect.stringContaining(request) }])
    expect(inputs[0].input).toContain('registered_dock')
    expect(calls.some(call => call.kind === 'agent_prompt' || call.kind === 'tab_close')).toBe(false)
    const [w1, w2] = state.workflow.calls[0].nodes
    for (const [id, expected] of [['github_url', `https://github.com/${repository}`], ['parent_directory', dock]]) {
      const input = w1.files.find((file: { id: string }) => file.id === id)
      expect(fs.readFileSync(input.path, 'utf8')).toBe(expected)
      expect(state.workflow.calls[0].bindings).toContainEqual(expect.objectContaining({ id, path: input.path }))
    }
    expect(w2.files).toContainEqual(expect.objectContaining({ id: 'cloned_repository', path: w1.outputs[0].path }))
    const clone = JSON.parse(fs.readFileSync(w1.outputs[0].path, 'utf8'))
    const result = JSON.parse(fs.readFileSync(w2.outputs[0].path, 'utf8'))
    expect(clone).toMatchObject({ repository_id: repository, ssh_url: remote, head_commit: commit, checks: { is_shallow: true } })
    expect(result).toMatchObject({ dock_id: repository, repository_directory: clone.repository_directory,
      head_commit: commit, checks: { repository_verified: true, read_back_matches: true } })
    const docks = await page.request.get(endpoint + '/api/docks')
    expect((await docks.json()).docks).toContainEqual({ id: repository, path: clone.repository_directory })
    const gitCalls: string[][] = fs.readFileSync(trace, 'utf8').trimEnd().split('\n').map(line => JSON.parse(line))
    expect(gitCalls.filter(args => args.includes('clone'))).toEqual([expect.arrayContaining(['--depth=1', remote])])
    expect(gitCalls.filter(args => args.includes('--no-includes'))).toEqual([expect.arrayContaining(['--get-all', 'remote.origin.url'])])
    expect(fs.existsSync(path.join(server.dataDirectory, 'pi-durable-native', 'workflow-ledger.json'))).toBe(false)
    await info.attach('workflow-snapshot', { body: JSON.stringify(state.workflow, null, 2), contentType: 'application/json' })
    await page.screenshot({ path: info.outputPath('g3-native-end-handoff.png'), fullPage: true })
  } finally {
    if (originalPath === undefined) delete process.env[pathKey]
    else process.env[pathKey] = originalPath
    if (originalTrace === undefined) delete process.env.NATIVE_G2_GIT_TRACE
    else process.env.NATIVE_G2_GIT_TRACE = originalTrace
    try {
      if (server) {
        await info.attach('backend-log', { body: server.diagnostics(), contentType: 'text/plain' })
        await server.cleanup()
      }
    } finally { await provider.close() }
  }
})
