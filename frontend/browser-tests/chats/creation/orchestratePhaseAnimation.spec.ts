import { expect, test } from '@playwright/test'
import type { Locator, Page } from '@playwright/test'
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

async function routeChat(page: Page, chat: object, nextSnapshot: () => object | Promise<object>) {
  const focusBodies: Record<string, unknown>[] = []
  const abortRequests: string[] = []
  await page.route(url => url.pathname === CHATS, route => route.request().method() === 'GET'
    ? route.fulfill({ json: { chats: [chat] } })
    : route.continue())
  await page.route(url => url.pathname === CHATS + '/events', async route => route.fulfill({
    status: 200, headers: { 'content-type': 'text/event-stream', 'cache-control': 'no-cache' },
    body: `retry: 500\nevent: snapshot\ndata: ${JSON.stringify(await nextSnapshot())}\n\n`,
  }))
  await page.route(url => url.pathname === CHATS + '/history/' + chatId, route => {
    const requested = new URL(route.request().url()).searchParams.get('conversationId')
    return route.fulfill({ json: { ...chat, messages: [], tools: [], transcriptConversationId: requested ? Number(requested) : 1 } })
  })
  await page.route(url => url.pathname === CHATS + '/' + chatId + '/focus', route => {
    const body = route.request().postDataJSON() as Record<string, unknown>
    focusBodies.push(body)
    return route.fulfill({ json: { chatId, runId, conversationId: body.conversationId } })
  })
  await page.route(url => url.pathname === CHATS + '/' + chatId + '/abort', route => {
    abortRequests.push(String(route.request().postData()))
    return route.fulfill({ json: { chatId, runId, outcome: 'aborted' } })
  })
  return { focusBodies, abortRequests }
}

