import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, test, type APIResponse } from '@playwright/test'
import { startLoopbackHttpServer, startServer, type E2EServer } from '../../support/support'

const modes = ['success', 'failure', 'silent', 'crash', 'terminated'] as const
type Mode = typeof modes[number]
const fixtureKey = 'owned-script-preview'
const marker = 'preview-out-'
const mapName = (mode: Mode) => `Script preview ${mode}`
const project = fileURLToPath(new URL('../../../../', import.meta.url))

const source = String.raw`
import { join } from 'node:path';
function write(stream, text) {
  const { promise, resolve, reject } = Promise.withResolvers();
  stream.write(text, error => error ? reject(error) : resolve());
  return promise;
}
export default async ({ input, zone }) => {
  if (input === 'silent') return { status: 'success' };
  const marker = 'preview-out-' + input;
  const wait = async name => {
    while (!(await Bun.file(join(zone, input + '-' + name)).exists())) await Bun.sleep(20);
  };
  if (input === 'crash') {
    await write(process.stderr, marker + '-last-saved');
    await wait('finish');
    return { status: 'success' };
  }
  await write(process.stdout, ['old', 'older', 'one', 'two', 'three', 'four'].map(line => marker + '-' + line + '\n').join(''));
  await wait('stderr');
  await write(process.stderr, '\x1b[31m' + marker + '-stderr\x1b[0m\n');
  await wait('partial');
  await write(process.stdout, '界'.repeat(180) + '\n' + marker + '-partial');
  await wait('finish');
  await write(process.stdout, '-done');
  if (input === 'terminated') process.kill(process.pid, 'SIGTERM');
  return input === 'failure' ? { status: 'failure', failure: { code: 'fixture-script-failure' } } : { status: 'success' };
};
`

async function json(response: APIResponse) {
  const text = await response.text()
  expect(response.ok(), text).toBe(true)
  return JSON.parse(text)
}

