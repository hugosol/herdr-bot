import { expect, test } from '@playwright/test'
import type { Locator } from '@playwright/test'
import { startServer } from '../../support/support'

const CHATS = '/api/chats/orchestrate'
const chatId = 'phase-chat'
const runId = 'phase-run'

function phaseFrames(rootPhase: string, runningPhase: string, waitingPhase: string, focused = 1) {
  const rootCall = { callId: 'root-call', mapTitle: '根流程', conversationId: 1, status: 'active', nodes: [
    { nodeId: 'running', status: 'launched', attemptId: 'running-call', execution: { kind: 'native', conversationId: 2 } },
    { nodeId: 'waiting', status: 'launched', attemptId: 'waiting-call', execution: { kind: 'native', conversationId: 3 } },
    { nodeId: 'virtual', status: 'launched', attemptId: 'dispatch-virtual', execution: { kind: 'external', chatId: 'pi-leaf' } },
  ] }
  const runningCall = { callId: 'running-call', parentCallId: 'root-call', mapTitle: '运行流程',
    conversationId: 2, status: 'active', nodes: [] }
  const waitingCall = { callId: 'waiting-call', parentCallId: 'root-call', mapTitle: '等待流程',
    conversationId: 3, status: 'active', nodes: [] }
  const chat = { chatId, runId, zoneId: 'phase-zone', name: 'Phase Chat', model: 'fixture/mechanical', thinking: 'medium',
    conversationId: 1, status: 'ready' }
  const snapshot = { ...chat, focusedConversationId: focused, messages: [], working: false,
    workflow: { calls: [rootCall, runningCall, waitingCall] },
    phases: [{ conversationId: 1, phase: rootPhase }, { conversationId: 2, phase: runningPhase },
      { conversationId: 3, phase: waitingPhase }] }
  return { chat, snapshot }
}

async function animationName(edge: Locator) {
  return edge.locator('.orchestrate-tree-flow').evaluate(element => getComputedStyle(element).animationName)
}

test('orchestrate:phase conversation edges animate only while generating or using tools and respect reduced motion', async ({ page }) => {
  const server = await startServer()
  const initial = phaseFrames('idle', 'tools', 'waiting')
  let snapshot = initial.snapshot
  const focusBodies: Record<string, unknown>[] = []
  const abortRequests: string[] = []
  try {
    await page.route(url => url.pathname === CHATS, route => route.request().method() === 'GET'
      ? route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ chats: [initial.chat] }) })
      : route.continue())
    await page.route(url => url.pathname === CHATS + '/events', route => route.fulfill({
      status: 200, headers: { 'content-type': 'text/event-stream', 'cache-control': 'no-cache' },
      body: `retry: 500\nevent: snapshot\ndata: ${JSON.stringify(snapshot)}\n\n`,
    }))
    await page.route(url => url.pathname === CHATS + '/history/' + chatId, route => {
      const requested = new URL(route.request().url()).searchParams.get('conversationId')
      return route.fulfill({ status: 200, contentType: 'application/json',
        body: JSON.stringify({ ...initial.chat, messages: [], tools: [], transcriptConversationId: requested ? Number(requested) : 1 }) })
    })
    await page.route(url => url.pathname === CHATS + '/' + chatId + '/focus', route => {
      const body = route.request().postDataJSON() as Record<string, unknown>
      focusBodies.push(body)
      return route.fulfill({ status: 200, contentType: 'application/json',
        body: JSON.stringify({ chatId, runId, conversationId: body.conversationId }) })
    })
    await page.route(url => url.pathname === CHATS + '/' + chatId + '/abort', route => {
      abortRequests.push(String(route.request().postData()))
      return route.fulfill({ status: 200, contentType: 'application/json',
        body: JSON.stringify({ chatId, runId, outcome: 'aborted' }) })
    })
    await page.goto(server.baseURL)
    await page.getByRole('tab', { name: 'orchestrate', exact: true }).click()
    const tree = page.getByRole('region', { name: '会话树' })
    const root = tree.getByRole('button', { name: '根 conversation' })
    const running = tree.getByRole('button', { name: 'Map manager 运行流程' })
    const waiting = tree.getByRole('button', { name: 'Map manager 等待流程' })
    await expect(running).toHaveAttribute('data-phase', 'tools')
    await expect(running).toContainText('工具中')
    await expect(waiting).toHaveAttribute('data-phase', 'waiting')
    await expect(waiting).toContainText('等待中')
    await expect.poll(() => animationName(running)).toBe('orchestrate-tree-flow')
    expect(await animationName(waiting)).toBe('none')
    // A virtual edge never carries the conversation animation.
    const virtual = tree.getByRole('listitem', { name: '节点 virtual' })
    expect(await virtual.locator('.orchestrate-tree-flow').count()).toBe(0)

    await page.emulateMedia({ reducedMotion: 'reduce' })
    await expect.poll(() => animationName(running)).toBe('none')
    await expect(running).toContainText('工具中')
    expect(await animationName(waiting)).toBe('none')

    // Switching focus changes the focused watch only. The unfocused root keeps
    // publishing its phase, which the next snapshot repaints without an abort.
    await page.emulateMedia({ reducedMotion: 'no-preference' })
    const updated = phaseFrames('generating', 'tools', 'waiting', 2)
    snapshot = updated.snapshot
    await waiting.click()
    await expect.poll(() => focusBodies.length).toBe(1)
    expect(focusBodies[0]).toEqual({ runId, conversationId: 3 })
    await expect(root).toHaveAttribute('data-phase', 'generating')
    await expect(root).toContainText('生成中')
    await expect.poll(() => animationName(root)).toBe('orchestrate-tree-flow')
    expect(abortRequests).toEqual([])
  } finally {
    await server.stop()
    await server.cleanup()
  }
})
