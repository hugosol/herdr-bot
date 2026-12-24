import { expect, type Page } from '@playwright/test'
import fs from 'node:fs'
import path from 'node:path'
import { confirmAgentAdmission, registerAgent, type E2EServer } from '../../support/support'
import { dockRowFor } from '../../support/ui'

export async function beginDockAgent(page: Page, server: E2EServer, dock: string) {
  await page.goto(server.baseURL)
  await page.getByTestId('tab-files').click()
  await dockRowFor(page, dock).getByTestId('dock-launch-agent').click()
  const dialog = page.getByTestId('agent-launch-dialog')
  await dialog.getByTestId('agent-input').fill('/settings')
  const submit = dialog.getByTestId('agent-launch-submit')
  await expect(submit).toBeEnabled()
  const previewedName = await dialog.getByTestId('agent-name-preview').textContent()
  const accepted = page.waitForResponse(r => r.url().endsWith('/api/agents') && r.request().method() === 'POST')
  await submit.click()
  const response = await accepted
  expect(response.status(), await response.text()).toBe(202)
  const { launchId, name } = await response.json() as { launchId: string; name: string }
  expect(name).toBe(previewedName)
  const progress = dialog.getByLabel('发起进度')
  await expect(progress).toContainText('harness 已启动')
  await expect(progress).toContainText('原生会话身份等待确认')
  await expect(progress).toContainText('提交初始指示待提交')
  await expect(dialog.getByTestId('agent-launch-success')).toHaveCount(0)
  expect(server.herdrCalls().filter(c => c.kind === 'connect_input')).toHaveLength(0)
  return { dialog, launchId, name }
}

export function launchReporter(server: E2EServer, harness: 'omp' | 'pi', cwd: string, sessionId: string, sessionFile?: string) {
  const argv = server.herdrCalls().findLast(c => c.kind === 'tab_create')?.argv as string[]
  const env = (key: string) => argv.find(arg => arg.startsWith(`${key}=`))?.slice(key.length + 1)
  const launchId = env('PI_ARGONAUTS_LAUNCH_ID')
  expect(launchId).toBeTruthy()
  const started = fs.readFileSync(path.join(path.dirname(server.configPath), 'herdr', 'started.jsonl'), 'utf8')
  const facts = { harness, cwd, pid: JSON.parse(started.trim().split('\n').at(-1)!).pid, sessionFile }
  const report = async (kind: 'launch_identity' | 'launch_ready', status = 200) => {
    const response = await fetch(`${server.baseURL}/api/sessions/events`, {
      method: 'POST', headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ kind, sessionId, data: { ...facts, launchId } }),
    })
    expect(response.status, await response.text()).toBe(status)
  }
  report.expectHistoryWriteFailure = async () => {
    const response = await fetch(`${server.baseURL}/api/sessions/events`, {
      method: 'POST', headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ kind: 'register', sessionId, data: {
        ...facts, forkSources: [{ kind: 'root', sessionId }], launch: { launchId },
      } }),
    })
    expect(response.status).toBe(500)
    const body = await response.json()
    expect(body.code).toBe('history-save-failed')
    expect(body).not.toHaveProperty('token')
  }
  report.register = async (extra: { sessionName?: string } = {}) => {
    const connection = await registerAgent(server, sessionId, { ...facts, ...extra, launch: { launchId } })
    await confirmAgentAdmission(server, connection)
    return connection
  }
  return report
}

export async function readLaunch(server: E2EServer, launchId: string) {
  const response = await fetch(`${server.baseURL}/api/agents/${launchId}`)
  expect(response.status).toBe(200)
  return response.json()
}

export async function keepControlSessionOnline(server: E2EServer) {
  // A control session should outlast the real launch deadline without heartbeats
  // so either guard can regress independently of the other.
  fs.appendFileSync(server.configPath, '\n[sessions]\nonline_timeout_seconds = 60\n')
  await server.restart()
}

export async function currentSnapshot(server: E2EServer) {
  const response = await fetch(`${server.baseURL}/api/sessions/events`)
  expect(response.status).toBe(200)
  const reader = response.body!.getReader()
  const decoder = new TextDecoder()
  let text = ''
  try {
    while (!text.includes('\n\n')) {
      const chunk = await reader.read()
      expect(chunk.done).toBe(false)
      text += decoder.decode(chunk.value, { stream: true }).replace(/\r/g, '')
    }
    return JSON.parse(text.split('\n').find(line => line.startsWith('data:'))!.slice(5))
  } finally { await reader.cancel() }
}
