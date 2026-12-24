import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'

import { expect, test } from '@playwright/test'
import type { Locator, Page } from '@playwright/test'

import { registerAgent, startServer, type E2EServer, type TaskView } from '../support/support'
import {
  activate,
  expectDialogInsideViewport,
  expectDraftAfterDoubleEscape,
  expectNoHorizontalOverflow,
  jsonPost,
  saveTask,
  scrollToDialogAction,
  selectAgentOption,
  switchToTaskList,
  dockRowFor,
} from '../support/ui'

/**
 * 电脑与手机尺寸下的真实浏览器工作流（P45 / H2 的自动部分）。
 *
 * 桌面与移动各用一份独立服务、独立目录和真实浏览器完成同一组操作：Task 新增、读取、编辑、删除，
 * 以及从 Dock 打开发起弹窗、选择 Task、键盘输入、提交、观察两个阶段和成功/失败结果。移动尺寸另外
 * 检查没有横向溢出、弹窗在视口内可滚动、关键控件保持触控目标，并用触摸事件点按。
 *
 * 手机实机体验（H2）仍需用户确认；本文件只证明窄屏真实浏览器的可用性，不冒充真机结论。
 */

type Profile = {
  label: string
  viewport: { width: number; height: number }
  isMobile: boolean
  hasTouch: boolean
}

const PROFILES: Profile[] = [
  {
    label: '桌面',
    viewport: { width: 1280, height: 900 },
    isMobile: false,
    hasTouch: false,
  },
  {
    // 常见手机纵向尺寸；触摸与移动视口都打开，但不以尺寸仿真声称真机通过。
    label: '移动',
    viewport: { width: 390, height: 844 },
    isMobile: true,
    hasTouch: true,
  },
]

const TASK = { name: '发布检查',
harness: 'pi',
taskType: 'normal',
model: 'gpt-6.1-sol',
thinking: 'high',
skill: 'code-review', prompt: '第一行：检查登录\n第二行：保留 "引号" 与反斜杠 \\' }

const EDITED = { name: '发布检查（改）',
harness: 'omp',
taskType: 'normal',
model: 'deepseek-flash',
thinking: 'high',
skill: 'teach', prompt: '编辑后的第一行\n编辑后的第二行' }

const LAUNCH_TASK = { name: '创建用',
harness: 'omp',
taskType: 'normal',
model: 'default',
thinking: 'default',
skill: null, prompt: '' }

const MULTILINE_INPUT = '第一行任务：检查登录\n第二行任务：保留缩进\n第三行任务：完成'

let server: E2EServer | null = null
let dockRoot: string | null = null

test.afterEach(async () => {
  try { await server?.cleanup() }
  finally {
    server = null
    if (dockRoot !== null) {
      fs.rmSync(dockRoot, { recursive: true, force: true })
      dockRoot = null
    }
  }
})

/** 预建一个普通目录并登记到真实服务。 */
async function prepareDock(baseURL: string) {
  dockRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'pi-argonauts mobile workflow '))
  const directory = path.join(dockRoot, 'alpha')
  fs.mkdirSync(directory)
  const listed = await jsonPost(baseURL, '/api/docks', { id: 'test/dock', path: directory })
  return { dock: listed.docks[0].id as string, cwd: directory }
}

function taskFields(view: TaskView) {
  const { id: _id, ...fields } = view
  return fields
}

/**
 * 弹窗内的可操作控件保持手机触控目标，文本输入使用不触发 iOS 聚焦缩放的 16px 以上字号。
 */
async function expectTouchTargets(dialog: Locator) {
  const controls = await dialog.locator('button, select, input, textarea').evaluateAll((nodes) =>
    nodes.map((node) => {
      const target = node instanceof HTMLInputElement && node.type === 'radio' ? node.labels?.[0] ?? node : node
      const rect = target.getBoundingClientRect()
      const style = getComputedStyle(node)
      return {
        tag: target.tagName,
        label: (node.textContent ?? node.getAttribute('aria-label') ?? '').trim().slice(0, 24),
        width: rect.width,
        height: rect.height,
        fontSize: Number.parseFloat(style.fontSize),
        visible: rect.width > 0 && rect.height > 0,
      }
    }),
  )
  for (const control of controls) {
    if (!control.visible) continue
    expect(
      control.height,
      `${control.tag}「${control.label}」的触控高度应至少 44px`,
    ).toBeGreaterThanOrEqual(44)
    expect(
      control.width,
      `${control.tag}「${control.label}」的触控宽度应至少 44px`,
    ).toBeGreaterThanOrEqual(44)
    if (control.tag === 'INPUT' || control.tag === 'TEXTAREA' || control.tag === 'SELECT') {
      expect(
        control.fontSize,
        `${control.tag}「${control.label}」的输入字号应至少 16px，避免手机聚焦时缩放`,
      ).toBeGreaterThanOrEqual(16)
    }
  }
}

