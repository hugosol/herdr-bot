import fs from 'node:fs'
import path from 'node:path'
import { expect, test, type Locator } from '@playwright/test'
import { startServer } from '../../support/support'
import { zoneRowFor } from '../../support/ui'
import { currentSnapshot, readCreation } from '../history/zoneHistoryLaunch'

// P38 / S1+S2. The host and receiver supply only external conditions. Compare
// each delivered page with the public launch and independent SSE/history facts.
// In particular, neither a Tab nor a failed input tells us whether Chat exists.
const cases = [
  ['not-started', { fail_agent_start: true }, 'not_started', '未接入', 'not-submitted', '初始指示未提交', 0],
  ['start-unknown', { agent_start_fault: 'lost-reply' }, 'unknown', 'Chat 接入未确认', 'not-submitted', '初始指示未提交', 0],
  ['timeout', { manual_launch_events: true }, 'started', 'Chat 接入超时', 'not-submitted', '初始指示未提交', 0],
  ['no-input', {}, 'started', 'Chat 已接入', undefined, '无需发送初始指示', 0],
  ['unavailable', {}, 'started', 'Chat 已接入', 'not-submitted', '初始指示未提交', 0],
  ['rejected', { reject_input: '原生输入门禁拒绝' }, 'started', 'Chat 已接入', 'rejected', '初始指示被拒绝', 1],
  ['input-unknown', { drop_receipt: true }, 'started', 'Chat 已接入', 'unknown', '可能已发送', 1],
  ['invoked', { agent_start_fault: 'lost-reply-after-admission' }, 'started', 'Chat 已接入', undefined, '已发起原生调用', 1],
] as const

