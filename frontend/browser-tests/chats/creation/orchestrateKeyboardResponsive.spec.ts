import fs from 'node:fs'
import path from 'node:path'
import { expect, test } from '@playwright/test'
import type { Locator, Page, TestInfo } from '@playwright/test'
import { startServer } from '../../support/support'
import type { E2EServer } from '../../support/support'

const CHATS = '/api/chats/orchestrate'
const chatId = 'f47ac10b-58cc-4372-a567-0e02b2c3d479'
const runId = 'tree-acceptance-run'
const evidenceRoot = process.env.HERDR_ORCHESTRATE_EVIDENCE_DIR

type Phase = 'generating' | 'tools' | 'waiting' | 'after-run' | 'idle' | 'failed'

function evidencePath(testInfo: TestInfo, name: string) {
  const directory = evidenceRoot ? path.resolve(evidenceRoot) : testInfo.outputPath('h1-evidence')
  fs.mkdirSync(directory, { recursive: true })
  return path.join(directory, name)
}

function calls() {
  const rootCall = { callId: 'root-call', mapTitle: '根流程', conversationId: 1, status: 'active', nodes: [
    { nodeId: 'nested', status: 'launched', attemptId: 'child-call', execution: { kind: 'native', conversationId: 2 } },
    { nodeId: 'waiting', status: 'launched', attemptId: 'waiting-call', execution: { kind: 'native', conversationId: 3 } },
    { nodeId: 'pi-durable-external-leaf-9b1c', status: 'launched', attemptId: 'dispatch:review',
      execution: { kind: 'external', chatId: 'pi-durable-external-chat-0f7e2c41-9b1c' }, approved: 'auto', collected: true },
    { nodeId: 'collect-results', status: 'unknown', attemptId: 'dispatch:script', execution: { kind: 'script', pid: 4242 } },
    { nodeId: 'finish', status: 'completed', attemptId: 'dispatch:end', execution: { kind: 'end' } },
  ] }
  const childCall = { callId: 'child-call', parentCallId: 'root-call', mapTitle: '子流程', conversationId: 2, status: 'active', nodes: [
    { nodeId: 'worker', status: 'completed', attemptId: 'dispatch:worker',
      execution: { kind: 'external', chatId: 'pi-durable-worker-chat-6ad4' }, collected: false },
  ] }
  const waitingCall = { callId: 'waiting-call', parentCallId: 'root-call', mapTitle: '等待流程', conversationId: 3, status: 'active', nodes: [] }
  return { rootCall, childCall, waitingCall }
}

const chat = { chatId, runId, zoneId: 'acceptance-zone', name: 'Acceptance Chat', model: 'fixture/mechanical', thinking: 'medium',
  conversationId: 1, status: 'ready' }

function snapshotFor(focusedConversationId: number, phases: { conversationId: number; phase: Phase }[]) {
  const { rootCall, childCall, waitingCall } = calls()
  return { ...chat, focusedConversationId, messages: [], tools: [], working: false,
    workflow: { calls: [rootCall, childCall, waitingCall] }, phases }
}

const transcripts: Record<string, string> = {
  '1': '根 conversation 的最新正文。',
  '2': '子 conversation 的最新正文。',
  '3': '等待中的 conversation 正文。',
}

async function openTree(page: Page, server: E2EServer, initial: object) {
  let snapshot = initial
  const focusBodies: Record<string, unknown>[] = []
  await page.route(url => url.pathname === CHATS, route => route.request().method() === 'GET'
    ? route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ chats: [chat] }) })
    : route.continue())
  await page.route(url => url.pathname === CHATS + '/events', route => route.fulfill({
    status: 200, headers: { 'content-type': 'text/event-stream', 'cache-control': 'no-cache' },
    body: `retry: 400\nevent: snapshot\ndata: ${JSON.stringify(snapshot)}\n\n`,
  }))
  await page.route(url => url.pathname.startsWith(CHATS + '/history/'), route => {
    const requested = new URL(route.request().url()).searchParams.get('conversationId') ?? String(chat.conversationId)
    return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ ...chat,
      transcriptConversationId: Number(requested), messages: [{ entryId: Number(requested), role: 'assistant',
        text: transcripts[requested] }], tools: [], working: false }) })
  })
  await page.route(url => url.pathname === `${CHATS}/${chatId}/focus`, route => {
    const body = route.request().postDataJSON() as Record<string, unknown>
    focusBodies.push(body)
    return route.fulfill({ status: 200, contentType: 'application/json',
      body: JSON.stringify({ chatId, runId, conversationId: body.conversationId }) })
  })
  await page.goto(server.baseURL)
  await page.getByRole('tab', { name: 'orchestrate', exact: true }).click()
  const tree = page.getByRole('region', { name: '会话树' })
  await expect(tree).toBeVisible()
  await expect(page.getByRole('region', { name: '对话阅读区' })).toContainText(transcripts[String(chat.conversationId)])
  return { tree, focusBodies, update: (next: object) => { snapshot = next } }
}

