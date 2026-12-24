import fs from 'node:fs'
import path from 'node:path'
import { expect, test } from '@playwright/test'
import type { Locator, Page, TestInfo } from '@playwright/test'
import { startServer } from '../../support/support'
import type { E2EServer } from '../../support/support'
import { expectDialogInsideViewport, expectNoHorizontalOverflow, swipe } from '../../support/ui'

const AGENTS = '/api/agents/console'
const agentId = 'f47ac10b-58cc-4372-a567-0e02b2c3d479'
const runId = 'tree-acceptance-run'
const evidenceRoot = process.env.HERDR_CONSOLE_EVIDENCE_DIR

type Phase = 'generating' | 'tools' | 'waiting' | 'after-run' | 'idle' | 'failed'

function evidencePath(testInfo: TestInfo, name: string) {
  const directory = evidenceRoot ? path.resolve(evidenceRoot) : testInfo.outputPath('h1-evidence')
  fs.mkdirSync(directory, { recursive: true })
  return path.join(directory, name)
}

function calls(latestReportBody?: string) {
  const rootCall = { callId: 'root-call', mapTitle: '根流程', conversationId: 1, status: 'active', nodes: [
    { nodeId: 'nested', status: 'launched', attemptId: 'child-call', execution: { kind: 'native', conversationId: 2 } },
    { nodeId: 'waiting', status: 'launched', attemptId: 'waiting-call', execution: { kind: 'native', conversationId: 3 } },
    { nodeId: 'pi-durable-external-leaf-9b1c', status: 'launched', attemptId: 'dispatch:review',
      execution: { kind: 'external', agentId: 'pi-durable-external-agent-0f7e2c41-9b1c' }, approved: 'auto', collected: true, latestReportBody },
    { nodeId: 'collect-results', status: 'unknown', attemptId: 'dispatch:script', execution: { kind: 'script', pid: 4242 } },
    { nodeId: 'finish', status: 'completed', attemptId: 'dispatch:end', execution: { kind: 'end' } },
  ] }
  const childCall = { callId: 'child-call', parentCallId: 'root-call', mapTitle: '子流程', conversationId: 2, status: 'active', nodes: [
    { nodeId: 'worker', status: 'completed', attemptId: 'dispatch:worker',
      execution: { kind: 'external', agentId: 'pi-durable-worker-agent-6ad4' }, collected: false },
  ] }
  const waitingCall = { callId: 'waiting-call', parentCallId: 'root-call', mapTitle: '等待流程', conversationId: 3, status: 'active', nodes: [] }
  return { rootCall, childCall, waitingCall }
}

const agent = { agentId, runId, dockId: 'acceptance-dock', name: 'Acceptance Agent', model: 'fixture/mechanical', thinking: 'medium',
  conversationId: 1, status: 'ready' }

function snapshotFor(focusedConversationId: number, phases: { conversationId: number; phase: Phase }[],
  { rootCall, childCall, waitingCall } = calls()) {
  return { ...agent, focusedConversationId, messages: [], tools: [], working: false,
    workflow: { calls: [rootCall, childCall, waitingCall] }, phases }
}

const transcripts: Record<string, string> = {
  '1': '根 conversation 的最新正文。',
  '2': '子 conversation 的最新正文。',
  '3': '等待中的 conversation 正文。',
}

async function openWorkspace(page: Page, server: E2EServer, initial: object, earlierRootMessages: string[] = []) {
  let snapshot = initial
  const rootMessages = [...earlierRootMessages, transcripts[String(agent.conversationId)]].map((text, index) =>
    ({ entryId: index + 1, role: 'assistant', text }))
  const focusBodies: Record<string, unknown>[] = []
  await page.route(url => url.pathname === AGENTS, route => route.request().method() === 'GET'
    ? route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ agents: [agent] }) })
    : route.continue())
  await page.route(url => url.pathname === AGENTS + '/events', route => route.fulfill({
    status: 200, headers: { 'content-type': 'text/event-stream', 'cache-control': 'no-cache' },
    body: `retry: 400\nevent: snapshot\ndata: ${JSON.stringify(snapshot)}\n\n`,
  }))
  await page.route(url => url.pathname.startsWith(AGENTS + '/history/'), route => {
    const requested = new URL(route.request().url()).searchParams.get('conversationId') ?? String(agent.conversationId)
    return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ ...agent,
      transcriptConversationId: Number(requested), messages: Number(requested) === agent.conversationId
        ? rootMessages : [{ entryId: Number(requested), role: 'assistant', text: transcripts[requested] }],
      tools: [], working: false }) })
  })
  await page.route(url => url.pathname === `${AGENTS}/${agentId}/focus`, route => {
    const body = route.request().postDataJSON() as Record<string, unknown>
    focusBodies.push(body)
    return route.fulfill({ status: 200, contentType: 'application/json',
      body: JSON.stringify({ agentId, runId, conversationId: body.conversationId }) })
  })
  await page.goto(server.baseURL)
  await page.getByRole('tab', { name: 'console', exact: true }).click()
  const tree = page.getByRole('region', { name: '会话树' })
  const toggle = page.getByRole('button', { name: '会话树', exact: true })
  const dialog = page.getByRole('dialog', { name: '编排详情' })
  const back = dialog.getByRole('button', { name: '返回会话树' })
  const transcript = page.getByRole('region', { name: '对话阅读区' })
  await expect(toggle).toBeVisible()
  await expect(transcript).toContainText(transcripts[String(agent.conversationId)])
  return { tree, toggle, dialog, back, transcript, focusBodies, update: (next: object) => { snapshot = next } }
}

