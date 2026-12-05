import fs from 'node:fs'
import { launchNativeMap } from '../support/mapLaunch'
import path from 'node:path'
import { expect, test } from '@playwright/test'
import { fixtureChatConnection, postChatAgent, postWorkflowFixture, registerChat, retireChat, startServer, type E2EServer } from '../support/support'

let server: E2EServer | null = null
test.afterEach(async () => { await server?.cleanup(); server = null })

test('session-identity-fork-groups: P12 P31 P45 Rerun preserves selected facts but not workflow authorization', async ({ page }, info) => {
  const host = server = await startServer({ herdr: {} })
  const zone = 'test/workflow-rerun'
  const cwd = path.join(host.cwd, 'bot-playground')
  fs.mkdirSync(cwd)
  const post = async (route: string, body: object, status = 200) => {
    const reply = await postWorkflowFixture(host, route, body)
    expect(reply.status, route).toBe(status)
    return reply.json()
  }
  await post('/api/zones', { id: zone, path: cwd })
  const task = { agent: 'omp', chatName: 'Rerun {chat.no}', model: 'default', thinking: 'default', skill: null }
  const managerTask = (await post('/api/tasks', { ...task, name: 'Rerun manager', taskType: 'manager', prompt: '' })).tasks[0].id
  const worker = { ...task, name: 'Rerun worker', taskType: 'normal', prompt: 'Worker launch fact' }
  const workerTask = (await post('/api/tasks', worker)).tasks.find((entry: { name: string }) => entry.name === worker.name).id
  const bots = path.join(host.cwd, 'meta-data/bots')
  const maps = path.join(host.cwd, 'meta-data/workflow-maps')
  fs.mkdirSync(bots, { recursive: true })
  fs.mkdirSync(maps, { recursive: true })
  fs.writeFileSync(path.join(bots, 'worker.json'), JSON.stringify({ id: 'worker', name: 'Worker', when: '', description: '', input_rule: '', output_rule: '', task_id: workerTask }))
  fs.writeFileSync(path.join(maps, 'rerun.json'), JSON.stringify({ title: 'Rerun authorization control', description: '', nodes: {
    A: { title: 'Work', bot_id: 'worker', zone, input: 'Old workflow-only input', blocked_by: [] },
  } }))
  const native = (sessionId: string, sessionName: string) => {
    const file = path.join(cwd, `${sessionId}.jsonl`)
    fs.writeFileSync(file, JSON.stringify({ type: 'session', version: 3, id: sessionId, cwd }) + '\n')
    return { native_session: { source: 'herdr:omp', agent: 'omp', kind: 'path', value: file }, session_name: sessionName }
  }
  host.setHerdrBehavior(native('rerun-managed-manager', 'Manager control'))
  const run = await launchNativeMap(host, 'rerun.json', { managerTaskId: managerTask, zone, userInput: '' })
  const manager = fixtureChatConnection(host, { sessionId: 'rerun-managed-manager' })
  await post('/api/workflow/manager/prepare_inputs', { chatId: manager.chatId, fileInputs: [], confirmed: true, reason: 'Verified empty inputs' })
  const originalId = 'rerun-managed-worker'
  const originalNative = native(originalId, 'Worker launch source')
  host.setHerdrBehavior(originalNative)
  expect((await post('/api/workflow/manager/dispatch', { chatId: manager.chatId, nodes: ['A'] })).results[0].status).toBe('running')
  const original = fixtureChatConnection(host, { sessionId: originalId })
  const oldContext = await postChatAgent(host, '/api/workflow/node/context', original, {})
  expect(oldContext.status).toBe(200)
  const { executionId } = await oldContext.json()
  expect(typeof executionId).toBe('string')

  // Save the sibling through registration, not by copying the launch facts.
  await retireChat(host, original)
  const siblingId = 'rerun-fork-no-launch'
  const sibling = await registerChat(host, siblingId, { agentType: 'omp', cwd,
    sessionName: 'Fork without launch facts', forkSources: [{ kind: 'fork', sessionId: siblingId, parentSessionId: originalId }],
  })
  expect(sibling.chatId).toBe(original.chatId)
  const updated = await page.request.put(`${host.baseURL}/api/tasks/${workerTask}`, { data: { ...worker, prompt: 'Current Task default, not historical' } })
  expect(updated.ok()).toBe(true)
  await page.goto(host.baseURL)
  await page.getByRole('button', { name: '查看历史会话' }).click()
  const group = page.getByRole('row').filter({ has: page.getByRole('cell', { name: 'Worker launch source', exact: true }) })
  const records = group.getByRole('listitem')
  await expect(records).toHaveCount(2)
  const openRerun = async (sessionId: string) => {
    await records.filter({ has: page.getByText(sessionId, { exact: true }) }).getByRole('button', { name: 'Rerun' }).click()
    return page.getByRole('dialog')
  }
  let dialog = await openRerun(siblingId)
  await expect(dialog.getByTestId('task')).toHaveValue('')
  await expect(dialog.getByTestId('chat-zone')).toHaveValue('')
  await expect(dialog.getByText('Task prompt')).toHaveCount(0)
  await dialog.getByTestId('chat-create-close').click()

  dialog = await openRerun(originalId)
  await expect(dialog.getByTestId('task')).toHaveValue(workerTask)
  await expect(dialog.getByTestId('chat-zone')).toHaveValue(zone)
  await expect(dialog.getByTestId('chat-input')).toHaveValue('')
  await dialog.getByText('Task prompt', { exact: true }).click()
  await expect(dialog.getByText(worker.prompt, { exact: true })).toBeVisible()
  await expect(dialog.getByText('Current Task default, not historical', { exact: true })).toHaveCount(0)
  expect(host.herdrTabs()).toHaveLength(2)
  host.setHerdrBehavior(native('rerun-new-worker', 'New independent worker'))
  await dialog.getByTestId('chat-input').fill('New user-authorized input')
  const accepted = page.waitForResponse(reply => reply.url().endsWith('/api/chats') && reply.request().method() === 'POST')
  await dialog.getByTestId('chat-create-submit').click()
  const reply = await accepted
  expect(reply.status()).toBe(202)
  expect(reply.request().postDataJSON()).not.toHaveProperty('executionId')
  await expect(dialog.getByTestId('chat-create-success')).toBeVisible()
  const facts = dialog.getByTestId('chat-result')
  await expect(facts.getByText('agent 已启动', { exact: true })).toBeVisible()
  await expect(facts.getByText('Chat 已接入', { exact: true })).toBeVisible()
  await expect(facts.getByText('初始指示已提交', { exact: true })).toBeVisible()
  const rerun = fixtureChatConnection(host, { sessionId: 'rerun-new-worker' })
  expect(rerun.chatId).not.toBe(original.chatId)
  const denied = await postChatAgent(host, '/api/workflow/node/context', rerun, {})
  expect(denied.status).toBe(403)
  expect((await denied.json()).code).toBe('node-unassociated')
  const { run: read } = await (await page.request.get(`${host.baseURL}/api/workflow/runs/${run.id}`)).json()
  expect(read.nodes.A.execution).toMatchObject({ id: executionId, chat: { chatId: original.chatId } })
  expect(host.herdrCalls().filter(call => call.kind === 'agent_prompt').at(-1)?.text).toBe('Worker launch fact\n\nNew user-authorized input')
  await page.screenshot({ path: info.outputPath('rerun-independent-launch.png'), fullPage: true })
  await dialog.getByTestId('chat-create-close').click()

  // If a native startup instead joins the old workflow group, the backend
  // cannot grant the standalone launch's expected role. The terminal survives.
  await retireChat(host, sibling)
  const conflicting = 'rerun-conflicting-native'
  host.setHerdrBehavior({ ...native(conflicting, 'Conflicting native session'),
    fork_sources: [{ kind: 'fork', sessionId: conflicting, parentSessionId: originalId }],
  })
  dialog = await openRerun(originalId)
  const turnCount = host.herdrCalls().filter(call => call.kind === 'agent_prompt').length
  await dialog.getByTestId('chat-create-submit').click()
  await expect(dialog.getByTestId('chat-create-failure')).toContainText('原角色保留')
  await expect(facts.getByText('agent 已启动', { exact: true })).toBeVisible()
  await expect(facts.getByText('Chat 接入未确认', { exact: true })).toBeVisible()
  await expect(facts.getByText('初始指示未提交', { exact: true })).toBeVisible()
  expect(host.herdrTabs()).toHaveLength(4)
  await expect(dialog.getByTestId('chat-result-pane')).toHaveText(String(host.herdrTabs().at(-1)?.pane_id))
  expect(host.herdrCalls().filter(call => call.kind === 'agent_prompt')).toHaveLength(turnCount)
  await page.screenshot({ path: info.outputPath('rerun-started-admission-rejected.png'), fullPage: true })
  await dialog.getByTestId('chat-create-close').click()
  await page.reload()
  await page.getByRole('button', { name: '查看历史会话' }).click()
  await expect(group.getByText(conflicting, { exact: true })).toBeVisible()
})