test('shows bounded live Script Bot output and recovers saved previews without exposing logs to the model', async ({ page }, info) => {
  const bundle = process.env.NATIVE_WORKFLOW_MODULE
  if (!bundle || !path.isAbsolute(bundle) || !fs.existsSync(bundle)) throw new Error('Set NATIVE_WORKFLOW_MODULE to the candidate bundle')
  const requests: string[] = []
  const provider = await startLoopbackHttpServer(async (request, response) => {
    if (request.method !== 'POST' || request.url !== '/v1/chat/completions' || request.headers.authorization !== `Bearer ${fixtureKey}`) {
      response.writeHead(400).end()
      return
    }
    const chunks: Buffer[] = []
    for await (const chunk of request) chunks.push(chunk)
    const body = Buffer.concat(chunks).toString('utf8')
    requests.push(body)
    const { messages } = JSON.parse(body) as { messages: { tool_calls?: unknown[] }[] }
    const count = messages.reduce((sum, message) => sum + (message.tool_calls?.length ?? 0), 0)
    const command = count === 0 ? { name: 'run', args: { action: 'dispatch', nodeId: 'work' } }
      : count === 1 ? { name: 'collect', args: {} } : undefined
    const delta = command ? { role: 'assistant', tool_calls: [{ index: 0, id: `preview-${count}`, type: 'function',
      function: { name: command.name, arguments: JSON.stringify(command.args) } }] }
      : { role: 'assistant', content: 'Collected business outcome.' }
    const frame = (value: object, reason: string | null) => 'data: ' + JSON.stringify({ id: 'script-preview', object: 'chat.completion.chunk',
      created: 1, model: 'mechanical', choices: [{ index: 0, delta: value, finish_reason: reason }] }) + '\n\n'
    response.writeHead(200, { 'content-type': 'text/event-stream' })
    response.end(frame(delta, null) + frame({}, command ? 'tool_calls' : 'stop') + 'data: [DONE]\n\n')
  })
  let server: E2EServer | undefined
  try {
    server = await startServer({ herdr: {} })
    const endpoint = server.baseURL
    const directory = path.dirname(server.localConfigPath)
    const zone = path.join(directory, 'preview-zone')
    fs.mkdirSync(zone)
    const gate = (mode: Mode, step: string) => fs.writeFileSync(path.join(zone, `${mode}-${step}`), '')
    const definitions = path.join(server.cwd, 'meta-data')
    for (const folder of ['scripts', 'bots', 'workflow-maps']) fs.mkdirSync(path.join(definitions, folder), { recursive: true })
    fs.writeFileSync(path.join(definitions, 'scripts', 'preview.ts'), source)
    fs.writeFileSync(path.join(definitions, 'bots', 'preview.json'), JSON.stringify({ id: 'preview', name: 'Preview Script Bot',
      when: '', description: '', input_rule: '', output_rule: '', script: 'preview.ts' }))
    for (const mode of modes) fs.writeFileSync(path.join(definitions, 'workflow-maps', `${mode}.json`), JSON.stringify({
      title: mapName(mode), description: '', nodes: { work: { title: 'Work', bot_id: 'preview', input: '', zone: 'preview-zone',
        blocked_by: [], auto_approved: true } },
    }))
    fs.writeFileSync(path.join(directory, 'auth.json'), JSON.stringify({ fixture: { type: 'api_key', key: fixtureKey } }))
    fs.writeFileSync(path.join(directory, 'models.json'), JSON.stringify({ providers: { fixture: {
      baseUrl: provider.baseURL + '/v1', api: 'openai-completions', models: [{ id: 'mechanical' }],
    } } }))
    fs.appendFileSync(server.metadataFile, '\n[[models]]\nid = "script-preview"\nlabel = "Preview fixture model"\nprovider_model = "fixture/mechanical"\nthinking = { pi-durable = ["off"] }\n')
    fs.appendFileSync(server.localConfigPath, '\nproject = ' + JSON.stringify(project) +
      '\n[core.chat.pi-durable]\nnode = ' + JSON.stringify(process.execPath) +
      '\nauth_file = "auth.json"\ndata_directory = "native-durable"\nnative_workflow = { module = ' + JSON.stringify(bundle) + ' }\n')
    await server.restart()
    await json(await page.request.post(endpoint + '/api/zones', { data: { id: 'preview-zone', path: zone } }))
    const task = await json(await page.request.post(endpoint + '/api/tasks', { data: { name: 'Preview manager', taskType: 'manager', agent: 'pi-durable',
      chatName: '{task.name}', model: 'script-preview', thinking: 'off', skill: null, prompt: '' } }))
    const managerTaskId = task.tasks.find((entry: { name: string }) => entry.name === 'Preview manager').id
    async function launch(mode: Mode) {
      const { previewId } = await json(await page.request.post(`${endpoint}/api/scheduler/maps/${mode}.json/launch-preview`, {
        data: { managerTaskId, zone: 'preview-zone', userInput: mode },
      }))
      const { chat } = await json(await page.request.post(`${endpoint}/api/workflow/launches/${previewId}/commit`, { data: { approved: true } }))
      return chat as { chatId: string; name: string }
    }
    const [success, failure] = await Promise.all([launch('success'), launch('failure')])
    await page.goto(endpoint + '?layout=expanded')
    const enterOrchestrate = () => page.getByRole('tab', { name: 'orchestrate', exact: true }).click()
    await enterOrchestrate()
    async function select(chat: { name: string }) {
      await page.getByRole('tab', { name: chat.name, exact: true }).click()
      return page.getByRole('tabpanel', { name: chat.name, exact: true })
    }
    const successPanel = await select(success)
    const successPreview = successPanel.getByRole('region', { name: '脚本输出预览', exact: true })
    await expect(successPreview).toContainText(`${marker}success-four`)
    await expect(successPanel.getByRole('region', { name: '工具详情' })).toHaveCount(0)
    await expect(successPanel.locator('summary').filter({ hasText: /dispatch.*done/ })).toBeVisible()
    gate('success', 'stderr')
    await expect(successPreview).toContainText(`${marker}success-stderr`)
    gate('success', 'partial')
    const lastLines = (mode: Mode, tail: string) => ['three', 'four', 'stderr'].map(line => `${marker}${mode}-${line}`).concat('界'.repeat(169) + '…', `${marker}${mode}-${tail}`).join('\n')
    await expect.poll(() => successPreview.locator('pre').textContent()).toBe(lastLines('success', 'partial'))
    await expect(successPreview).toContainText('正在跟踪')
    await page.context().setOffline(true)
    try {
      await expect(successPreview).toContainText('无法读取脚本输出预览')
      await expect(successPreview).not.toContainText('正在跟踪')
    } finally { await page.context().setOffline(false) }
    await expect(successPreview).toContainText('正在跟踪')
    await expect.poll(() => successPreview.locator('pre').textContent()).toBe(lastLines('success', 'partial'))
    await page.screenshot({ path: info.outputPath('script-preview-live.png'), fullPage: true })

    const failurePanel = await select(failure)
    const failurePreview = failurePanel.getByRole('region', { name: '脚本输出预览', exact: true })
    await expect(failurePreview).toContainText(`${marker}failure-four`)
    await expect(failurePreview).not.toContainText(`${marker}success`)
    gate('failure', 'stderr')
    await expect(failurePreview).toContainText(`${marker}failure-stderr`)
    gate('failure', 'partial')
    await expect.poll(() => failurePreview.locator('pre').textContent()).toBe(lastLines('failure', 'partial'))
    gate('success', 'finish')
    gate('failure', 'finish')
    await expect(failurePreview).toContainText('执行已结束')
    await expect.poll(() => failurePreview.locator('pre').textContent()).toBe(lastLines('failure', 'partial-done'))
    await expect(failurePanel.getByText('Collected business outcome.', { exact: true })).toBeVisible()
    const failed = await json(await page.request.get(`${endpoint}/api/chats/orchestrate/${failure.chatId}`))
    expect(JSON.stringify(failed.workflow)).toContain('fixture-script-failure')
    expect(JSON.stringify(failed.workflow)).not.toContain(marker)
    await page.reload()
    await enterOrchestrate()
    await select(success)
    await expect(successPreview).toContainText('执行已结束')
    await expect.poll(() => successPreview.locator('pre').textContent()).toBe(lastLines('success', 'partial-done'))

    const [silent, crash, terminated] = await Promise.all([launch('silent'), launch('crash'), launch('terminated')])
    await page.reload()
    await enterOrchestrate()
    const silentPanel = await select(silent)
    await expect(silentPanel.getByText('Collected business outcome.', { exact: true })).toBeVisible()
    const terminatedPanel = await select(terminated)
    const terminatedPreview = terminatedPanel.getByRole('region', { name: '脚本输出预览', exact: true })
    await expect(terminatedPreview).toContainText(`${marker}terminated-four`)
    gate('terminated', 'stderr')
    await expect(terminatedPreview).toContainText(`${marker}terminated-stderr`)
    gate('terminated', 'partial')
    await expect.poll(() => terminatedPreview.locator('pre').textContent()).toBe(lastLines('terminated', 'partial'))
    gate('terminated', 'finish')
    await expect(terminatedPreview).toContainText('执行已结束')
    await expect.poll(() => terminatedPreview.locator('pre').textContent()).toBe(lastLines('terminated', 'partial-done'))
    await expect(terminatedPanel.getByText('Collected business outcome.', { exact: true })).toBeVisible()
    const crashPanel = await select(crash)
    await expect(crashPanel.getByRole('region', { name: '脚本输出预览', exact: true })).toContainText(`${marker}crash-last-saved`)
    await expect(crashPanel.locator('summary').filter({ hasText: /dispatch.*done/ })).toBeVisible()
    await server.restart()
    await page.reload()
    await enterOrchestrate()
    await page.getByRole('tab', { name: '历史', exact: true }).click()
    async function history(chat: { name: string }) {
      await page.getByRole('button', { name: chat.name, exact: true }).click()
      return page.getByRole('article', { name: `${chat.name} 的历史正文` })
    }
    const crashed = await history(crash)
    const saved = crashed.getByRole('region', { name: '脚本输出预览', exact: true })
    await expect(saved).toContainText('跟踪已中断')
    await expect(saved).not.toContainText('正在跟踪')
    await expect(saved.locator('pre')).toHaveText(`${marker}crash-last-saved`)
    const withoutOutput = await history(silent)
    await expect(withoutOutput.getByRole('region', { name: '脚本输出预览', exact: true })).toHaveText(/无已保存的输出预览/)
    await expect(withoutOutput.getByRole('region', { name: '脚本输出预览', exact: true })).toHaveCount(1)
    const terminatedHistory = await history(terminated)
    await expect.poll(() => terminatedHistory.getByRole('region', { name: '脚本输出预览', exact: true }).locator('pre').textContent()).toBe(lastLines('terminated', 'partial-done'))
    const succeeded = await history(success)
    await expect.poll(() => succeeded.getByRole('region', { name: '脚本输出预览', exact: true }).locator('pre').textContent()).toBe(lastLines('success', 'partial-done'))
    expect(requests.some(body => body.includes('fixture-script-failure'))).toBe(true)
    expect(requests.join('\n')).not.toContain(marker)
    expect(requests.join('\n')).not.toContain('界界界界')
  } finally {
    try {
      if (server) {
        await info.attach('backend-log', { body: server.diagnostics(), contentType: 'text/plain' })
        await server.cleanup()
      }
    } finally { await provider.close() }
  }
})