async function animationState(control: Locator) {
  return control.locator('.console-tree-flow').evaluate(element => {
    const style = getComputedStyle(element)
    return { animationName: style.animationName, animationDuration: style.animationDuration,
      animationPlayState: style.animationPlayState }
  })
}

async function expectTreeFits(tree: Locator) {
  await expect(tree).toBeInViewport()
  const overflow = await tree.evaluate(tree => {
    window.scrollTo(500, 0)
    const scrolledTo = window.scrollX
    window.scrollTo(0, 0)
    return { innerWidth: window.innerWidth, documentScrollWidth: document.documentElement.scrollWidth,
      bodyScrollWidth: document.body.scrollWidth, treeScrollWidth: tree.scrollWidth, treeClientWidth: tree.clientWidth,
      scrolledTo }
  })
  expect(overflow.scrolledTo).toBe(0)
  expect(overflow.documentScrollWidth).toBeLessThanOrEqual(overflow.innerWidth)
  expect(overflow.bodyScrollWidth).toBeLessThanOrEqual(overflow.innerWidth)
  expect(overflow.treeScrollWidth).toBeLessThanOrEqual(overflow.treeClientWidth + 1)
  return overflow
}

test('console:390px keeps the session tree navigable without horizontal scrolling', async ({ page }, testInfo) => {
  const server = await startServer()
  try {
    await page.setViewportSize({ width: 390, height: 844 })
    const { tree, toggle, dialog, back, transcript, focusBodies, update } = await openWorkspace(page, server,
      snapshotFor(1, [{ conversationId: 1, phase: 'idle' }, { conversationId: 2, phase: 'generating' },
        { conversationId: 3, phase: 'waiting' }]))
    const root = tree.getByRole('button', { name: 'conversation', exact: true })
    const child = tree.getByRole('button', { name: 'Map manager 子流程' })
    const waiting = tree.getByRole('button', { name: 'Map manager 等待流程' })
    const execution = dialog.getByRole('region', { name: '执行详情' })
    const worker = execution.getByLabel('节点 worker 已交接')
    const external = execution.getByLabel('节点 pi-durable-external-leaf-9b1c 已启动')

    await expect(toggle).toHaveAttribute('aria-expanded', 'false')
    await expect(dialog).toBeHidden()
    const inspect = page.getByRole('button', { name: '执行详情', exact: true })
    await inspect.press('Enter')
    await expect(external).toBeVisible()
    await expect(tree).toBeHidden()
    await back.press('Enter')
    await expect(root).toHaveAttribute('aria-current', 'true')
    await expect(execution).toBeHidden()
    await expectTreeFits(tree)

    // Tab reaches the conversation edges in tree order.
    await page.keyboard.press('Tab')
    await root.focus()
    await page.keyboard.press('Tab')
    await expect(tree.getByRole('button', { name: '查看执行详情：conversation' })).toBeFocused()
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
    await expect(dialog).toBeHidden()
    await expect(transcript).toContainText(transcripts['2'])
    await toggle.press('Enter')
    await expect(child).toHaveAttribute('aria-current', 'true')
    await expect(child).toBeEnabled()
    await child.press('Tab')
    await expect(tree.getByRole('button', { name: '查看执行详情：子流程' })).toBeFocused()
    await page.keyboard.press('Tab')
    await expect(waiting).toBeFocused()
    await page.keyboard.press('Shift+Tab')
    await page.keyboard.press('Shift+Tab')
    await expect(child).toBeFocused()
    await page.keyboard.press('Space')
    await expect(dialog).toBeHidden()
    await inspect.press('Enter')
    await expect(worker).toBeVisible()
    await expect(external).toHaveCount(0)
    await execution.getByText('调用信息', { exact: true }).press('Tab')
    await expect(worker).toBeFocused()
    await page.keyboard.press('Space')
    const details = execution.getByRole('group', { name: '节点 worker 的详情' })
    await expect(details).toBeVisible()
    await expect(worker).toBeFocused()
    await expect(details).toBeInViewport()
    await details.getByText('技术详情').click()
    await expect(details.getByText('pi-durable-worker-agent-6ad4', { exact: true })).toBeVisible()
    await expectNoHorizontalOverflow(page)
    expect(await execution.evaluate(element => element.scrollWidth - element.clientWidth)).toBeLessThanOrEqual(1)
    await page.keyboard.press('Escape')
    await expect(transcript).toContainText(transcripts['2'])
    await inspect.press('Enter')
    await expect(details).toBeVisible()
    await worker.press('Space')
    await expect(details).toBeHidden()
    await back.press('Space')
    await expectTreeFits(tree)
    await expect(child).toHaveAttribute('aria-current', 'true')
    expect(focusBodies).toHaveLength(1)

    // The external leaf belongs to the root Manager, not the selected child.
    await root.press('Space')
    await expect.poll(() => focusBodies.length).toBe(2)
    expect(focusBodies[1]).toEqual({ runId, conversationId: 1 })
    update(snapshotFor(1, [{ conversationId: 1, phase: 'idle' }, { conversationId: 2, phase: 'generating' },
      { conversationId: 3, phase: 'waiting' }]))
    await expect(dialog).toBeHidden()
    await inspect.press('Enter')
    await external.press('Space')
    const externalDetails = execution.getByRole('group', { name: '节点 pi-durable-external-leaf-9b1c 的详情' })
    await expect(external).toBeFocused()
    await expect(externalDetails).toBeInViewport()
    await externalDetails.getByText('技术详情').click()
    await expect(externalDetails.getByText('pi-durable-external-agent-0f7e2c41-9b1c', { exact: true })).toBeVisible()
    await external.press('Space')
    await expect(externalDetails).toBeHidden()
    await back.press('Enter')
    await expect(root).toHaveAttribute('aria-current', 'true')
    await dialog.getByRole('button', { name: '关闭', exact: true }).press('Enter')
    await expect(dialog).toBeHidden()
    await expect(transcript).toContainText(transcripts['1'])
    expect(focusBodies).toHaveLength(2)
  } finally {
    await server.stop()
    await server.cleanup()
  }
})