test('orchestrate:phase locates the first failed branch only on request and keeps a closed failure closed', async ({ page }, info) => {
  const server = await startServer()
  const allowFailures = Promise.withResolvers<void>()
  const allowRefresh = Promise.withResolvers<void>()
  const chat = { chatId, runId, zoneId: 'phase-zone', name: 'Chief', model: 'fixture/mechanical', thinking: 'medium',
    conversationId: 1, status: 'ready' }
  function frame(status: 'launched' | 'failed', focusedConversationId = 1) {
    // The first failed call in the feed belongs to the second branch in the tree.
    const calls = [
      { callId: 'map-3', parentCallId: 'map-2', conversationId: 4, mapTitle: '发布检查', status: 'active', nodes: [
        { nodeId: 'review', attemptId: 'release-review', status, latestReportBody: '发布检查报告' },
      ] },
      { callId: 'map-2', conversationId: 3, mapTitle: '发布', status: 'active', nodes: [
        { nodeId: 'check', attemptId: 'map-3', status: 'waiting-child', execution: { kind: 'native', conversationId: 4 } },
      ] },
      { callId: 'map-4', parentCallId: 'map-1', conversationId: 5, mapTitle: '构建检查', status: 'active', nodes: [
        { nodeId: 'review', attemptId: 'build-review', status, latestReportBody: '构建检查报告' },
      ] },
      { callId: 'map-1', conversationId: 2, mapTitle: '构建', status: 'active', nodes: [
        { nodeId: 'check', attemptId: 'map-4', status: 'waiting-child', execution: { kind: 'native', conversationId: 5 } },
      ] },
    ]
    return { ...chat, focusedConversationId, working: false, workflow: { calls },
      phases: [{ conversationId: 5, phase: 'tools' }],
      messages: [{ entryId: 1, role: 'assistant', text: focusedConversationId === 1 ? '正在检查两个流程。' : '构建检查已刷新。' }] }
  }
  try {
    await page.setViewportSize({ width: 1600, height: 1100 })
    await page.emulateMedia({ reducedMotion: 'reduce' })
    const frames = [frame('launched'), allowFailures.promise.then(() => frame('failed'))]
    const refresh = allowRefresh.promise.then(() => frame('failed', 5))
    const { focusBodies } = await routeChat(page, chat, () => frames.shift() ?? refresh)
    await page.goto(server.baseURL)
    await page.getByRole('tab', { name: 'orchestrate', exact: true }).click()
    const tree = page.getByRole('region', { name: '会话树' })
    const toggle = page.getByRole('button', { name: '会话树', exact: true })
    const badge = page.getByRole('button', { name: '2 失败', exact: true })
    const branch = tree.getByRole('button', { name: '构建 的分支', exact: true })
    const target = tree.getByRole('button', { name: 'Map manager 构建检查', exact: true })
    const draft = page.getByRole('textbox', { name: '消息', exact: true })
    const transcript = page.getByRole('region', { name: '对话阅读区' })
    const details = page.getByRole('region', { name: '执行详情' })
    await expect(target).toContainText('工具中')
    expect(await animationName(target)).toBe('none')
    await expect(badge).toHaveCount(0)
    await branch.click()
    await expect(target).toBeHidden()
    await toggle.click()
    await draft.fill('留在 Chief 的草稿')
    allowFailures.resolve()
    await expect(badge).toBeVisible()
    expect(await badge.evaluate(element => element.getAnimations({ subtree: true }).length)).toBe(0)
    await expect(toggle).toHaveAttribute('aria-expanded', 'false')
    await expect(tree).toBeHidden()
    await expect(details).toBeHidden()
    await expect(transcript).toContainText('正在检查两个流程。')
    await expect(draft).toHaveValue('留在 Chief 的草稿')
    await expect(draft).toBeFocused()
    await page.screenshot({ path: info.outputPath('04-collapsed.png') })
    expect(focusBodies).toEqual([])

    await badge.click()
    await expect(branch).toHaveAttribute('aria-expanded', 'true')
    await expect(target).toHaveAttribute('aria-current', 'true')
    await expect(target).toBeInViewport()
    expect(focusBodies).toEqual([{ runId, conversationId: 5 }])
    await expect(tree.getByRole('button', { name: '根 conversation' })).toContainText('2 失败')
    for (const name of ['构建', '构建检查', '发布', '发布检查']) {
      await expect(tree.getByRole('button', { name: `Map manager ${name}`, exact: true })).toContainText('1 失败')
    }
    await expect(target).not.toContainText('工具中')
    await expect(draft).toHaveValue('')
    const review = details.getByLabel('节点 review 执行失败')
    const body = details.getByRole('group', { name: '节点 review 的详情' })
    await expect(body.getByText('构建检查报告', { exact: true })).toBeVisible()
    await page.screenshot({ path: info.outputPath('04-located.png') })
    await review.click()
    await expect(body).toBeHidden()
    allowRefresh.resolve()
    await expect(transcript).toContainText('构建检查已刷新。')
    await expect(review).toBeVisible()
    await expect(body).toBeHidden()
    await expect(badge).toBeVisible()
    expect(focusBodies).toEqual([{ runId, conversationId: 5 }])
  } finally {
    allowFailures.resolve()
    allowRefresh.resolve()
    await server.stop()
    await server.cleanup()
  }
})

test('orchestrate:phase conversation edges animate only while generating or using tools and respect reduced motion', async ({ page }) => {
  const server = await startServer()
  const initial = phaseFrames('idle', 'tools', 'waiting')
  let snapshot = initial.snapshot
  try {
    const { focusBodies, abortRequests } = await routeChat(page, initial.chat, () => snapshot)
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
    // Only conversation edges animate. External tasks appear in the selected Map's details.
    await expect(tree.getByText('virtual', { exact: true })).toHaveCount(0)
    const virtual = page.getByRole('region', { name: '执行详情' }).getByLabel('节点 virtual 已启动')
    await expect(virtual).toBeVisible()
    await expect(virtual.locator('.orchestrate-tree-flow')).toHaveCount(0)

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