async function animationState(control: Locator) {
  return control.locator('.orchestrate-tree-flow').evaluate(element => {
    const style = getComputedStyle(element)
    return { animationName: style.animationName, animationDuration: style.animationDuration,
      animationPlayState: style.animationPlayState }
  })
}

async function horizontalOverflow(page: Page) {
  return page.evaluate(() => {
    const tree = document.querySelector<HTMLElement>('.orchestrate-session-tree')!
    window.scrollTo(500, 0)
    const scrolledTo = window.scrollX
    window.scrollTo(0, 0)
    return { innerWidth: window.innerWidth, documentScrollWidth: document.documentElement.scrollWidth,
      bodyScrollWidth: document.body.scrollWidth, treeScrollWidth: tree.scrollWidth, treeClientWidth: tree.clientWidth,
      scrolledTo }
  })
}

test('orchestrate:390px keeps the session tree navigable without horizontal scrolling', async ({ page }, testInfo) => {
  const server = await startServer()
  try {
    await page.setViewportSize({ width: 390, height: 844 })
    const { tree, focusBodies, update } = await openTree(page, server,
      snapshotFor(1, [{ conversationId: 1, phase: 'idle' }, { conversationId: 2, phase: 'generating' },
        { conversationId: 3, phase: 'waiting' }]))
    const root = tree.getByRole('button', { name: '根 conversation' })
    const child = tree.getByRole('button', { name: 'Map manager 子流程' })
    const workerEndpoint = tree.getByRole('button', { name: '节点 worker completed' })
    const nestedEndpoint = tree.getByRole('button', { name: /^节点 pi-durable-external-leaf/ })

    const initialOverflow = await horizontalOverflow(page)
    expect(initialOverflow.scrolledTo).toBe(0)
    expect(initialOverflow.documentScrollWidth).toBeLessThanOrEqual(initialOverflow.innerWidth)
    expect(initialOverflow.bodyScrollWidth).toBeLessThanOrEqual(initialOverflow.innerWidth)
    expect(initialOverflow.treeScrollWidth).toBeLessThanOrEqual(initialOverflow.treeClientWidth + 1)

    // Tab reaches the conversation edges and node endpoints in tree order.
    await page.keyboard.press('Tab')
    await root.focus()
    await page.keyboard.press('Tab')
    await expect(child).toBeFocused()
    await expect(child).toBeInViewport()
    const focusStyle = await child.evaluate(element => {
      const style = getComputedStyle(element)
      return { style: style.outlineStyle, width: style.outlineWidth, color: style.outlineColor }
    })
    expect(focusStyle.style).toBe('solid')
    expect(parseFloat(focusStyle.width)).toBeGreaterThanOrEqual(2)
    expect(focusStyle.color).not.toBe('rgba(0, 0, 0, 0)')
    if (evidenceRoot) await page.screenshot({ path: evidencePath(testInfo, 'h1-390-focus-visible.png') })

    // Enter activates the conversation edge and switches the body target.
    await page.keyboard.press('Enter')
    await expect.poll(() => focusBodies.length).toBe(1)
    expect(focusBodies[0]).toEqual({ runId, conversationId: 2 })
    update(snapshotFor(2, [{ conversationId: 1, phase: 'idle' }, { conversationId: 2, phase: 'generating' },
      { conversationId: 3, phase: 'waiting' }]))
    await expect(child).toHaveAttribute('aria-current', 'true')
    await expect(page.getByRole('region', { name: '对话阅读区' })).toContainText(transcripts['2'])
    await expect(child).toBeEnabled()

    // Tab reaches the node endpoint; Space expands and collapses its inline details.
    await child.focus()
    await page.keyboard.press('Tab')
    await expect(workerEndpoint).toBeFocused()
    await page.keyboard.press(' ')
    const details = tree.getByRole('group', { name: '节点 worker 的详情' })
    await expect(details).toBeVisible()
    await expect(details).toBeInViewport()
    await expect(details).toContainText('pi-durable-worker-chat-6ad4')
    await expect(page.getByRole('region', { name: '对话阅读区' })).toContainText(transcripts['2'])
    const expandedOverflow = await horizontalOverflow(page)
    expect(expandedOverflow.documentScrollWidth).toBeLessThanOrEqual(expandedOverflow.innerWidth)
    expect(expandedOverflow.treeScrollWidth).toBeLessThanOrEqual(expandedOverflow.treeClientWidth + 1)
    await page.keyboard.press(' ')
    await expect(details).not.toBeVisible()

    // The rest of the tree remains reachable and the root edge is selectable again.
    await nestedEndpoint.focus()
    await page.keyboard.press(' ')
    const nestedDetails = tree.getByRole('group', { name: /^节点 pi-durable-external-leaf/ })
    await expect(nestedDetails).toBeInViewport()
    await expect(nestedDetails).toContainText('pi-durable-external-chat-0f7e2c41-9b1c')
    await page.keyboard.press(' ')
    await root.focus()
    await page.keyboard.press(' ')
    await expect.poll(() => focusBodies.length).toBe(2)
    expect(focusBodies[1]).toEqual({ runId, conversationId: 1 })
  } finally {
    await server.stop()
    await server.cleanup()
  }
})