test.describe('console:mobile drawer', () => {
  test.use({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true })

  test('long history scrolls with the page and restores the reading position after switching branches', async ({ page }) => {
    const server = await startServer()
    try {
      await page.setViewportSize({ width: 375, height: 667 })
      const { transcript, toggle, dialog, tree } = await openWorkspace(page, server, snapshotFor(1, []),
        Array.from({ length: 28 }, (_, index) => `第 ${index} 条历史记录`))
      const latest = transcript.getByText(transcripts['1'], { exact: true })
      const input = page.getByRole('textbox', { name: '消息' })
      await expect(latest).toBeInViewport({ ratio: 1 })
      await expect(page.getByRole('heading', { name: agent.name, exact: true })).toBeVisible()
      await toggle.tap()
      await page.getByRole('tab', { name: agent.name }).tap()
      await expect(page.getByText(agent.model, { exact: true })).toBeInViewport()
      await expect(page.getByText('思考 medium')).toBeInViewport()
      const singleLine = (await input.boundingBox())!.height
      await input.fill('第一行\n第二行\n第三行')
      await expect.poll(async () => (await input.boundingBox())!.height).toBeGreaterThan(singleLine)
      await expect(latest).toBeInViewport({ ratio: 1 })
      await expect(page.getByRole('button', { name: '发送', exact: true })).toBeInViewport({ ratio: 1 })
      const pageScroll = page.locator('.app-layout')
      const top = await pageScroll.evaluate(element => {
        element.scrollTop = Math.round((element.scrollHeight - element.clientHeight) / 2)
        return element.scrollTop
      })
      expect(top).toBeGreaterThan(0)
      const jump = page.getByRole('button', { name: '回到最新 ↓' })
      await expect(jump).toBeInViewport({ ratio: 1 })
      await expect(input).toBeInViewport({ ratio: 1 })
      await expect(latest).not.toBeInViewport()
      await toggle.tap()
      await tree.getByRole('button', { name: 'Map manager 子流程' }).tap()
      await expect(dialog).toBeHidden()
      await expect(transcript).toContainText(transcripts['2'])
      await expect(page.getByRole('heading', { name: '子流程', exact: true })).toBeVisible()
      await toggle.tap()
      await tree.getByRole('button', { name: 'conversation', exact: true }).tap()
      await expect(dialog).toBeHidden()
      await expect(page.getByRole('heading', { name: agent.name, exact: true })).toBeVisible()
      await expect(pageScroll).toHaveJSProperty('scrollTop', top)
      await expect(input).toHaveValue('第一行\n第二行\n第三行')
      await jump.tap()
      await expect(latest).toBeInViewport({ ratio: 1 })
      await expect(jump).toBeHidden()
      await page.getByRole('button', { name: '返回主导航' }).tap()
      await expect(page.getByRole('tab', { name: 'console', exact: true })).toBeInViewport()
    } finally {
      await server.stop()
      await server.cleanup()
    }
  })

  test('short keyboard viewport keeps the draft, transcript and retry feedback reachable', async ({ page }, info) => {
    const server = await startServer()
    try {
      const workflow = calls()
      workflow.rootCall.mapTitle = '需要进一步核实的长流程名称'.repeat(4)
      workflow.rootCall.nodes[2].status = 'failed'
      const { transcript } = await openWorkspace(page, server, snapshotFor(1, [], workflow),
        Array.from({ length: 20 }, (_, index) => `进度 ${index}`))
      const panel = page.getByRole('tabpanel', { name: agent.name, exact: true })
      const input = panel.getByRole('textbox', { name: '消息' })
      const send = panel.getByRole('button', { name: '发送', exact: true })
      await expect(panel.getByRole('button', { name: '1 失败' })).toBeVisible()
      await page.setViewportSize({ width: 320, height: 568 })
      await expectNoHorizontalOverflow(page)
      const release = panel.getByRole('button', { name: '释放会话', exact: true })
      const abort = panel.getByRole('button', { name: '中止', exact: true })
      await expect(release).toBeInViewport({ ratio: 1 })
      expect((await abort.boundingBox())!.y).toBe((await release.boundingBox())!.y)
      await input.tap()
      await input.fill('保留本次输入')
      await page.setViewportSize({ width: 390, height: 340 })
      await expect(input).toBeFocused()
      await expect(input).toBeInViewport({ ratio: 1 })
      await expect(send).toBeInViewport({ ratio: 1 })
      await expect(input).toHaveValue('保留本次输入')
      await page.route(`${server.baseURL}${AGENTS}/${agentId}/input`, route => route.abort())
      await send.tap()
      const retry = panel.getByRole('button', { name: '按同一请求重传' })
      const feedback = panel.getByRole('alert').filter({ hasText: '未确认输入是否提交' })
      await feedback.scrollIntoViewIfNeeded()
      await expect(feedback).toBeInViewport({ ratio: 1 })
      await expect(retry).toBeInViewport({ ratio: 1 })
      await expect(input).toHaveValue('保留本次输入')
      await expectNoHorizontalOverflow(page)
      await page.screenshot({ path: info.outputPath('short-retry.png') })
      await expect(transcript.getByText(transcripts['1'], { exact: true })).toBeInViewport({ ratio: 1 })
      await page.setViewportSize({ width: 390, height: 844 })
      await expect(feedback).toBeInViewport({ ratio: 1 })
    } finally {
      await server.stop()
      await server.cleanup()
    }
  })

  test('touch navigation preserves the chief draft and remembers only the drawer height', async ({ page }, info) => {
    const server = await startServer()
    try {
      const workflow = calls()
      const chief = { ...snapshotFor(1, [{ conversationId: 1, phase: 'idle' }, { conversationId: 2, phase: 'generating' },
        { conversationId: 3, phase: 'waiting' }], workflow), workflow: { calls: [
        { ...workflow.childCall, parentCallId: undefined }, { ...workflow.waitingCall, parentCallId: undefined },
      ] } }
      const { tree, toggle, dialog, back, transcript, focusBodies, update } = await openWorkspace(page, server, chief)
      const draft = page.getByRole('tabpanel', { name: agent.name, exact: true }).getByRole('textbox')
      const root = tree.getByRole('button', { name: 'conversation', exact: true })
      const manager = tree.getByRole('button', { name: 'Map manager 子流程' })
      const execution = dialog.getByRole('region', { name: '执行详情' })
      const worker = execution.getByLabel('节点 worker 已交接')
      const heightRatio = () => dialog.evaluate(element => element.getBoundingClientRect().height / window.innerHeight)
      const expand = dialog.getByRole('button', { name: '展开至全屏' })
      const shrink = dialog.getByRole('button', { name: '切换至半屏' })

      await expect(toggle).toHaveAttribute('aria-expanded', 'false')
      await expect(dialog).toBeHidden()
      await draft.tap()
      await draft.fill('chief 未发送的草稿')
      await toggle.tap()
      await expect(root).toHaveAttribute('aria-current', 'true')
      await expect(execution).toBeHidden()
      await expect(shrink).toBeVisible()
      await expectDialogInsideViewport(dialog)
      expect(await heightRatio()).toBeGreaterThan(0.95)
      await shrink.tap()
      await expect(expand).toBeVisible()
      const halfHeight = await heightRatio()
      expect(halfHeight).toBeGreaterThan(0.4)
      expect(halfHeight).toBeLessThan(0.7)
      await expectTreeFits(tree)
      await page.screenshot({ path: info.outputPath('06-tree.png') })

      await manager.tap()
      await expect(dialog).toBeHidden()
      await expect(transcript).toContainText(transcripts['2'])
      update({ ...chief, focusedConversationId: 2 })
      const inspect = page.getByRole('button', { name: '执行详情', exact: true })
      await inspect.tap()
      await expect(worker).toBeVisible()
      await expect(tree).toBeHidden()
      await back.tap()
      await expect(execution).toBeHidden()
      await expect(manager).toHaveAttribute('aria-current', 'true')
      await dialog.getByRole('button', { name: '关闭', exact: true }).tap()
      await expect(dialog).toBeHidden()
      await expect(transcript).toContainText(transcripts['2'])
      await expect(draft).toHaveValue('')
      await inspect.tap()
      await expect(worker).toBeVisible()
      await expect(tree).toBeHidden()
      await swipe(expand, { y: -160 })
      await expect(shrink).toBeVisible()
      await expect.poll(heightRatio).toBeGreaterThan(0.8)
      await expectDialogInsideViewport(dialog)
      await page.screenshot({ path: info.outputPath('06-details.png') })
      await swipe(shrink, { y: 160 })
      await expect(dialog).toBeHidden()
      await expect(transcript).toContainText(transcripts['2'])

      await page.getByRole('tab', { name: '历史', exact: true }).tap()
      await page.getByRole('tab', { name: '对话', exact: true }).tap()
      await expect(toggle).toHaveAttribute('aria-expanded', 'false')
      await expect(dialog).toBeHidden()
      await inspect.tap()
      await expect(worker).toBeVisible()
      await expect(shrink).toBeVisible()
      await expect.poll(heightRatio).toBeGreaterThan(0.8)
      await back.tap()
      expect(focusBodies).toEqual([{ runId, conversationId: 2 }])
      await root.tap()
      await expect(dialog).toBeHidden()
      update(chief)
      await expect(transcript).toContainText(transcripts['1'])
      await expect(draft).toHaveValue('chief 未发送的草稿')
      expect(focusBodies).toEqual([{ runId, conversationId: 2 }, { runId, conversationId: 1 }])

      await draft.tap()
      await page.setViewportSize({ width: 390, height: 460 })
      await draft.tap()
      await expect(draft).toBeFocused()
      await expect(draft).toBeInViewport({ ratio: 1 })
      await page.keyboard.press('End')
      await page.keyboard.insertText('，继续编辑')
      await expect(draft).toHaveValue('chief 未发送的草稿，继续编辑')
      const send = page.getByRole('button', { name: '发送', exact: true })
      await expect(send).toBeEnabled()
      await expect(send).toBeInViewport({ ratio: 1 })
      await expectNoHorizontalOverflow(page)
    } finally {
      await server.stop()
      await server.cleanup()
    }
  })
})