for (const entry of ['manual', 'trigger']) {
  for (const [scenario, behavior, start, admission, input, label, requests] of cases) {
    const admissionCase = ['timeout', 'start-unknown', 'invoked'].includes(scenario)
    test(`AH21 ${admissionCase ? 'AH33 ' : ''}${entry} ${scenario}`, { tag: scenario === 'timeout' ? '@time-contract' : [] }, async ({ page }, info) => {
      const sessionId = `owned-${entry}-${scenario}`
      const server = await startServer({ herdr: {} })
      try {
        const base = server.baseURL
        const cwd = path.join(server.cwd, 'work')
        fs.mkdirSync(cwd)
        const zone = await page.request.post(base + '/api/zones', { data: { id: 'work', path: cwd } })
        expect(zone.ok(), await zone.text()).toBe(true)
        const task = await page.request.post(base + '/api/tasks', { data: { name: 'Review', agent: 'omp',
          chatName: '{task.name} {chat.no}', model: 'default', thinking: 'default', skill: null, prompt: '' } })
        expect(task.ok(), await task.text()).toBe(true)
        const taskId = (await task.json()).tasks[0].id
        const text = scenario === 'no-input' ? '' : 'Review this change'
        const gate = path.join(server.cwd, 'endpoint-installed')
        server.setHerdrBehavior({ ...behavior, native_session: { agent: 'omp', source: 'herdr:omp', kind: 'id', value: sessionId },
          ...(entry === 'trigger' && { tab_create_gate: { wait_for_file: gate, timeout_ms: 8000 } }) })
        if (scenario === 'unavailable') fs.unlinkSync(path.join(server.cwd, 'herdr', 'input_port.txt'))
        let triggerResult
        if (entry === 'trigger') {
          const meta = path.join(server.cwd, 'meta-data')
          fs.mkdirSync(path.join(meta, 'bots'), { recursive: true })
          fs.writeFileSync(path.join(meta, 'bots', 'worker.json'), JSON.stringify({ id: 'worker', name: 'Worker',
            when: '', description: '', input_rule: '', output_rule: '', task_id: taskId }))
          fs.writeFileSync(path.join(meta, 'triggers.json'), JSON.stringify([{ id: 'review', enabled: true,
            condition: { type: 'startup' }, action: { type: 'call_bot', bot_id: 'worker', zone_id: 'work', input: text, file_inputs: [] }, fallbacks: [] }]))
          await server.restart()
          fs.writeFileSync(gate, '')
          await expect.poll(async () => {
            const doc = await (await page.request.get(server.baseURL + '/api/triggers')).json()
            triggerResult = doc.items[0].latestChatLaunches?.[0]
            return triggerResult?.stage
          }, { timeout: 45_000 }).toBe(input ? 'failed' : 'succeeded')
        }
        await page.setViewportSize({ width: 1280, height: 1200 })
        const stream = page.waitForResponse(r => r.url() === server.baseURL + '/api/sessions/events')
        await page.goto(server.baseURL + '?layout=expanded')
        expect((await stream).headers()['content-type']).toContain('text/event-stream')
        let surface: Locator
        let id: string
        if (entry === 'trigger') {
          await page.getByRole('tab', { name: 'trigger', exact: true }).click()
          await page.getByRole('button', { name: 'review', exact: true }).click()
          surface = page.getByRole('region', { name: '最近一次触发的 Chat 发起结果' })
          id = triggerResult.id
        } else {
          await page.getByTestId('tab-files').click()
          await zoneRowFor(page, 'work').getByTestId('zone-create-chat').click()
          surface = page.getByTestId('chat-creation-dialog')
          await surface.getByTestId('chat-input').fill(text)
          const accepted = page.waitForResponse(r => r.status() === 202 && r.url() === base + '/api/chats')
          await surface.getByTestId('chat-create-submit').click()
          id = (await (await accepted).json()).id
          const outcome = surface.getByTestId(input ? 'chat-create-failure' : 'chat-create-success')
          await expect(outcome).toBeVisible({ timeout: 45_000 })
          await outcome.scrollIntoViewIfNeeded()
          await expect(surface.getByTestId('chat-create-submit')).toBeDisabled()
        }
        const result = await readCreation(server, id)
        if (entry === 'trigger') expect(triggerResult).toEqual(result)
        expect(result).toMatchObject({ stage: input ? 'failed' : 'succeeded', agentStartOutcome: start,
          inputSubmitted: scenario === 'invoked', taskId })
        expect(result.inputOutcome).toBe(input)
        await expect(surface).toContainText(({ not_started: 'agent 未启动', unknown: 'agent 启动未确认', started: 'agent 已启动' })[start])
        await expect(surface).toContainText(admission)
        await expect(surface).toContainText(label)
        await expect(surface).not.toContainText(/业务已完成|模型已处理/)
        const admitted = admission === 'Chat 已接入'
        if (input && admitted) {
          await expect(surface).toContainText('不会自动重发')
          await expect(surface).not.toContainText('创建失败')
          if (input === 'unknown') await expect(surface).not.toContainText('未提交')
          else await expect(surface).not.toContainText('可能已发送')
        }
        if (scenario === 'timeout') await expect(surface).toContainText('检查终端')
        await page.screenshot({ path: info.outputPath('launch.png'), fullPage: true })
        if (entry === 'manual') await surface.getByTestId('chat-create-close').click()
        await page.getByRole('tab', { name: 'chat', exact: true }).click()
        const { sessions } = await currentSnapshot(server)
        const history = await (await page.request.get(server.baseURL + '/api/chats/history')).json()
        const card = page.getByTestId('session-card')
        if (admitted) {
          expect(result.chatId).toBeTruthy()
          expect(sessions).toMatchObject([{ sessionId, chatId: result.chatId, online: true, deliverable: scenario !== 'unavailable' }])
          expect(history.sessions).toMatchObject([{ chatId: result.chatId, records: [{ sessionId }] }])
          await expect(card).toContainText(sessionId)
          if (input) {
            await expect(card).toContainText('不会自动重发')
            await expect(card).toContainText(input === 'rejected' ? '原生输入门禁拒绝' : label)
            if (input === 'unknown') await expect(card).not.toContainText('未提交')
            else await expect(card).not.toContainText('可能已发送')
          }
        } else {
          expect(result.chatId).toBeUndefined()
          expect(sessions).toEqual([])
          expect(history.sessions).toEqual([])
          await expect(card).toHaveCount(0)
        }
        await page.screenshot({ path: info.outputPath('current.png'), fullPage: true })
        if (admitted) {
          await page.getByRole('button', { name: '查看历史会话' }).click()
          const row = page.getByRole('row').filter({ hasText: sessionId })
          await expect(row.getByRole('button', { name: 'Resume' })).toBeDisabled()
          await expect(row.getByRole('button', { name: 'Retro' })).toBeEnabled()
          await row.getByRole('button', { name: 'Rerun' }).click()
          await expect(page.getByTestId('chat-creation-dialog')).toContainText(sessionId)
          await page.getByTestId('chat-create-close').click()
          await page.screenshot({ path: info.outputPath('history.png'), fullPage: true })
        }
        const calls = server.herdrCalls()
        expect(calls.filter(call => call.kind === 'agent_start')).toHaveLength(1)
        expect(calls.filter(call => call.kind === 'connect_input')).toHaveLength(requests)
        fs.writeFileSync(info.outputPath('result.json'), JSON.stringify({ entry, scenario, result, triggerResult, sessions, history,
          actions: admitted ? { rerun: '已打开并取消', retro: '可用', resume: '当前接入占用',
            delivery: scenario === 'unavailable' ? '仅上报，可在原生终端继续' : '可接收输入' }
            : { registration: '未接入，无当前卡片和新历史', reason: result.failure.message } }, null, 2))
      } finally { await server.cleanup() }
    })
  }
}
