import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, test, type APIResponse, type Locator } from '@playwright/test'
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
export default async ({ input, dock }) => {
  if (input === 'silent') return { status: 'success' };
  const marker = 'preview-out-' + input;
  const wait = async name => {
    while (!(await Bun.file(join(dock, input + '-' + name)).exists())) await Bun.sleep(20);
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
    const dock = path.join(directory, 'preview-dock')
    fs.mkdirSync(dock)
    const gate = (mode: Mode, step: string) => fs.writeFileSync(path.join(dock, `${mode}-${step}`), '')
    const definitions = path.join(server.cwd, 'meta-data')
    for (const folder of ['scripts', 'bots', 'workflow-maps']) fs.mkdirSync(path.join(definitions, folder), { recursive: true })
    fs.writeFileSync(path.join(definitions, 'scripts', 'preview.ts'), source)
    fs.writeFileSync(path.join(definitions, 'bots', 'preview.json'), JSON.stringify({ id: 'preview', name: 'Preview Script Bot',
      when: '', description: '', input_rule: '', output_rule: '', script: 'preview.ts' }))
    for (const mode of modes) fs.writeFileSync(path.join(definitions, 'workflow-maps', `${mode}.json`), JSON.stringify({
      title: mapName(mode), description: '', variables: [], nodes: { work: { title: 'Work', bot_id: 'preview', input_message: '', dock: 'preview-dock',
        blocked_by: [], auto_approved: true } },
    }))
    fs.writeFileSync(path.join(directory, 'auth.json'), JSON.stringify({ fixture: { type: 'api_key', key: fixtureKey } }))
    fs.writeFileSync(path.join(directory, 'models.json'), JSON.stringify({ providers: { fixture: {
      baseUrl: provider.baseURL + '/v1', api: 'openai-completions', models: [{ id: 'mechanical' }],
    } } }))
    fs.appendFileSync(server.metadataFile, '\n[[models]]\nid = "script-preview"\nlabel = "Preview fixture model"\nprovider_model = "fixture/mechanical"\nthinking = { pi-durable = ["off"] }\n')
    fs.appendFileSync(server.localConfigPath, '\nproject = ' + JSON.stringify(project) +
      '\n[core.agent.pi-durable]' +
      '\nauth_file = "auth.json"\n[core.agent.pi-durable.native_workflow]\nmodule = ' + JSON.stringify(bundle) + '\n')
    await server.restart()
    await json(await page.request.post(endpoint + '/api/docks', { data: { id: 'preview-dock', path: dock } }))
    const task = await json(await page.request.post(endpoint + '/api/tasks', { data: { name: 'Preview manager', taskType: 'manager', harness: 'pi-durable',
      model: 'script-preview', thinking: 'off', skill: null, prompt: '' } }))
    const managerTaskId = task.tasks.find((entry: { name: string }) => entry.name === 'Preview manager').id
    async function launch(mode: Mode) {
      const { previewId } = await json(await page.request.post(`${endpoint}/api/scheduler/maps/${mode}.json/launch-preview`, {
        data: { managerTaskId, dock: 'preview-dock', userInput: mode },
      }))
      const { agent } = await json(await page.request.post(`${endpoint}/api/workflow/launches/${previewId}/commit`, { data: { approved: true } }))
      return agent as { agentId: string; name: string }
    }
    const [success, failure] = await Promise.all([launch('success'), launch('failure')])
    await page.goto(endpoint)
    const consoleTab = page.getByRole('tab', { name: 'console', exact: true })
    await consoleTab.click()
    async function select(agent: { name: string }) {
      await page.getByRole('tab', { name: agent.name, exact: true }).click()
      return page.getByRole('tabpanel', { name: agent.name, exact: true })
    }
    const previewIn = (scope: Locator) => scope.getByRole('region', { name: '脚本输出预览', exact: true })
    async function revealTools(panel: Locator, transcript: Locator) {
      const show = panel.getByRole('button', { name: '显示工具详情', exact: true })
      await expect(show).toBeVisible()
      const dispatch = transcript.locator('summary').filter({ hasText: /dispatch.*done/ })
      await expect(dispatch).toBeHidden()
      await expect(previewIn(transcript)).toBeHidden()
      await show.click()
      await expect(panel.getByRole('button', { name: '隐藏工具详情', exact: true })).toBeVisible()
      await expect(dispatch).toBeVisible()
      await expect(transcript.getByRole('region', { name: '工具详情' })).toHaveCount(0)
    }
    async function openPreviews(panel: Locator) {
      const transcript = panel.getByRole('region', { name: '对话阅读区', exact: true })
      const details = panel.getByRole('region', { name: '执行详情', exact: true })
      const work = details.getByLabel(/^节点 Work work /)
      await expect(work).toContainText('Work')
      const node = details.getByRole('group', { name: '节点 work 的详情', exact: true })
      // Failed attempts may already be expanded when Resume restores the Map.
      if (!await node.isVisible()) await work.click()
      await expect(node).toContainText('Script')
      await expect(previewIn(node)).toBeVisible()
      await revealTools(panel, transcript)
      return [previewIn(transcript), previewIn(node)]
    }
    async function expectOutput(previews: Locator[], status: string, output: string) {
      for (const preview of previews) {
        await expect(preview).toContainText(status)
        await expect.poll(() => preview.locator('pre').textContent()).toBe(output)
      }
    }
    const lastLines = (mode: Mode, tail: string) => ['three', 'four', 'stderr'].map(line => `${marker}${mode}-${line}`).concat('界'.repeat(169) + '…', `${marker}${mode}-${tail}`).join('\n')
    async function followScript(panel: Locator, mode: Mode) {
      const previews = await openPreviews(panel)
      const lines = (...names: string[]) => names.map(line => `${marker}${mode}-${line}`).join('\n')
      await expectOutput(previews, '正在跟踪', lines('older', 'one', 'two', 'three', 'four'))
      gate(mode, 'stderr')
      await expectOutput(previews, '正在跟踪', lines('one', 'two', 'three', 'four', 'stderr'))
      gate(mode, 'partial')
      await expectOutput(previews, '正在跟踪', lastLines(mode, 'partial'))
      return previews
    }
    const successPreviews = await followScript(await select(success), 'success')
    await page.context().setOffline(true)
    try {
      await expectOutput(successPreviews, '无法读取脚本输出预览', lastLines('success', 'partial'))
      for (const preview of successPreviews) await expect(preview).not.toContainText('正在跟踪')
    } finally { await page.context().setOffline(false) }
    await expectOutput(successPreviews, '正在跟踪', lastLines('success', 'partial'))
    for (const preview of successPreviews) await preview.scrollIntoViewIfNeeded()
    for (const preview of successPreviews) await expect(preview).toBeInViewport({ ratio: 0.99 })
    await page.screenshot({ path: info.outputPath('script-preview-live.png'), fullPage: true })

    const failurePanel = await select(failure)
    const failurePreviews = await followScript(failurePanel, 'failure')
    gate('success', 'finish')
    gate('failure', 'finish')
    await expectOutput(failurePreviews, '执行已结束', lastLines('failure', 'partial-done'))
    await expect(failurePanel.getByText('Collected business outcome.', { exact: true })).toBeVisible()
    const failed = await json(await page.request.get(`${endpoint}/api/agents/console/${failure.agentId}`))
    expect(failed.workflow.calls[0].nodes[0].status).toBe('failed')
    await expect(failurePanel.getByRole('button', { name: '1 失败', exact: true })).toBeVisible()
    await expect(failurePanel.getByLabel('节点 Work work 执行失败', { exact: true })).toBeVisible()
    expect(JSON.stringify(failed.workflow)).toContain('fixture-script-failure')
    expect(JSON.stringify(failed.workflow)).not.toContain(marker)
    const returned = await select(success)
    await expect(returned.getByRole('button', { name: '显示工具详情', exact: true })).toBeVisible()
    await expect(successPreviews[0]).toBeHidden()
    await page.reload()
    await consoleTab.click()
    await expectOutput(await openPreviews(await select(success)), '执行已结束', lastLines('success', 'partial-done'))

    const [silent, crash, terminated] = await Promise.all([launch('silent'), launch('crash'), launch('terminated')])
    await page.reload()
    await consoleTab.click()
    const silentPanel = await select(silent)
    await expect(silentPanel.getByText('Collected business outcome.', { exact: true })).toBeVisible()
    for (const preview of await openPreviews(silentPanel)) await expect(preview).toContainText('无已保存的输出预览')
    const terminatedPanel = await select(terminated)
    const terminatedPreviews = await followScript(terminatedPanel, 'terminated')
    gate('terminated', 'finish')
    await expectOutput(terminatedPreviews, '执行已结束', lastLines('terminated', 'partial-done'))
    await expect(terminatedPanel.getByText('Collected business outcome.', { exact: true })).toBeVisible()
    const crashPreviews = await openPreviews(await select(crash))
    await expectOutput(crashPreviews, '正在跟踪', `${marker}crash-last-saved`)
    await server.restart()
    await page.reload()
    await consoleTab.click()
    async function resumePreviews(agent: { name: string }) {
      await page.getByRole('tab', { name: '历史', exact: true }).click()
      const history = page.getByRole('region', { name: 'Console 历史' })
      await history.getByRole('button', { name: `Resume ${agent.name}`, exact: true }).click()
      const panel = page.getByRole('tabpanel', { name: agent.name, exact: true })
      await expect(panel).toBeVisible()
      return openPreviews(panel)
    }
    const saved = await resumePreviews(crash)
    await expectOutput(saved, '跟踪已中断', `${marker}crash-last-saved`)
    for (const preview of saved) await expect(preview).not.toContainText('正在跟踪')
    for (const preview of await resumePreviews(silent)) {
      await expect(preview).toHaveText(/无已保存的输出预览/)
      await expect(preview).toHaveCount(1)
    }
    await expectOutput(await resumePreviews(terminated), '执行已结束', lastLines('terminated', 'partial-done'))
    await expectOutput(await resumePreviews(success), '执行已结束', lastLines('success', 'partial-done'))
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