test('console:desktop restores reading positions, disclosures and drafts across Manager navigation', async ({ page }, info) => {
  const server = await startServer()
  try {
    await page.setViewportSize({ width: 1440, height: 900 })
    const report = Array.from({ length: 20 }, (_, index) => `审查项目 ${index + 1} 的执行结果已核对。`).join('\n')
    const parent = snapshotFor(1, [], calls(report))
    const child = { ...parent, focusedConversationId: 2 }
    const { tree, focusBodies, update } = await openWorkspace(page, server, parent,
      Array.from({ length: 20 }, (_, index) => `根流程第 ${index + 1} 条进度记录。`))
    const transcript = page.getByRole('region', { name: '对话阅读区' })
    const execution = page.getByRole('region', { name: '执行详情' })
    const draft = page.getByRole('textbox', { name: '消息', exact: true })
    const jump = execution.getByRole('button', { name: '进入子 Map 子流程', exact: true })
    const review = execution.getByRole('group', { name: '节点 pi-durable-external-leaf-9b1c 的详情' })
    const script = execution.getByRole('group', { name: '节点 collect-results 的详情' })

    await draft.fill('父流程未发送的草稿')
    const preview = tree.getByRole('button', { name: '查看执行详情：子流程', exact: true })
    const manager = tree.getByRole('button', { name: 'Map manager 子流程' })
    await manager.hover()
    await expect(manager).toHaveCSS('text-decoration-line', 'none')
    await manager.press('Tab')
    await expect(preview).toBeFocused()
    const normalSurface = await execution.evaluate(element => getComputedStyle(element).backgroundColor)
    await preview.click()
    await expect(preview).toHaveAttribute('aria-pressed', 'true')
    await expect(execution).not.toHaveCSS('background-color', normalSurface)
    await expect(execution).toHaveAttribute('data-detached', 'true')
    const worker = execution.getByLabel('节点 worker 已交接')
    await expect(worker).toBeVisible()
    await worker.hover()
    await expect(worker.getByText('worker', { exact: true })).toHaveCSS('text-decoration-line', 'none')
    await page.screenshot({ path: info.outputPath('manager-preview.png') })
    await expect(transcript).toContainText(transcripts['1'])
    await expect(draft).toHaveValue('父流程未发送的草稿')
    expect(focusBodies).toEqual([])
    await tree.getByRole('button', { name: 'conversation', exact: true }).click()
    await expect(execution).not.toHaveAttribute('data-detached')
    await expect(execution).toHaveCSS('background-color', normalSurface)
    await expect(preview).toHaveAttribute('aria-pressed', 'false')
    await execution.getByText('调用信息', { exact: true }).click()
    await execution.getByLabel('节点 pi-durable-external-leaf-9b1c 已启动').click()
    await expect(review.getByText(report, { exact: true })).toBeVisible()
    await execution.getByLabel('节点 collect-results 状态未知').click()
    await script.getByText('技术详情').click()
    await expect(script.getByText('4242', { exact: true })).toBeVisible()
    const reading = await transcript.evaluate(element => {
      element.scrollTop = (element.scrollHeight - element.clientHeight) / 2
      return { top: element.scrollTop, fromBottom: element.scrollHeight - element.clientHeight - element.scrollTop }
    })
    expect(reading.top).toBeGreaterThan(0)
    expect(reading.fromBottom).toBeGreaterThan(64)
    await expect(page.getByRole('button', { name: '回到最新 ↓' })).toBeVisible()
    const detailsTop = await execution.evaluate(element => {
      element.scrollTop = 80
      return element.scrollTop
    })
    expect(detailsTop).toBeGreaterThan(0)
    await expect(jump).toBeInViewport({ ratio: 1 })

    await jump.click()
    await expect(tree.getByRole('button', { name: 'Map manager 子流程' })).toHaveAttribute('aria-current', 'true')
    update(child)
    await expect(transcript).toContainText(transcripts['2'])
    await expect(execution.getByLabel('节点 worker 已交接')).toBeVisible()
    await expect(draft).toHaveValue('')
    await draft.fill('子流程未发送的草稿')
    await page.getByRole('button', { name: '返回父 Manager', exact: true }).click()
    await expect(tree.getByRole('button', { name: 'conversation', exact: true })).toHaveAttribute('aria-current', 'true')
    update(parent)
    await expect(transcript).toContainText(transcripts['1'])
    await expect(draft).toHaveValue('父流程未发送的草稿')
    await expect(execution.getByText('root-call', { exact: true })).toBeVisible()
    await expect(review.getByText(report, { exact: true })).toBeVisible()
    await expect(script.getByText('4242', { exact: true })).toBeVisible()
    await expect(transcript).toHaveJSProperty('scrollTop', reading.top)
    await expect(execution).toHaveJSProperty('scrollTop', detailsTop)
    await expect(jump).toBeInViewport({ ratio: 1 })
    const screenshot = info.outputPath('restored-parent-manager.png')
    await page.screenshot({ path: screenshot })
    await info.attach('restored-parent-manager', { path: screenshot, contentType: 'image/png' })

    await jump.click()
    await expect(transcript).toContainText(transcripts['2'])
    update(child)
    await expect(draft).toHaveValue('子流程未发送的草稿')
    expect(focusBodies).toEqual([{ runId, conversationId: 2 }, { runId, conversationId: 1 }, { runId, conversationId: 2 }])
  } finally {
    await server.stop()
    await server.cleanup()
  }
})

