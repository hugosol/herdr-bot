import { expect, test } from '@playwright/test'
import fs from 'node:fs'
import { fixtureAgentConnection, postAsAgent, registerAgent, retireAgent, startServer } from '../../support/support'
import { currentSnapshot } from '../history/zoneHistoryLaunch'

// AH21 / P38 S1+S2: same historical record; only the external launcher or
// focus response varies. Terminal failures must not manufacture or erase admission.
for (const [scenario, behavior, start, admission, stage] of [
  ['refused', { fail_agent_start: true }, 'not_started', '未接入', 'start'],
  ['unknown', { agent_start_fault: 'lost-reply' }, 'unknown', 'Agent 接入未确认', 'start'],
  // Unlike a refused start, the host's not-ready response proves startup.
  ['not-ready', { agent_start_fault: 'not-ready' }, 'started', 'Agent 接入超时', 'confirm'],
  ['timeout', { manual_launch_events: true }, 'started', 'Agent 接入超时', 'confirm'],
  ['admitted', { agent_start_fault: 'lost-reply-after-admission' }, 'started', 'Agent 已接入', 'focused'],
  ['focus', { fail_agent_focus: true }, 'started', 'Agent 已接入', 'focus'],
] as const) {
  const admissionCase = ['timeout', 'unknown', 'admitted'].includes(scenario)
  const controlCase = scenario === 'focus' || scenario === 'admitted'
  test(`AH21 ${admissionCase ? 'AH33 ' : ''}Resume ${scenario}${controlCase ? ' AH34' : ''}`, { tag: stage === 'confirm' ? '@time-contract' : [] }, async ({ page }, info) => {
    const sessionId = 'resume-stage'
    const server = await startServer({ herdr: { behavior: { ...behavior,
      native_session: { agent: 'omp', source: 'herdr:omp', kind: 'id', value: sessionId },
    } } })
    try {
      const original = await registerAgent(server, sessionId, { cwd: server.cwd, harness: 'omp', sessionName: 'Selected record' })
      await retireAgent(server, original)
      await page.goto(server.baseURL)
      await page.getByRole('tab', { name: 'agent', exact: true }).click()
      await page.getByRole('button', { name: '查看 Agent 历史' }).click()
      const row = page.getByRole('row').filter({ hasText: 'Selected record' })
      const response = page.waitForResponse(r => r.url().endsWith('/api/agents/resume'), { timeout: 45_000 })
      const resume = row.getByRole('button', { name: 'Resume', exact: true })
      await resume.click()
      const reply = await response
      const result = await reply.json()
      expect(result).toMatchObject({ stage, harnessStartOutcome: start })
      const admitted = stage === 'focus' || stage === 'focused'
      expect(reply.status()).toBe(stage === 'focused' ? 200 : 502)
      await expect(row).toContainText(({ started: 'harness 已启动', unknown: 'harness 启动未确认', not_started: 'harness 未启动' })[start])
      await expect(row).toContainText(admission + '；恢复不重发初始指示')
      if (scenario === 'not-ready') {
        expect(result.message).not.toContain('无法启动')
        expect(result.admissionTimedOut).toBe(true)
        await expect(row.getByRole('alert')).toContainText('避免重复启动')
      }
      await expect(row.getByRole('button', { name: 'Retro', exact: true })).toBeEnabled()
      if (admitted) await expect(resume).toBeDisabled()
      else await expect(resume).toBeEnabled()
      await page.screenshot({ path: info.outputPath('resume.png'), fullPage: true })
      await page.getByRole('button', { name: '查看当前会话' }).click()
      const card = page.getByTestId('session-card')
      const { sessions } = await currentSnapshot(server)
      if (admitted) {
        expect(sessions).toMatchObject([{ agentId: original.agentId, sessionId, online: true, deliverable: true }])
        await expect(card).toContainText(sessionId)
        if (scenario === 'focus') await expect(card).toContainText('定位失败')
        else await expect(card).not.toContainText('定位失败')
      } else {
        expect(sessions).toEqual([])
        await expect(card).toHaveCount(0)
      }
      await page.screenshot({ path: info.outputPath('current.png'), fullPage: true })
      const history = await (await page.request.get(server.baseURL + '/api/agents/history')).json()
      expect(history.sessions).toMatchObject([{ agentId: original.agentId, records: [{ sessionId }] }])
      expect(server.herdrCalls().filter(call => call.kind === 'agent_start')).toHaveLength(1)
      expect(server.herdrCalls().filter(call => call.kind === 'connect_input')).toHaveLength(0)
      fs.writeFileSync(info.outputPath('result.json'), JSON.stringify({ scenario, result, sessions, history,
        actions: { retro: 'enabled', resume: admitted ? '原会话已接入，不可重复恢复' : '可用；先核实终端',
          input: '恢复不重放初始指示', focus: scenario === 'focus' ? '定位失败，手动查看终端' : result.stage } }, null, 2))
      if (scenario === 'admitted') {
        // A reporting-only registration never had controls. Changing the PID of
        // the managed one, however, invalidates a previously bound target.
        await registerAgent(server, 'reporting-only', { cwd: server.cwd, harness: 'omp' })
        const owner = fixtureAgentConnection(server, { sessionId })
        const change = await postAsAgent(server, '/api/sessions/events', owner, { kind: 'session',
          data: { cwd: server.cwd, harness: 'omp', sessionId, pid: 43128 } })
        expect(change.status).toBe(200)
        const lost = card.filter({ hasText: sessionId })
        const observer = card.filter({ hasText: 'reporting-only' })
        await expect(lost).toContainText('定位和关闭已不可用')
        await expect(observer).toContainText('未提供输入接收能力')
        await expect(observer).not.toContainText(/定位失败|定位和关闭已不可用/)
        await expect(observer.getByRole('img', { name: '在线' })).toBeVisible()
        await page.screenshot({ path: info.outputPath('controls.png'), fullPage: true })
        fs.writeFileSync(info.outputPath('controls.json'), JSON.stringify({ sessions: (await currentSnapshot(server)).sessions,
          actions: { managed: '进程变化，原终端控制不可用', observer: '仅上报，无接收能力' } }, null, 2))
      }
    } finally { await server.cleanup() }
  })
}
