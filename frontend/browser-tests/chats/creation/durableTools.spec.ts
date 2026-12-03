import { spawn } from 'node:child_process'
import { once } from 'node:events'
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { expect, test } from '@playwright/test'
import { startLoopbackHttpServer, startServer } from '../../support/support'
import { jsonPost } from '../../support/ui'

const CHATS = '/api/chats/pi-durable'
const FIXTURE_KEY = 'owned-browser-tools-key'
const WRITE = 'page-write-hidden\n'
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

test('pi-durable:tools displays compact real tool calls with expandable parameters in the packaged page', async ({ page }, testInfo) => {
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
      const zone = path.join(directory, 'zone')
      for (const side of ['left', 'right']) fs.mkdirSync(path.join(zone, side), { recursive: true })
      fs.writeFileSync(path.join(zone, 'source.txt'), `skip\n${READ}\nstop\n`)
      fs.writeFileSync(path.join(zone, 'right/same.txt'), `keep\n${OLD}\n`)
      fs.writeFileSync(path.join(zone, 'stdout.txt'), STDOUT)
      fs.writeFileSync(path.join(zone, 'stderr.txt'), STDERR)
      fs.writeFileSync(path.join(directory, 'auth.json'), JSON.stringify({ fixture: { type: 'api_key', key: FIXTURE_KEY } }))
      fs.writeFileSync(path.join(directory, 'models.json'), JSON.stringify({ providers: { fixture: {
        baseUrl: provider.baseURL + '/v1', api: 'openai-completions', models: [{ id: 'mechanical' }],
      } } }))
      const project = fileURLToPath(new URL('../../../../', import.meta.url))
      fs.appendFileSync(server.localConfigPath, '\nproject = ' + JSON.stringify(project) + '\n[core.chat.pi-durable]\nnode = ' +
        JSON.stringify(process.execPath) + "\nauth_file = 'auth.json'\ndata_directory = 'durable'\n")
      fs.writeFileSync(server.metadataFile, fs.readFileSync(server.metadataFile, 'utf8').replace('openai-codex/gpt-6.2-sol', 'fixture/mechanical'))
      await server.restart()
      await jsonPost(server.baseURL, '/api/zones', { id: 'tools-zone', path: zone })
      await jsonPost(server.baseURL, '/api/tasks', {
        name: 'Owned tools', chatName: 'Owned tools', agent: 'pi-durable', defaultZone: 'tools-zone',
        model: 'gpt-6.2-sol', thinking: 'medium', skill: null, prompt: '',
      })
      const { tasks } = await server.getTasks()
      await page.goto(server.baseURL)
      await page.getByRole('tab', { name: 'pi-durable' }).click()
      await page.getByRole('button', { name: '发起 Chat' }).click()
      const dialog = page.getByTestId('chat-creation-dialog')
      await dialog.getByRole('combobox', { name: 'Task', exact: true }).selectOption(tasks.find(task => task.name === 'Owned tools')!.id)
      const receipt = page.waitForResponse(reply => reply.url() === server.baseURL + CHATS && reply.request().method() === 'POST')
      await dialog.getByTestId('chat-create-submit').click()
      const launch = await receipt
      expect(launch.status(), await launch.text()).toBe(201)
      held.push(await holdProcess((await launch.json()).pid))
      const panel = page.getByRole('tabpanel', { name: 'Owned tools' })
      await panel.getByRole('textbox', { name: '消息' }).fill('Run the fixed file operations.')
      await panel.getByRole('button', { name: '发送' }).click()
      const transcript = panel.getByRole('list', { name: '对话正文' })
      const bash = transcript.getByRole('listitem').filter({ hasText: 'timeout=10s' })
      await expect(bash.getByText('running', { exact: true })).toBeVisible()
      await expect.poll(() => {
        const file = path.join(zone, 'bash.pid')
        return fs.existsSync(file) ? fs.readFileSync(file, 'utf8') : ''
      }, { timeout: 3000 }).toMatch(/^\d+\r?\n$/)
      held.push(await holdProcess(Number(fs.readFileSync(path.join(zone, 'bash.pid'), 'utf8'))))
      await expect(bash.locator('code')).toHaveText(/^cat stdout\.txt \| tee \.\.\/effect\.txt; cat stderr\.txt >&2 read p .*…$/)
      const running = testInfo.outputPath('tools-running.png')
      await page.screenshot({ path: running })
      await testInfo.attach('tools-running', { path: running, contentType: 'image/png' })
      fs.writeFileSync(path.join(zone, 'gate'), 'go')
      await expect(transcript.getByText('Controlled browser turn finished.')).toBeVisible()
      await expect(bash.getByText('done', { exact: true })).toBeVisible()
      await expect(transcript.getByText('done', { exact: true })).toHaveCount(5)
      await transcript.locator('details').filter({ has: page.getByText('source.txt', { exact: true }) }).locator('summary').click()
      await expect(transcript.getByText('offset=2', { exact: true })).toBeVisible()
      await expect(transcript.getByText('limit=1', { exact: true })).toBeVisible()
      await expect(transcript.getByText('left/same.txt', { exact: true })).toBeVisible()
      await expect(transcript.getByText('right/same.txt', { exact: true })).toBeVisible()
      await expect(transcript.getByRole('listitem').filter({ hasText: 'missing.txt' }).getByText('错误', { exact: true })).toBeVisible()
      for (const sentinel of [WRITE.trim(), OLD, NEW, READ, STDOUT, STDERR]) await expect(transcript).not.toContainText(sentinel)
      expect(fs.readFileSync(path.join(zone, 'left/same.txt'), 'utf8')).toBe(WRITE)
      expect(fs.readFileSync(path.join(zone, 'right/same.txt'), 'utf8')).toBe(`keep\n${NEW}\n`)
      expect(fs.readFileSync(path.join(directory, 'effect.txt'), 'utf8')).toBe(STDOUT)
      await page.setViewportSize({ width: 460, height: 900 })
      const geometry = await bash.evaluate(row => {
        const command = row.querySelector('code')!
        const line = row.getBoundingClientRect()
        return {
          clipped: command.scrollWidth > command.clientWidth,
          fits: [...row.querySelector('summary')!.children].every(element => {
            const rect = element.getBoundingClientRect()
            return rect.right <= line.right && rect.left >= line.left
          }),
        }
      })
      expect(geometry).toEqual({ clipped: true, fits: true })
      const completed = testInfo.outputPath('tools-completed-narrow.png')
      await page.screenshot({ path: completed })
      await testInfo.attach('tools-completed-narrow', { path: completed, contentType: 'image/png' })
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
