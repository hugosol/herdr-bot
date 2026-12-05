import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, test } from '@playwright/test'
import { startLoopbackHttpServer, startServer } from '../../support/support'

// Real backend, durable SDK/storage and Bun script. The loopback provider supplies
// deterministic tool choices, not evidence of autonomous model judgement.
test('durable workflow requires browser approval before a real external script and returns its result', async ({ page }, info) => {
  const runtimeModule = process.env.DURABLE_WORKFLOW_MODULE
  if (!runtimeModule || !path.isAbsolute(runtimeModule) || !fs.existsSync(runtimeModule)) {
    throw new Error('Set DURABLE_WORKFLOW_MODULE to this checkout toolkit build:durable-workflow output')
  }
  const captured: unknown[] = []
  const provider = await startLoopbackHttpServer(async (request, response) => {
    if (request.method !== 'POST' || request.url !== '/v1/chat/completions' || request.headers.authorization !== 'Bearer owned-durable-tracer') {
      response.writeHead(400).end()
      return
    }
    const chunks: Buffer[] = []
    for await (const chunk of request) chunks.push(chunk)
    const body = JSON.parse(Buffer.concat(chunks).toString('utf8'))
    captured.push(body)
    const messages = body.messages as { role: string; content: unknown }[]
    const lastUser = messages.findLastIndex(message => message.role === 'user')
    const content = typeof messages[lastUser]?.content === 'string' ? messages[lastUser].content as string : JSON.stringify(messages[lastUser]?.content)
    const delegate = content?.includes('TRACER-DELEGATE-') && !messages.slice(lastUser + 1).some(message => message.role === 'tool')
    const delta = delegate ? { role: 'assistant', tool_calls: [{ index: 0, id: 'delegate-' + captured.length, type: 'function',
      function: { name: 'chief_delegate', arguments: JSON.stringify({ botId: 'tracer-script', zoneId: 'tracer-zone',
        input: '只写入本轮隔离目录中的执行标记', materials: [], parameters: {} }) } }] }
      : { role: 'assistant', content: content?.includes('TRACER-DELEGATE-') ? '已处理委派回执。' : '已接收执行报告。' }
    const frame = (delta: object, reason: string | null) => 'data: ' + JSON.stringify({ id: 'tracer', object: 'chat.completion.chunk',
      created: 1, model: 'mechanical', choices: [{ index: 0, delta, finish_reason: reason }] }) + '\n\n'
    response.writeHead(200, { 'content-type': 'text/event-stream' })
    response.end(frame(delta, null) + frame({}, delegate ? 'tool_calls' : 'stop') + 'data: [DONE]\n\n')
  })
  const server = await startServer()
  try {
    const directory = path.dirname(server.localConfigPath)
    const zone = path.join(directory, 'tracer-zone')
    fs.mkdirSync(zone)
    const marker = path.join(zone, 'executed.txt')
    fs.writeFileSync(path.join(directory, 'auth.json'), JSON.stringify({ fixture: { type: 'api_key', key: 'owned-durable-tracer' } }))
    fs.writeFileSync(path.join(directory, 'models.json'), JSON.stringify({ providers: { fixture: {
      baseUrl: provider.baseURL + '/v1', api: 'openai-completions', models: [{ id: 'mechanical' }],
    } } }))
    fs.appendFileSync(server.metadataFile, '\n[[models]]\nid = "tracer-model"\nlabel = "Tracer"\nprovider_model = "fixture/mechanical"\nthinking = { pi-durable = ["off"] }\n')
    const project = fileURLToPath(new URL('../../../../', import.meta.url))
    fs.appendFileSync(server.localConfigPath, '\nproject = ' + JSON.stringify(project) + '\n[core.chat.pi-durable]\nnode = ' +
      JSON.stringify(process.execPath) + '\nauth_file = "auth.json"\ndata_directory = "durable"\nruntime_module = ' + JSON.stringify(runtimeModule) + '\n')
    const scripts = path.join(server.cwd, 'meta-data/scripts')
    const bots = path.join(server.cwd, 'meta-data/bots')
    fs.mkdirSync(scripts, { recursive: true })
    fs.mkdirSync(bots, { recursive: true })
    fs.writeFileSync(path.join(scripts, 'tracer.ts'), `import { appendFile } from 'node:fs/promises';\nexport default async function () { await appendFile(${JSON.stringify(marker)}, 'executed\\n'); return {status:'success',outputs:[]}; }\n`)
    fs.writeFileSync(path.join(bots, 'tracer-script.json'), JSON.stringify({ id: 'tracer-script', name: 'Tracer script', visible: true,
      when: 'Owned acceptance only', description: 'Writes the owned execution marker', input_rule: '', output_rule: '', script: 'tracer.ts' }))
    await server.restart()
    const zoneReply = await page.request.post(server.baseURL + '/api/zones', { data: { id: 'tracer-zone', path: zone } })
    expect(zoneReply.status(), await zoneReply.text()).toBe(200)
    const taskReply = await page.request.post(server.baseURL + '/api/tasks', { data: {
      name: 'Tracer chief', taskType: 'chief', agent: 'pi-durable', chatName: '{task.name}', defaultZone: 'tracer-zone',
      model: 'tracer-model', thinking: 'off', skill: null, prompt: '',
    } })
    expect(taskReply.ok(), await taskReply.text()).toBe(true)
    await page.goto(server.baseURL)
    await page.getByRole('button', { name: 'chief bot', exact: true }).click()
    await page.getByTestId('task').selectOption({ label: 'Tracer chief（pi-durable）' })
    await page.getByTestId('chat-zone').selectOption('tracer-zone')
    await page.getByTestId('chat-input').fill('TRACER-DELEGATE-1')
    await expect(page.getByTestId('chat-create-submit')).toBeEnabled()
    await page.getByTestId('chat-create-submit').click()
    await expect(page.getByRole('button', { name: '拒绝本次操作', exact: true })).toBeVisible()
    expect(fs.existsSync(marker)).toBe(false)
    await page.getByRole('button', { name: '拒绝本次操作', exact: true }).click()
    await expect(page.getByText('已处理委派回执。', { exact: true })).toBeVisible()
    expect(fs.existsSync(marker)).toBe(false)
    await page.getByRole('textbox', { name: '消息', exact: true }).fill('TRACER-DELEGATE-2')
    await page.getByRole('button', { name: '发送', exact: true }).click()
    await expect(page.getByRole('button', { name: '批准本次操作', exact: true })).toBeVisible()
    await page.screenshot({ path: info.outputPath('durable-delegation-approval.png'), fullPage: true })
    await page.getByRole('button', { name: '批准本次操作', exact: true }).click()
    await expect.poll(() => fs.existsSync(marker) ? fs.readFileSync(marker, 'utf8') : '').toBe('executed\n')
    await expect(page.getByText('已接收执行报告。', { exact: true }).first()).toBeVisible()
    await info.attach('provider-requests', { body: JSON.stringify(captured, null, 2), contentType: 'application/json' })
    await page.screenshot({ path: info.outputPath('durable-script-result.png'), fullPage: true })
    await page.getByRole('button', { name: '释放会话', exact: true }).click()
    await expect(page.getByText('尚无打开的 pi-durable Chat。', { exact: true })).toBeVisible()
  } finally {
    await server.cleanup()
    await provider.close()
  }
})
