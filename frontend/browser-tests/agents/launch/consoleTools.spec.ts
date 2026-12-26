import { spawn } from 'node:child_process'
import { once } from 'node:events'
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, test } from '@playwright/test'
import { startLoopbackHttpServer, startServer } from '../../support/support'
import { jsonPost, selectAgentOption } from '../../support/ui'

const AGENTS = '/api/agents/console'
const FIXTURE_KEY = 'owned-browser-tools-key'
const WRITE = 'page-write-prefix\n' + 'w'.repeat(8500) + '\npage-write-tail\n'
const OLD = 'page-replacement-old-hidden'
const NEW = 'page-replacement-new-hidden'
const READ = 'page-read-result-hidden'
const STDOUT = 'page-stdout-hidden'
const STDERR = 'page-stderr-hidden'
const COMMAND = 'cat stdout.txt | tee ../effect.txt; cat stderr.txt >&2\n' +
  'read p </proc/$$/winpid; echo "$p" > bash.pid\nwhile [ ! -f gate ]; do sleep .05; done'

function completion(delta: object, reason: string) {
  const frame = (chunk: object, finish: string | null) => 'data: ' + JSON.stringify({
    id: 'tools-browser', object: 'chat.completion.chunk', created: 1, model: 'mechanical',
    choices: [{ index: 0, delta: chunk, finish_reason: finish }],
  }) + '\n\n'
  return frame(delta, null) + frame({}, reason) + 'data: [DONE]\n\n'
}