test('console:desktop resizes independent reading panes and restores width after a collapsed reload', async ({ page }, info) => {
  const server = await startServer()
  try {
    const desktop = { width: 1440, height: 1100 }
    await page.setViewportSize(desktop)
    const report = Array.from({ length: 40 }, (_, i) => `第 ${i + 1} 项审查结果已核对。`).join('\n')
    const workflow = calls(report)
    const managers = Array.from({ length: 32 }, (_, i) => ({ ...workflow.waitingCall,
      callId: `review-${i + 1}`, mapTitle: `审查流程 ${i + 1}`, conversationId: i + 4 }))
    workflow.rootCall.nodes.unshift(...managers.map(({ callId, conversationId }) => ({
      nodeId: callId, status: 'launched', attemptId: callId, execution: { kind: 'native', conversationId },
    })))
    const snapshot = snapshotFor(1, [], workflow)
    snapshot.workflow.calls.push(...managers)
    const { tree } = await openWorkspace(page, server, snapshot,
      Array.from({ length: 24 }, (_, i) => `根流程第 ${i + 1} 条进度记录。`))
    const conversation = page.getByRole('tabpanel', { name: agent.name, exact: true })
    const execution = conversation.getByRole('region', { name: '执行详情' })
    const transcript = conversation.getByRole('region', { name: '对话阅读区' })
    const latest = transcript.getByText(transcripts['1'], { exact: true })
    const draft = conversation.getByRole('textbox')
    const send = conversation.getByRole('button', { name: '发送', exact: true })
    const toggle = conversation.getByRole('button', { name: '执行详情', exact: true })
    const separator = conversation.getByRole('separator', { name: '调整执行详情宽度' })
    const panelWidth = () => execution.evaluate(element => Math.round(element.getBoundingClientRect().width))
    const navigation = page.getByRole('complementary', { name: '打开的会话' })
    const left = page.getByRole('separator', { name: '调整会话列表宽度' })
    await expect(separator).toHaveAttribute('aria-orientation', 'vertical')
    const initial = await panelWidth()
    const leftWidth = await navigation.evaluate(element => element.clientWidth)
    await left.press('ArrowRight')
    await expect(navigation).toHaveJSProperty('clientWidth', leftWidth + 16)
    await left.press('ArrowLeft')
    await execution.getByLabel('节点 pi-durable-external-leaf-9b1c 已启动').click()
    const fullReport = execution.getByText(report, { exact: true })
    await expect(fullReport).toBeVisible()
    await expect(latest).toBeInViewport()
    const panes = [navigation, execution, transcript]
    for (const [index, pane] of panes.entries()) {
      const before = await Promise.all(panes.map(region => region.evaluate(element => element.scrollTop)))
      await pane.hover()
      await page.mouse.wheel(0, pane === transcript ? -240 : 240)
      await expect(pane).not.toHaveJSProperty('scrollTop', before[index])
      for (const [otherIndex, other] of panes.entries()) {
        if (other !== pane) await expect(other).toHaveJSProperty('scrollTop', before[otherIndex])
      }
    }
    await expect(fullReport).toBeInViewport()
    await expect(conversation.getByRole('button', { name: '回到最新 ↓' })).toBeVisible()

    await draft.fill('调整宽度前的草稿')
    const handle = (await separator.boundingBox())!
    const x = handle.x + handle.width / 2
    const y = handle.y + handle.height / 2
    await page.mouse.move(x, y)
    await page.mouse.down()
    await page.mouse.move(x - 80, y, { steps: 8 })
    await page.mouse.up()
    const resized = initial + 80
    await expect.poll(panelWidth).toBe(resized)
    await expect(draft).toHaveValue('调整宽度前的草稿')
    await expect(draft).toBeInViewport({ ratio: 1 })
    const screenshot = info.outputPath('05-resized.png')
    await page.screenshot({ path: screenshot })
    await info.attach('05-resized', { path: screenshot, contentType: 'image/png' })

    await toggle.click()
    await expect(separator).toBeHidden()
    await expect(draft).toHaveValue('调整宽度前的草稿')
    await page.reload()
    await page.getByRole('tab', { name: 'console', exact: true }).click()
    await expect(toggle).toHaveAttribute('aria-expanded', 'false')
    await expect(tree).toBeVisible()
    await expect(execution).toBeHidden()
    await expect(separator).toBeHidden()
    await toggle.click()
    await expect(tree).toBeInViewport()
    await expect(execution).toBeInViewport()
    await expect.poll(panelWidth).toBe(resized)
    await separator.press('ArrowRight')
    await expect.poll(panelWidth).toBe(resized - 16)
    await separator.press('ArrowLeft')
    await expect.poll(panelWidth).toBe(resized)

    await page.setViewportSize({ width: 980, height: 680 })
    await expect.poll(panelWidth).toBeLessThan(resized)
    await expect(latest).toBeInViewport({ ratio: 1 })
    await expect(draft).toBeInViewport({ ratio: 1 })
    const text = '缩小窗口后继续审查'
    await draft.fill(text)
    await expect(send).toBeInViewport({ ratio: 1 })
    const inputs: unknown[] = []
    await page.route(url => url.pathname === `${AGENTS}/${agentId}/input`, route => {
      const body = route.request().postDataJSON()
      inputs.push(body)
      return route.fulfill({ json: { agentId, runId, requestId: body.requestId, submissionId: 1 } })
    })
    await send.click()
    await expect(draft).toHaveValue('')
    expect(inputs).toEqual([expect.objectContaining({ runId, conversationId: 1, text })])
    await page.setViewportSize(desktop)
    await expect.poll(panelWidth).toBe(resized)
    await expect(latest).toBeInViewport({ ratio: 1 })
    await expect(draft).toBeInViewport({ ratio: 1 })
  } finally {
    await server.stop()
    await server.cleanup()
  }
})