test('orchestrate:H1 evidence covers responsive widths, endpoint and summary expansion, animation and reduced motion', async ({ page }, testInfo) => {
  const server = await startServer()
  const requireEvidence = Boolean(evidenceRoot)
  if (requireEvidence) await page.context().tracing.start({ screenshots: true, snapshots: true, sources: true })
  try {
    await page.setViewportSize({ width: 1440, height: 900 })
    const { tree } = await openTree(page, server,
      snapshotFor(1, [{ conversationId: 1, phase: 'idle' }, { conversationId: 2, phase: 'generating' },
        { conversationId: 3, phase: 'waiting' }]))
    const root = tree.getByRole('button', { name: '根 conversation' })
    const child = tree.getByRole('button', { name: 'Map manager 子流程' })
    const waiting = tree.getByRole('button', { name: 'Map manager 等待流程' })
    await expect(root).toHaveAttribute('aria-current', 'true')
    await expect(child).toContainText('生成中')
    await expect(waiting).toContainText('等待中')

    const running = await animationState(child)
    const paused = await animationState(waiting)
    expect(running.animationName).toBe('orchestrate-tree-flow')
    expect(running.animationPlayState).toBe('running')
    expect(paused.animationName).toBe('none')

    if (requireEvidence) await page.screenshot({ path: evidencePath(testInfo, 'h1-1440-root-child-external-running.png') })
    await page.setViewportSize({ width: 768, height: 900 })
    if (requireEvidence) await page.screenshot({ path: evidencePath(testInfo, 'h1-768-root-child-external-running.png') })
    await page.setViewportSize({ width: 390, height: 844 })
    const overflow = await horizontalOverflow(page)
    expect(overflow.documentScrollWidth).toBeLessThanOrEqual(overflow.innerWidth)
    expect(overflow.treeScrollWidth).toBeLessThanOrEqual(overflow.treeClientWidth + 1)
    if (requireEvidence) await page.screenshot({ path: evidencePath(testInfo, 'h1-390-root-child-external-running.png') })

    await page.setViewportSize({ width: 1440, height: 900 })
    await page.emulateMedia({ reducedMotion: 'reduce' })
    await expect.poll(async () => (await animationState(child)).animationName).toBe('none')
    const reduced = await animationState(child)
    expect(reduced.animationName).toBe('none')
    await expect(child).toContainText('生成中')
    await expect(waiting).toContainText('等待中')
    if (requireEvidence) await page.screenshot({ path: evidencePath(testInfo, 'h1-reduced-motion.png') })
    await page.emulateMedia({ reducedMotion: 'no-preference' })
    await expect.poll(async () => (await animationState(child)).animationName).toBe('orchestrate-tree-flow')

    await tree.getByRole('button', { name: /^节点 pi-durable-external-leaf/ }).click()
    await expect(tree.getByRole('group', { name: /^节点 pi-durable-external-leaf/ })).toBeVisible()
    if (requireEvidence) await page.screenshot({ path: evidencePath(testInfo, 'h1-1440-node-endpoint-details.png') })
    const summary = page.getByText('运行概要 · 3', { exact: true })
    await summary.click()
    await expect(page.getByText('pi-durable-external-leaf-9b1c · launched')).toBeVisible()
    if (requireEvidence) await page.screenshot({ path: evidencePath(testInfo, 'h1-1440-run-summary.png') })

    if (requireEvidence) await tree.screenshot({ path: evidencePath(testInfo, 'h1-1440-running-and-waiting-edges.png') })

    if (requireEvidence) {
      fs.writeFileSync(evidencePath(testInfo, 'h1-animation-states.json'), JSON.stringify({
        generatedAt: new Date().toISOString(),
        fixture: { chatId, runId, focusedConversationId: 1 },
        runningEdge: { mapTitle: '子流程', phase: 'generating', label: '生成中', ...running },
        waitingEdge: { mapTitle: '等待流程', phase: 'waiting', label: '等待中', ...paused },
        reducedMotion: { media: 'prefers-reduced-motion: reduce', runningEdge: { ...reduced, label: '生成中' } },
        viewport390: overflow,
      }, null, 2))
      await page.context().tracing.stop({ path: evidencePath(testInfo, 'h1-trace.zip') })
    }
  } finally {
    if (requireEvidence && !fs.existsSync(evidencePath(testInfo, 'h1-trace.zip'))) {
      await page.context().tracing.stop({ path: evidencePath(testInfo, 'h1-trace.zip') }).catch(() => {})
    }
    await server.stop()
    await server.cleanup()
  }
})