async function selectTab(page: Page, tab: string, touch: boolean) {
  if (touch) await page.getByRole('button', { name: '展开导航' }).tap()
  await activate(page.getByTestId(tab), touch)
}

async function openTasks(page: Page, touch: boolean) {
  await selectTab(page, 'tab-tasks', touch)
  await expect(page.getByTestId('task-empty')).toBeVisible()
}

async function openFiles(page: Page, touch: boolean) {
  await selectTab(page, 'tab-files', touch)
  await expect(page.getByTestId('panel-files')).toBeVisible()
}

/** 通过页面新增一个 Task，字号/触控只在移动档检查。 */
async function addTaskThroughUi(
  page: Page,
  options: {
    touch: boolean
    checkTouch: boolean
    literal: typeof TASK | typeof EDITED | typeof LAUNCH_TASK
  },
) {
  const { touch, checkTouch, literal } = options
  await activate(page.getByTestId('task-create-open'), touch)
  const dialog = page.getByTestId('task-dialog')
  await expect(dialog).toBeVisible()
  await expectDialogInsideViewport(dialog)
  if (checkTouch) await expectTouchTargets(dialog)
  // 取消与保存都要在视口内；窄屏下不能被主操作挤出屏幕左侧。
  await scrollToDialogAction(dialog, page.getByTestId('task-cancel'))

  // 名称用真实键盘事件输入。
  const name = page.getByTestId('task-name')
  await name.click()
  await name.pressSequentially(literal.name)


  await page.getByTestId('task-harness').selectOption(literal.harness)
  await page.getByTestId('task-model').selectOption(literal.model)
  await page.getByTestId('task-thinking').selectOption(literal.thinking)
  await page.getByTestId('task-skill').selectOption(literal.skill ?? '')

  // 多行 prompt 用回车逐行输入，确认换行没有被表单或移动键盘吞掉。
  const prompt = page.getByTestId('task-prompt')
  await prompt.click()
  const lines = literal.prompt.split('\n')
  for (const [index, line] of lines.entries()) {
    if (index > 0) await prompt.press('Enter')
    await prompt.pressSequentially(line)
  }
  await expect(prompt).toHaveValue(literal.prompt)


  await saveTask(page, touch)
  await expect(page.getByTestId('task-dialog')).toHaveCount(0)
  await expect(page.getByTestId('task-item')).toHaveCount(1)
}

