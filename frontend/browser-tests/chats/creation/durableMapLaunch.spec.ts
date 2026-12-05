import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, test } from '@playwright/test'
import { startLoopbackHttpServer, startServer } from '../../support/support'

// Real browser, backend, durable SQLite and local script; model choices are controlled.
for (const githubForm of [false, true]) test(`scheduler approves a standalone durable Map once and opens its manager without chief authority${githubForm ? ' with GitHub form input' : ''}`, async ({ page }, info) => {
  const runtimeModule = process.env.DURABLE_WORKFLOW_MODULE
  if (!runtimeModule || !path.isAbsolute(runtimeModule) || !fs.existsSync(runtimeModule)) throw new Error('Set DURABLE_WORKFLOW_MODULE to the checkout workflow bundle')
  const requests: { messages: { role: string; content: unknown }[]; tools?: { function: { name: string } }[] }[] = []
  let dispatched = false
  let completed = false
  let finished = false
  const provider = await startLoopbackHttpServer(async (request, response) => {
    if (request.method !== 'POST' || request.url !== '/v1/chat/completions' || request.headers.authorization !== 'Bearer owned-map-launch') {
      response.writeHead(400).end()
      return
    }
    const chunks: Buffer[] = []
    for await (const chunk of request) chunks.push(chunk)
    const body = JSON.parse(Buffer.concat(chunks).toString('utf8'))
    requests.push(body)
    const transcript = body.messages.map((message: { content: unknown }) => typeof message.content === 'string' ? message.content : JSON.stringify(message.content)).join('\n')
    let action: object | undefined
    if (!dispatched) { dispatched = true; action = { action: 'dispatch', nodes: ['A'] } }
    else if (!completed && transcript.includes('Script standalone.ts succeeded')) { completed = true; action = { action: 'complete', nodeId: 'A', reason: 'Owned script produced its actual marker' } }
    else if (completed && !finished) { finished = true; action = { action: 'finish', summary: 'Owned standalone Map finished', map_output: { files: [] } } }
    const delta = action ? { role: 'assistant', tool_calls: [{ index: 0, id: `run-${requests.length}`, type: 'function', function: { name: 'run', arguments: JSON.stringify(action) } }] }
      : { role: 'assistant', content: finished ? 'MAP-FINISHED' : '等待本次节点结果。' }
    const frame = (value: object, reason: string | null) => 'data: ' + JSON.stringify({ id: 'owned-map', object: 'chat.completion.chunk', created: 1, model: 'mechanical', choices: [{ index: 0, delta: value, finish_reason: reason }] }) + '\n\n'
    response.writeHead(200, { 'content-type': 'text/event-stream' })
    response.end(frame(delta, null) + frame({}, action ? 'tool_calls' : 'stop') + 'data: [DONE]\n\n')
  })
  const server = await startServer()
  try {
    const directory = path.dirname(server.localConfigPath)
    const zone = path.join(directory, 'standalone-zone')
    fs.mkdirSync(zone)
    const marker = path.join(zone, 'executed.txt')
    const received = path.join(zone, 'received.json')
    const cloneRequest = { github_url: 'https://github.com/example/owned-fixture', parent_directory: zone }
    fs.writeFileSync(path.join(directory, 'auth.json'), JSON.stringify({ fixture: { type: 'api_key', key: 'owned-map-launch' } }))
    fs.writeFileSync(path.join(directory, 'models.json'), JSON.stringify({ providers: { fixture: { baseUrl: provider.baseURL + '/v1', api: 'openai-completions', models: [{ id: 'mechanical' }] } } }))
    fs.appendFileSync(server.metadataFile, '\n[[models]]\nid = "standalone-model"\nlabel = "Standalone"\nprovider_model = "fixture/mechanical"\nthinking = { pi-durable = ["off"] }\n')
    const project = fileURLToPath(new URL('../../../../', import.meta.url))
    fs.appendFileSync(server.localConfigPath, '\nproject = ' + JSON.stringify(project) + '\n[core.chat.pi-durable]\nnode = ' + JSON.stringify(process.execPath) + '\nauth_file = "auth.json"\ndata_directory = "durable"\nruntime_module = ' + JSON.stringify(runtimeModule) + '\n')
    const scripts = path.join(server.cwd, 'meta-data/scripts')
    const bots = path.join(server.cwd, 'meta-data/bots')
    const maps = path.join(server.cwd, 'meta-data/workflow-maps')
    for (const target of [scripts, bots, maps]) fs.mkdirSync(target, { recursive: true })
    fs.writeFileSync(path.join(scripts, 'standalone.ts'), `import { appendFile, readFile, writeFile } from 'node:fs/promises';\nexport default async function (context) { ${githubForm ? `await writeFile(${JSON.stringify(received)}, await readFile(context.inputs.find(file => file.id === 'clone_request').path));` : ''} await appendFile(${JSON.stringify(marker)}, 'once\\n'); return {status:'success',outputs:[]}; }\n`)
    fs.writeFileSync(path.join(bots, 'standalone.json'), JSON.stringify({ id: 'standalone-script', name: 'Owned script', when: '', description: '', input_rule: '', output_rule: '', script: 'standalone.ts' }))
    fs.writeFileSync(path.join(maps, githubForm ? 'github-repository-exploration.json' : 'standalone.json'), JSON.stringify({ title: '独立 durable Map', description: '', ...(githubForm ? { map_input_rule: { files: [{ id: 'clone_request', required: true, parameters: 'json' }] } } : {}), nodes: { A: { title: 'Owned execution', bot_id: 'standalone-script', input: 'Write only the owned marker', ...(githubForm ? { input_rule: [{ type: 'run', id: 'clone_request', run_file_ref: 'clone_request' }] } : {}), zone: 'standalone-zone', blocked_by: [], auto_approved: true, auto_close: false } } }))
    await server.restart()
    expect((await page.request.post(server.baseURL + '/api/zones', { data: { id: 'standalone-zone', path: zone } })).ok()).toBe(true)
    const created = await page.request.post(server.baseURL + '/api/tasks', { data: { name: 'Standalone manager', taskType: 'manager', agent: 'pi-durable', chatName: '{task.name}', model: 'standalone-model', thinking: 'off', skill: null, prompt: '' } })
    expect(created.ok(), await created.text()).toBe(true)
    const manager = (await created.json()).tasks.find((task: { name: string }) => task.name === 'Standalone manager')
    await page.goto(server.baseURL + '?layout=expanded')
    await page.getByRole('tab', { name: 'scheduler', exact: true }).click()
    await page.getByRole('button', { name: '独立 durable Map', exact: true }).click()
    await page.getByRole('button', { name: '开始', exact: true }).click()
    await page.getByRole('combobox', { name: '管理者 Task' }).selectOption(manager.id)
    await page.getByRole('combobox', { name: '管理者 zone' }).selectOption('standalone-zone')
    await page.getByRole('textbox', { name: '本次要求', exact: true }).fill('Only run the owned marker script')
    if (githubForm) {
      await page.getByRole('textbox', { name: 'GitHub 仓库链接', exact: true }).fill(cloneRequest.github_url)
      await page.getByRole('textbox', { name: '克隆父目录', exact: true }).fill(cloneRequest.parent_directory)
    }
    await page.getByRole('button', { name: '校验启动配置', exact: true }).click()
    await expect(page.getByText(/配置校验通过/)).toBeVisible()
    await page.getByRole('button', { name: '发起流程', exact: true }).click()
    const dialog = page.getByRole('dialog')
    await expect(dialog).toContainText('Only run the owned marker script')
    if (githubForm) {
      await expect(dialog).toContainText('clone_request')
      await expect(dialog).toContainText(cloneRequest.github_url)
      await expect(dialog).toContainText(JSON.stringify(cloneRequest.parent_directory).slice(1, -1))
      expect(fs.existsSync(received)).toBe(false)
    }
    expect(requests).toEqual([])
    expect(fs.existsSync(marker)).toBe(false)
    await page.keyboard.press('Escape')
    await expect(dialog).toHaveCount(0)
    expect(requests).toEqual([])
    await page.getByRole('button', { name: '发起流程', exact: true }).click()
    await expect(dialog).toBeVisible()
    await page.setViewportSize({ width: 390, height: 844 })
    await page.screenshot({ path: info.outputPath('standalone-map-approval-mobile.png'), fullPage: true })
    const accepted = Promise.withResolvers<{ url: string; body: { kind: string; chat: { chatId: string; runId: string; conversationId: number } } }>()
    await page.route('**/api/workflow/launches/*/commit', async route => {
      const response = await route.fetch()
      accepted.resolve({ url: route.request().url(), body: await response.json() })
      await route.abort('connectionfailed')
    })
    await dialog.getByRole('button', { name: '批准本次操作', exact: true }).click()
    const committed = await accepted.promise
    const launch = committed.body
    expect(launch.kind).toBe('durable')
    await expect(dialog.getByRole('alert')).toContainText('未确认启动结果')
    await expect(dialog.getByRole('button', { name: '批准本次操作', exact: true })).toBeDisabled()
    await page.unroute('**/api/workflow/launches/*/commit')
    await dialog.getByRole('button', { name: '核实启动结果', exact: true }).click()
    await expect(page.getByRole('tab', { name: 'pi-durable', exact: true })).toHaveAttribute('aria-selected', 'true')
    await expect(page.getByText('MAP-FINISHED', { exact: true })).toBeVisible()
    await page.getByText('Map 调用 · 1', { exact: true }).click()
    await expect(page.getByRole('heading', { name: '独立 durable Map · 已结束', exact: true })).toBeVisible()
    expect(fs.readFileSync(marker, 'utf8')).toBe('once\n')
    expect(requests.length).toBeGreaterThan(0)
    if (githubForm) expect(JSON.parse(fs.readFileSync(received, 'utf8'))).toEqual(cloneRequest)
    for (const request of requests) {
      expect(request.tools?.some(tool => tool.function.name === 'run')).toBe(true)
      expect(request.tools?.some(tool => tool.function.name.startsWith('chief_'))).toBe(false)
    }
    expect((await (await page.request.get(server.baseURL + '/api/chief')).json()).current).toBeNull()
    expect((await (await page.request.get(server.baseURL + '/api/workflow/runs')).json()).runs.filter((run: { kind: string }) => run.kind === 'execution')).toEqual([])
    await page.screenshot({ path: info.outputPath('standalone-map-finished.png'), fullPage: true })
    const replay = await page.request.post(committed.url, { data: { approved: true } })
    expect(await replay.json()).toEqual(launch)
    expect(fs.readFileSync(marker, 'utf8')).toBe('once\n')
    await page.getByRole('button', { name: '释放会话', exact: true }).click()
    await expect(page.getByText('尚无打开的 pi-durable Chat。', { exact: true })).toBeVisible()
    await page.getByRole('tab', { name: '历史', exact: true }).click()
    await page.getByRole('button', { name: 'Resume [M]独立 durable Map', exact: true }).click()
    await expect(page.getByText('MAP-FINISHED', { exact: true })).toBeVisible()
    expect(fs.readFileSync(marker, 'utf8')).toBe('once\n')
    const reopened = await (await page.request.get(server.baseURL + '/api/chats/pi-durable')).json()
    expect(reopened.chats[0].chatId).toBe(launch.chat.chatId)
    expect(reopened.chats[0].conversationId).toBe(launch.chat.conversationId)
    await page.getByRole('button', { name: '释放会话', exact: true }).click()
    await expect(page.getByText('尚无打开的 pi-durable Chat。', { exact: true })).toBeVisible()
  } finally {
    await server.cleanup()
    await provider.close()
  }
})