test('console:H1 evidence covers responsive widths, node and panel expansion, animation and reduced motion', async ({ page }, testInfo) => {
  const server = await startServer()
  const requireEvidence = Boolean(evidenceRoot)
  if (requireEvidence) await page.context().tracing.start({ screenshots: true, snapshots: true, sources: true })
  try {
    await page.setViewportSize({ width: 1440, height: 900 })
    const { tree, toggle, dialog, back } = await openWorkspace(page, server,
      snapshotFor(1, [{ conversationId: 1, phase: 'idle' }, { conversationId: 2, phase: 'generating' },
        { conversationId: 3, phase: 'waiting' }]))
    const root = tree.getByRole('button', { name: 'conversation', exact: true })
    const child = tree.getByRole('button', { name: 'Map manager 子流程' })
    const waiting = tree.getByRole('button', { name: 'Map manager 等待流程' })
    await expect(root).toHaveAttribute('aria-current', 'true')
    await expect(child).toContainText('生成中')
    await expect(waiting).toContainText('等待中')

    const running = await animationState(child)
    const paused = await animationState(waiting)
    expect(running.animationName).toBe('console-tree-flow')
    expect(running.animationPlayState).toBe('running')
    expect(paused.animationName).toBe('none')

    if (requireEvidence) await page.screenshot({ path: evidencePath(testInfo, 'h1-1440-root-child-external-running.png') })
    await page.setViewportSize({ width: 768, height: 900 })
    if (requireEvidence) await page.screenshot({ path: evidencePath(testInfo, 'h1-768-root-child-external-running.png') })
    await page.setViewportSize({ width: 390, height: 844 })
    await expect(toggle).toHaveAttribute('aria-expanded', 'false')
    await page.getByRole('button', { name: '执行详情', exact: true }).click()
    await expect(dialog.getByLabel('节点 pi-durable-external-leaf-9b1c 已启动')).toBeVisible()
    await back.click()
    await expect(root).toHaveAttribute('aria-current', 'true')
    await expect(child).toContainText('生成中')
    await expect(waiting).toContainText('等待中')
    const overflow = await expectTreeFits(tree)
    if (requireEvidence) await page.screenshot({ path: evidencePath(testInfo, 'h1-390-root-child-external-running.png') })
    await dialog.getByRole('button', { name: '关闭', exact: true }).click()

    await page.setViewportSize({ width: 1440, height: 900 })
    await page.emulateMedia({ reducedMotion: 'reduce' })
    await expect.poll(async () => (await animationState(child)).animationName).toBe('none')
    const reduced = await animationState(child)
    expect(reduced.animationName).toBe('none')
    await expect(child).toContainText('生成中')
    await expect(waiting).toContainText('等待中')
    if (requireEvidence) await page.screenshot({ path: evidencePath(testInfo, 'h1-reduced-motion.png') })
    await page.emulateMedia({ reducedMotion: 'no-preference' })
    await expect.poll(async () => (await animationState(child)).animationName).toBe('console-tree-flow')

    const execution = page.getByRole('region', { name: '执行详情' })
    const external = execution.getByLabel('节点 pi-durable-external-leaf-9b1c 已启动')
    await external.click()
    await expect(execution.getByRole('group', { name: '节点 pi-durable-external-leaf-9b1c 的详情' })).toBeVisible()
    if (requireEvidence) await page.screenshot({ path: evidencePath(testInfo, 'h1-1440-node-details.png') })
    await toggle.click()
    await expect(toggle).toHaveAttribute('aria-expanded', 'false')
    await expect(tree).toBeHidden()
    await expect(execution).toBeVisible()
    await toggle.click()
    await expect(toggle).toHaveAttribute('aria-expanded', 'true')
    await expect(root).toHaveAttribute('aria-current', 'true')
    await expect(external).toBeVisible()
    await expect(external).toContainText('已启动')
    if (requireEvidence) await page.screenshot({ path: evidencePath(testInfo, 'h1-1440-execution-details.png') })

    if (requireEvidence) await tree.screenshot({ path: evidencePath(testInfo, 'h1-1440-running-and-waiting-edges.png') })

    if (requireEvidence) {
      fs.writeFileSync(evidencePath(testInfo, 'h1-animation-states.json'), JSON.stringify({
        generatedAt: new Date().toISOString(),
        fixture: { agentId, runId, focusedConversationId: 1 },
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