for (const profile of PROFILES) {
  test.describe(`${profile.label}尺寸`, () => {
    test.use({
      viewport: profile.viewport,
      isMobile: profile.isMobile,
      hasTouch: profile.hasTouch,
    })

    test(`${profile.label}发起 Agent 的各入口隔离背景、恢复焦点并使用一致的表单和按钮`, async ({ page }) => {
      server = await startServer({ herdr: {} })
      const { dock, cwd } = await prepareDock(server.baseURL)
      await jsonPost(server.baseURL, '/api/tasks', LAUNCH_TASK)
      await registerAgent(server, 'modal-history', { harness: 'omp', cwd, sessionName: '历史来源' })
      await page.goto(server.baseURL)

      async function checkEntry(opener: Locator, empty = false) {
        await opener.press('Enter')
        const dialog = page.getByRole('dialog', { name: /发起 Agent/ })
        await expect(dialog.getByRole('heading')).toBeFocused()
        const dockField = dialog.getByRole('combobox', { name: 'Dock', exact: true })
        await expect(dockField).toBeEnabled()
        const task = dialog.getByTestId('task')
        if (empty) {
          await expect(task).toHaveText('没有可用的 Task')
          await expect(task).toBeDisabled()
        } else await expect(task).toBeEnabled()
        await page.keyboard.press('Tab')
        await expect(dockField).toBeFocused()
        const title = dialog.getByRole('textbox', { name: '快捷标题', exact: true })
        const close = dialog.getByTestId('agent-launch-close')
        const submit = dialog.getByTestId('agent-launch-submit')
        await expect(title).toHaveAttribute('placeholder', '快捷标题（可选）')
        await close.press('Tab')
        await expect(title).toBeFocused()
        await page.keyboard.press('Shift+Tab')
        await expect(close).toBeFocused()
        await page.keyboard.press('Tab')
        await expect(title).toBeFocused()
        const field = (await title.boundingBox())!
        const action = (await submit.boundingBox())!
        const cancel = (await close.boundingBox())!
        expect(action.y).toBeCloseTo(cancel.y)
        if (profile.isMobile) {
          expect(field.y + field.height).toBeLessThanOrEqual(cancel.y)
          expect(field.x).toBeCloseTo(cancel.x)
          expect(field.x + field.width).toBeCloseTo(action.x + action.width)
        } else {
          expect(field.y).toBeCloseTo(action.y)
          expect(field.x).toBeGreaterThanOrEqual(cancel.x + cancel.width)
          expect(field.x + field.width).toBeLessThanOrEqual(action.x)
        }
        // Even a direct focus request cannot move focus behind a native modal.
        await page.getByTestId('server-button').focus()
        await expect(title).toBeFocused()
        await expectDialogInsideViewport(dialog)
        const appearance = await dialog.locator('form, [data-testid="agent-launch-submit"], [data-testid="agent-launch-close"], [data-testid="agent-quick-title"]').evaluateAll(nodes => nodes.map(node => {
          const style = getComputedStyle(node)
          return [node instanceof HTMLInputElement ? null : style.width, style.borderWidth, style.borderRadius, style.fontSize, style.padding]
        }))
        const input = dialog.getByTestId('agent-input')
        await input.fill(MULTILINE_INPUT)
        await expectDraftAfterDoubleEscape(input, MULTILINE_INPUT)
        await dialog.getByTestId('agent-launch-close').click()
        await expect(dialog).toHaveCount(0)
        await expect(opener).toBeFocused()
        return appearance
      }

      const standard = await checkEntry(page.getByRole('button', { name: 'chief bot', exact: true }), true)
      await selectTab(page, 'tab-agent', profile.hasTouch)
      await page.getByRole('button', { name: '查看 Agent 历史' }).click()
      const source = page.getByRole('row').filter({ hasText: '历史来源' })
      expect(await checkEntry(source.getByRole('button', { name: 'Rerun' }))).toEqual(standard)
      await selectTab(page, 'tab-console', profile.hasTouch)
      expect(await checkEntry(page.getByRole('button', { name: '发起 Agent', exact: true }), true)).toEqual(standard)
      await selectTab(page, 'tab-tasks', profile.hasTouch)
      const taskLaunch = page.getByTestId('task-launch-agent')
      expect(await checkEntry(taskLaunch)).toEqual(standard)
      await activate(taskLaunch, profile.hasTouch)
      await expect(page.getByTestId('agent-input')).toBeEditable()
      await page.getByTestId('agent-launch-close').click()
      await openFiles(page, profile.hasTouch)
      expect(await checkEntry(dockRowFor(page, dock).getByTestId('dock-launch-agent'))).toEqual(standard)
      expect(server.herdrTabs()).toEqual([])
    })

    test(`${profile.label}浏览器完成 Task 管理与从 Dock 发起 Agent`, { tag: '@time-contract' }, async ({ page }, info) => {
      server = await startServer({
        herdr: {
          behavior: { agent_start_delay_ms: 2_000, prompt_delay_ms: 1_500 },
        },
      })
      const { dock, cwd } = await prepareDock(server.baseURL)
      await page.goto(server.baseURL)
      await expectNoHorizontalOverflow(page)

      // Task 新增：配置联动与多行 prompt 在该尺寸可用。
      await openTasks(page, profile.hasTouch)
      await expectNoHorizontalOverflow(page)
      await addTaskThroughUi(page, {
        touch: profile.hasTouch,
        checkTouch: profile.isMobile,
        literal: TASK,
      })
      await expectNoHorizontalOverflow(page)

      // 独立客户端读取同一份已保存值（不是同页缓存）。
      const shared = await server.getTasks()
      expect(shared.tasks).toHaveLength(1)
      expect(taskFields(shared.tasks[0])).toEqual(TASK)

      // 编辑：带回已保存值，保存后独立客户端读到新字面值。
      await switchToTaskList(page, profile.hasTouch)
      const row = page.getByTestId('task-item')
      await activate(row.getByTestId('task-edit'), profile.hasTouch)
      const editDialog = page.getByTestId('task-dialog')
      await expect(editDialog).toBeVisible()
      await expectDialogInsideViewport(editDialog)
      await expect(page.getByTestId('task-name')).toHaveValue(TASK.name)
      await expect(page.getByTestId('task-prompt')).toHaveValue(TASK.prompt)

      await page.getByTestId('task-name').fill(EDITED.name)
      await page.getByTestId('task-harness').selectOption(EDITED.harness)
      await page.getByTestId('task-model').selectOption(EDITED.model)
      await page.getByTestId('task-thinking').selectOption(EDITED.thinking)
      await page.getByTestId('task-skill').selectOption(EDITED.skill ?? '')
      await page.getByTestId('task-prompt').fill(EDITED.prompt)
      await saveTask(page, profile.hasTouch)

      await expect(row).toContainText(EDITED.name)
      const afterEdit = await server.getTasks()
      expect(afterEdit.tasks).toHaveLength(1)
      expect(taskFields(afterEdit.tasks[0])).toEqual(EDITED)

      // 删除：页面与独立客户端都不再提供该 Task。
      await activate(row.getByTestId('task-delete'), profile.hasTouch)
      await expectDialogInsideViewport(page.getByTestId('task-delete-dialog'))
      await activate(page.getByTestId('task-delete-confirm'), profile.hasTouch)
      await expect(page.getByTestId('task-empty')).toBeVisible()
      expect((await server.getTasks()).tasks).toEqual([])
      const removed = await fetch(
        `${server.baseURL}/api/tasks/${encodeURIComponent(afterEdit.tasks[0].id)}`,
      )
      expect(removed.status).toBe(404)

      // 再通过页面保存一个创建用 Task；发起弹窗从同一份后端列表读取它。
      await addTaskThroughUi(page, {
        touch: profile.hasTouch,
        checkTouch: false,
        literal: LAUNCH_TASK,
      })

      // 从 Dock 行打开发起弹窗：绑定正确 Dock，Task 可选，名称由后端预览。
      await openFiles(page, profile.hasTouch)
      const dockRow = dockRowFor(page, dock)
      await expect(dockRow).toHaveCount(1)
      await activate(dockRow.getByTestId('dock-launch-agent'), profile.hasTouch)
      const dialog = page.getByTestId('agent-launch-dialog')
      await expect(dialog).toBeVisible()
      await expect(dialog.getByTestId('agent-dock')).toContainText(dock)
      await expectDialogInsideViewport(dialog)
      if (profile.isMobile) await expectTouchTargets(dialog)

      const preview = dialog.getByTestId('agent-name-preview')
      await expect(preview).toHaveAttribute('data-state', 'ready')
      const automaticName = await preview.textContent()
      // 唯一 Task 已自动选中；再次选择同一项不能作废预览或生成另一身份。
      const task = dialog.getByTestId('task')
      await expect(task).toContainText(LAUNCH_TASK.name)
      await selectAgentOption(task, (await server.getTasks()).tasks[0].id, profile.hasTouch)
      await expect(preview).toHaveText(automaticName ?? '')
      await expect(preview).toHaveText(/^\[创建用\] dock · [0-9a-f]{6}$/)
      const previewName = (await preview.textContent()) ?? ''
      expect(previewName.length).toBeGreaterThan(0)

      // 多行 input 用键盘输入。
      const input = dialog.getByTestId('agent-input')
      const initialHeight = await input.evaluate(node => node.clientHeight)
      await input.fill('第一行\n'.repeat(60))
      const maxHeight = profile.viewport.height * (profile.isMobile ? 0.4 : 0.5)
      await expect.poll(() => input.evaluate(node => node.clientHeight)).toBeGreaterThan(initialHeight)
      const capped = await input.evaluate(node => ({ height: node.clientHeight, scroll: node.scrollHeight }))
      expect(capped.height).toBeLessThanOrEqual(maxHeight + 1)
      expect(capped.scroll).toBeGreaterThan(capped.height)
      await input.press('Control+End')
      await input.press('Shift+ArrowLeft')
      const position = () => input.evaluate(node => {
        const field = node as HTMLTextAreaElement
        return [field.scrollTop, field.selectionStart, field.selectionEnd]
      })
      const beforeFocus = await position()
      expect(beforeFocus[0]).toBeGreaterThan(0)
      await activate(dialog.getByRole('button', { name: '专注编辑', exact: true }), profile.hasTouch)
      await expect.poll(() => input.evaluate(node => node.clientHeight)).toBeGreaterThan(capped.height)
      await expect(input).toHaveValue('第一行\n'.repeat(60))
      await activate(dialog.getByRole('button', { name: '退出专注编辑', exact: true }), profile.hasTouch)
      await expect(input).toBeFocused()
      await expect.poll(position).toEqual(beforeFocus)
      await input.fill('')
      await input.click()
      for (const [index, line] of MULTILINE_INPUT.split('\n').entries()) {
        if (index > 0) await input.press('Enter')
        await input.pressSequentially(line)
      }
      await expect(input).toHaveValue(MULTILINE_INPUT)
      if (profile.isMobile) {
        // Emulate the reduced space available while typing, not a real device keyboard.
        await page.setViewportSize({ width: profile.viewport.width, height: 360 })
        await expect(input).toBeFocused()
        await expect(input).toBeInViewport({ ratio: 0.9 })
        await expect(dialog.getByRole('heading')).toBeInViewport({ ratio: 1 })
        await expect(dialog.getByTestId('agent-launch-submit')).toBeInViewport({ ratio: 1 })
      }
      await expectNoHorizontalOverflow(page)

      await activate(dialog.getByTestId('agent-launch-submit'), profile.hasTouch)

      // “正在启动”是稳定阶段：受控 harness 未就绪前绝不提交初始输入。
      const progress = dialog.getByLabel('发起进度')
      await expect(progress).toContainText('启动终端正在启动')
      if (profile.isMobile) await page.setViewportSize(profile.viewport)
      await expectDialogInsideViewport(dialog)
      await expect(progress).toBeInViewport({ ratio: 1 })
      await expectNoHorizontalOverflow(page)
      await expect
        .poll(
          () => server?.herdrCalls().filter((call) => call.kind === 'agent_start').length ?? 0,
          { message: '受控 Herdr 应收到 agent_start', timeout: 10_000 },
        )
        .toBe(1)
      expect(server.herdrCalls().filter((call) => call.kind === 'connect_input')).toHaveLength(0)
      await page.waitForTimeout(300)
      expect(server.herdrCalls().filter((call) => call.kind === 'connect_input')).toHaveLength(0)

      // 就绪后才进入“正在提交初始指示”；提交确认前没有成功文案。
      await expect(progress).toContainText('正在提交初始指示', {
        timeout: 10_000,
      })
      await expect(dialog.getByTestId('agent-launch-success')).toHaveCount(0)

      await expect(dialog.getByTestId('agent-launch-success')).toHaveText(
        '发起成功，初始指示已提交',
        { timeout: 10_000 },
      )
      await expect(dialog.getByTestId('agent-result-name')).toHaveText(previewName)
      await expect(dialog.getByTestId('agent-result-dock')).toHaveText(cwd)
      await expect(progress).toBeInViewport({ ratio: 1 })
      await page.screenshot({ path: info.outputPath('launch-complete.png') })

      // 外部记录独立证明名称、目录与一次多行投递。
      const tabs = server.herdrTabs()
      expect(tabs).toHaveLength(1)
      expect(tabs[0].label).toBe(previewName)
      expect(tabs[0].cwd).toBe(cwd)
      await expect(dialog).not.toContainText(String(tabs[0].tab_id))
      await expect(dialog).not.toContainText(String(tabs[0].pane_id))
      const prompts = server.herdrCalls().filter((call) => call.kind === 'connect_input')
      expect(prompts).toHaveLength(1)
      // 空固定 prompt、无 Skill 或词典引用时，逐字提交临时输入，不追加空段或指引。
      expect(prompts[0].input).toBe(MULTILINE_INPUT)

      // 结果变长后弹窗仍在视口内；用户自己滚到操作区并关闭，页面停留在文件列表。
      await expectDialogInsideViewport(dialog)
      const close = dialog.getByTestId('agent-launch-close')
      await scrollToDialogAction(dialog, close)
      await activate(close, profile.hasTouch)
      await expect(page.getByTestId('agent-launch-dialog')).toHaveCount(0)
      await expect(dockRow.getByTestId('dock-launch-agent')).toBeFocused()
      await expect(page.getByTestId('tab-files')).toHaveAttribute('aria-selected', 'true')

      // 关闭弹窗不等于取消后端已接受的创建：外部没有额外创建或重发。
      await page.waitForTimeout(300)
      expect(server.herdrTabs()).toHaveLength(1)
      expect(server.herdrCalls().filter((call) => call.kind === 'connect_input')).toHaveLength(1)
    })
  })
}