async function holdProcess(pid: number) {
  expect(Number.isSafeInteger(pid) && pid > 0).toBe(true)
  const command = `$ErrorActionPreference='Stop'; $p=[Diagnostics.Process]::GetProcessById(${pid}); ` +
    "$null=$p.Handle; [Console]::WriteLine('held'); $null=[Console]::ReadLine(); if (!$p.WaitForExit(8000)) { exit 1 }"
  const observer = spawn('powershell.exe', ['-NoProfile', '-Command', command], { windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'] })
  const finished = once(observer, 'close')
  const ready = await Promise.race([once(observer.stdout, 'data'), finished])
  expect(String(ready[0]).trim(), `pre-acquired process handle for ${pid}`).toBe('held')
  return async () => {
    observer.stdin.end()
    const [code] = await finished
    expect(code, `pre-acquired process handle ${pid} must signal`).toBe(0)
  }
}

test('console:tools displays compact real tool calls with expandable parameters in the packaged page', async ({ page }, testInfo) => {
  // S1/S2/S3: no injected page frames. A gated Bash gives time to see the
  // very same row advance on the real EventSource; bytes are checked on disk.
  const calls = [
    ['read', { path: 'source.txt', offset: 2, limit: 1 }],
    ['write', { path: 'left/same.txt', content: WRITE }],
    ['edit', { path: 'right/same.txt', edits: [{ oldText: OLD, newText: NEW }] }],
    ['bash', { command: COMMAND, timeout: 10 }],
    ['read', { path: 'missing.txt' }],
  ] as const
  let requests = 0
  const provider = await startLoopbackHttpServer(async (request, response) => {
    if (request.method !== 'POST' || request.url !== '/v1/chat/completions' || request.headers.authorization !== 'Bearer ' + FIXTURE_KEY) {
      response.writeHead(400).end()
      return
    }
    for await (const _ of request) { /* Drain request before sending the fixture response. */ }
    const round = requests++
    if (round > 1) { response.writeHead(400).end(); return }
    const body = round === 0
      ? completion({ role: 'assistant', tool_calls: calls.map(([name, args], index) => ({
        index, id: `owned-tool-${index}`, type: 'function', function: { name, arguments: JSON.stringify(args) },
      })) }, 'tool_calls')
      : completion({ role: 'assistant', content: 'Controlled browser turn finished.' }, 'stop')
    response.writeHead(200, { 'content-type': 'text/event-stream' }).end(body)
  })
  try {
    const server = await startServer()
    const held: (() => Promise<void>)[] = []
    try {
      const directory = path.dirname(server.localConfigPath)
      const dock = path.join(directory, 'dock')
      for (const side of ['left', 'right']) fs.mkdirSync(path.join(dock, side), { recursive: true })
      fs.writeFileSync(path.join(dock, 'source.txt'), `skip\n${READ}\nstop\n`)
      fs.writeFileSync(path.join(dock, 'right/same.txt'), `keep\n${OLD}\n`)
      fs.writeFileSync(path.join(dock, 'stdout.txt'), STDOUT)
      fs.writeFileSync(path.join(dock, 'stderr.txt'), STDERR)
      fs.writeFileSync(path.join(directory, 'auth.json'), JSON.stringify({ fixture: { type: 'api_key', key: FIXTURE_KEY } }))
      fs.writeFileSync(path.join(directory, 'models.json'), JSON.stringify({ providers: { fixture: {
        baseUrl: provider.baseURL + '/v1', api: 'openai-completions', models: [{ id: 'mechanical' }],
      } } }))
      const project = fileURLToPath(new URL('../../../../', import.meta.url))
      fs.appendFileSync(server.localConfigPath, '\nproject = ' + JSON.stringify(project) + '\n[core.agent.pi-durable]' + "\nauth_file = 'auth.json'\n")
      fs.writeFileSync(server.metadataFile, fs.readFileSync(server.metadataFile, 'utf8').replace('openai-codex/gpt-6.2-sol', 'fixture/mechanical'))
      await server.restart()
      await jsonPost(server.baseURL, '/api/docks', { id: 'tools-dock', path: dock })
      await jsonPost(server.baseURL, '/api/tasks', {
        name: 'Owned tools', harness: 'pi-durable', defaultDock: 'tools-dock',
        model: 'gpt-6.2-sol', thinking: 'medium', skill: null, prompt: '',
      })
      const { tasks } = await server.getTasks()
      await page.goto(server.baseURL)
      await page.getByRole('tab', { name: 'console', exact: true }).click()
      await page.getByRole('button', { name: '发起 Agent' }).click()
      const dialog = page.getByTestId('agent-launch-dialog')
      await selectAgentOption(dialog.getByTestId('task'), tasks.find(task => task.name === 'Owned tools')!.id)
      const receipt = page.waitForResponse(reply => reply.url() === server.baseURL + AGENTS && reply.request().method() === 'POST')
      await dialog.getByTestId('agent-launch-submit').click()
      const launch = await receipt
      expect(launch.status(), await launch.text()).toBe(201)
      const { pid, name } = await launch.json()
      held.push(await holdProcess(pid))
      expect(name).toMatch(/^Agent · [0-9a-f]{6}$/)
      const panel = page.getByRole('tabpanel', { name, exact: true })
      await panel.getByRole('textbox', { name: '消息' }).fill('Run the fixed file operations.')
      await panel.getByRole('button', { name: '发送' }).click()
      const transcript = panel.getByRole('list', { name: '对话正文' })
      const showTools = panel.getByRole('button', { name: '显示工具详情', exact: true })
      await expect(showTools).toBeVisible()
      await expect(transcript.locator('summary:visible')).toHaveCount(0)
      await showTools.click()
      const bash = transcript.getByRole('listitem').filter({ has: page.getByText('bash', { exact: true }) })
      await expect(bash.getByText('running', { exact: true })).toBeVisible()
      await expect.poll(() => {
        const file = path.join(dock, 'bash.pid')
        return fs.existsSync(file) ? fs.readFileSync(file, 'utf8') : ''
      }, { timeout: 3000 }).toMatch(/^\d+\r?\n$/)
      held.push(await holdProcess(Number(fs.readFileSync(path.join(dock, 'bash.pid'), 'utf8'))))
      await expect(bash.locator('code')).toHaveText(/^cat stdout\.txt \| tee \.\.\/effect\.txt; cat stderr\.txt >&2 read p .*sleep \.05; done$/)
      const running = testInfo.outputPath('tools-running.png')
      await page.screenshot({ path: running })
      await testInfo.attach('tools-running', { path: running, contentType: 'image/png' })
      fs.writeFileSync(path.join(dock, 'gate'), 'go')
      await expect(transcript.getByText('Controlled browser turn finished.')).toBeVisible()
      await expect(bash.getByText('done', { exact: true })).toBeVisible()
      await expect(transcript.getByText('done', { exact: true })).toHaveCount(5)
      const read = transcript.getByRole('listitem').filter({ has: page.getByText('source.txt', { exact: true }) })
      await read.locator('summary').click()
      await expect(read.getByRole('region', { name: '参数', exact: true })).toContainText('"offset":2,"limit":1')
      await expect(read.getByRole('region', { name: '结果', exact: true })).toContainText(READ)
      const write = transcript.getByRole('listitem').filter({ has: page.getByText('left/same.txt', { exact: true }) })
      await write.locator('summary').click()
      const writeArgs = write.getByRole('region', { name: '参数', exact: true })
      await expect(writeArgs).toContainText('page-write-prefix')
      await expect(writeArgs).toContainText('已截断')
      expect((await writeArgs.locator('pre').textContent())?.length).toBe(8000)
      await expect(writeArgs).not.toContainText('page-write-tail')
      const edit = transcript.getByRole('listitem').filter({ has: page.getByText('right/same.txt', { exact: true }) })
      await edit.locator('summary').click()
      await expect(edit.getByRole('region', { name: '参数', exact: true })).toContainText(OLD)
      await expect(edit.getByRole('region', { name: '参数', exact: true })).toContainText(NEW)
      const missing = transcript.getByRole('listitem').filter({ has: page.getByText('missing.txt', { exact: true }) })
      await expect(missing.getByText('错误', { exact: true })).toBeVisible()
      await missing.locator('summary').click()
      await expect(missing.getByRole('region', { name: '错误详情', exact: true })).toContainText('missing.txt')
      await bash.locator('summary').click()
      await expect(bash.getByRole('region', { name: '参数', exact: true })).toContainText('"timeout":10')
      await expect(bash.getByRole('region', { name: '结果', exact: true })).toContainText(STDOUT)
      await expect(bash.getByRole('region', { name: '结果', exact: true })).toContainText(STDERR)
      expect(fs.readFileSync(path.join(dock, 'left/same.txt'), 'utf8')).toBe(WRITE)
      expect(fs.readFileSync(path.join(dock, 'right/same.txt'), 'utf8')).toBe(`keep\n${NEW}\n`)
      expect(fs.readFileSync(path.join(directory, 'effect.txt'), 'utf8')).toBe(STDOUT)
      await page.setViewportSize({ width: 460, height: 900 })
      const geometry = await bash.evaluate(row => {
        const command = row.querySelector('code')!
        const summary = row.querySelector('summary')!
        const line = summary.getBoundingClientRect()
        return {
          clipped: command.scrollWidth > command.clientWidth,
          fits: [...summary.children].every(element => {
            const rect = element.getBoundingClientRect()
            return rect.right <= line.right && rect.left >= line.left
          }),
          height: line.height,
        }
      })
      expect(geometry).toEqual({ clipped: true, fits: true, height: 44 })
      const detailGeometry = await write.getByRole('region', { name: '工具详情', exact: true }).evaluate(details => ({
        wraps: details.scrollWidth === details.clientWidth,
        scrolls: details.scrollHeight > details.clientHeight,
        height: details.getBoundingClientRect().height,
      }))
      expect(detailGeometry).toEqual({ wraps: true, scrolls: true, height: 320 })
      const completed = testInfo.outputPath('tools-completed-narrow.png')
      await page.screenshot({ path: completed })
      await testInfo.attach('tools-completed-narrow', { path: completed, contentType: 'image/png' })
      await panel.getByRole('button', { name: '隐藏工具详情', exact: true }).click()
      await expect(showTools).toBeVisible()
      await expect(bash).toBeHidden()
      await expect(transcript.getByText('Controlled browser turn finished.')).toBeVisible()
    } finally {
      try { await server.stop() }
      finally {
        await Promise.all(held.map(waitForExit => waitForExit()))
        await server.cleanup()
      }
    }
  } finally {
    await provider.close()
  }
})