test.describe('移动尺寸失败结果', () => {
  test.use({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true })

  test('提交被拒绝时移动弹窗保留可读的现场说明并可自行关闭', { tag: '@time-contract' }, async ({ page }) => {
    server = await startServer({
      herdr: { behavior: { agent_start_delay_ms: 500, prompt_delay_ms: 1_200, reject_input: 'controlled refusal' } },
    })
    const { dock, cwd } = await prepareDock(server.baseURL)
    await jsonPost(server.baseURL, '/api/tasks', LAUNCH_TASK)

    await page.goto(server.baseURL)
    await openFiles(page, true)
    const dockRow = dockRowFor(page, dock)
    await dockRow.getByTestId('dock-launch-agent').tap()
    const dialog = page.getByTestId('agent-launch-dialog')
    await expect(dialog).toBeVisible()
    await expect(dialog.getByTestId('agent-name-preview')).toHaveText(/^\[创建用\] dock · [0-9a-f]{6}$/)

    await dialog.getByTestId('agent-input').fill('会被拒绝的指示')
    await page.setViewportSize({ width: 320, height: 360 })
    await dialog.getByTestId('agent-launch-submit').tap()

    // 在最终失败前能看到启动、一次提交。
    const progress = dialog.getByLabel('发起进度')
    await expect(progress).toContainText('启动终端正在启动')
    await expect(progress).toBeInViewport({ ratio: 1 })
    await expect(progress).toContainText('正在提交初始指示', { timeout: 10_000 })
    const failure = dialog.getByTestId('agent-launch-failure')
    await expect(failure).toBeVisible({ timeout: 20_000 })
    await expect(progress).toContainText('初始指示被拒绝')
    await expect(dialog.getByTestId('agent-launch-success')).toHaveCount(0)
    await expect(failure.getByText(/Agent 已接入.*提交初始指示/)).toBeInViewport()
    await expect(dialog.getByRole('heading')).toBeInViewport({ ratio: 1 })
    await expect(dialog.getByTestId('agent-launch-close')).toBeInViewport({ ratio: 1 })
    await expect(failure).toContainText('提交初始指示')
    await expect(failure).toContainText('不会自动重发')
    await expect(failure).toContainText('controlled refusal')
    await expect(dialog.getByTestId('agent-result-name')).toBeVisible()
    await expect(dialog.getByTestId('agent-result-dock')).toHaveText(cwd)

    // 长失败结果与定位信息之后，弹窗仍可滚动、关闭按钮可达。
    await expectDialogInsideViewport(dialog)
    await expectNoHorizontalOverflow(page)
    const close = dialog.getByTestId('agent-launch-close')
    await scrollToDialogAction(dialog, close)
    await close.tap()
    await expect(page.getByTestId('agent-launch-dialog')).toHaveCount(0)
    await expect(page.getByTestId('tab-files')).toHaveAttribute('aria-selected', 'true')

    // 接收端明确拒绝后不重建、不重发，也不改向终端提交。
    await page.waitForTimeout(300)
    expect(server.herdrTabs()).toHaveLength(1)
    expect(server.herdrTabs()[0].cwd).toBe(cwd)
    const calls = server.herdrCalls()
    expect(calls.filter((call) => call.kind === 'agent_start')).toHaveLength(1)
    const prompts = calls.filter((call) => call.kind === 'connect_input')
    expect(prompts).toHaveLength(1)
    expect(prompts[0].input).toBe('会被拒绝的指示')
    expect(calls.some(call => call.kind === 'agent_prompt')).toBe(false)
  })
})
