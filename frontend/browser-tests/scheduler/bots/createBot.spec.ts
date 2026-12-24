import fs from 'node:fs'
import path from 'node:path'
import { expect, test, type Page } from '@playwright/test'
import { startServer, type E2EServer } from '../../support/support'
import { jsonPost, switchToTaskList } from '../../support/ui'
import { installCreateBot, mapFile, release } from './createBot'

async function openTaskList(page: Page, server: E2EServer) {
  const name = '待关联的普通 Task'
  await jsonPost(server.baseURL, '/api/tasks', {
    name, taskType: 'normal', harness: 'pi', model: 'default', thinking: 'default', skill: null, prompt: '',
  })
  const task = (await server.getTasks()).tasks.find(item => item.name === name)!
  await page.goto(server.baseURL)
  await page.getByTestId('tab-tasks').click()
  await switchToTaskList(page)
  const row = page.getByTestId('task-item').filter({ has: page.getByRole('heading', { name, exact: true }) })
  return { id: task.id, action: row.getByRole('button', { name: '无关联 Bot', exact: true }) }
}

test('普通 Task 列表和 Map 预览的无关联 Bot 打开同一可编辑发起表单，取消不启动', async ({ page }) => {
  const server = await startServer({ herdr: {} })
  try {
    const maps = installCreateBot(server)
    const source = 'create-task-v2.json'
    fs.copyFileSync(path.join(release, 'workflow-maps', source), path.join(maps, source))
    const task = await openTaskList(page, server)
    const writes: string[] = []
    page.on('request', request => {
      const { pathname } = new URL(request.url())
      if (request.method() === 'POST' && /^\/api\/(scheduler|workflow)\//.test(pathname)) writes.push(pathname)
    })
    const dialog = page.getByRole('dialog', { name: '发起 Map · 创建bot-V2', exact: true })
    const form = dialog.getByRole('form', { name: '发起 Map' })
    const type = form.getByRole('textbox', { name: '文本输入 target_type', exact: true })
    const ref = form.getByRole('textbox', { name: '文本输入 target_ref', exact: true })
    const cancel = form.getByRole('button', { name: '取消', exact: true })
    await task.action.click()
    await expect(page.getByTestId('tab-scheduler')).toHaveAttribute('aria-selected', 'true')
    await expect(type).toHaveValue('task')
    await expect(ref).toHaveValue(task.id)
    await type.fill('script')
    await ref.fill('review.ts')
    await expect(type).toHaveValue('script')
    await expect(ref).toHaveValue('review.ts')
    await cancel.click()
    await expect(dialog).toBeHidden()

    const preview = page.getByRole('region', { name: 'Map 预览', exact: true })
    await expect(preview.getByRole('heading', { name: '创建bot-V2', exact: true })).toBeVisible()
    await page.getByRole('button', { name: '创建task-V2', exact: true }).click()
    await preview.getByRole('button', { name: '无关联 Bot', exact: true }).click()
    await expect(type).toHaveValue('map')
    await expect(ref).toHaveValue(source)
    await expect(type).toBeEditable()
    await expect(ref).toBeEditable()
    const title = form.getByRole('textbox', { name: '快捷标题' })
    await title.fill('仅用于本次发起')
    await cancel.click()
    await expect(dialog).toBeHidden()
    await preview.getByRole('button', { name: '发起 Map', exact: true }).click()
    await expect(title).toHaveValue('')
    await expect(type).toHaveValue('')
    await expect(ref).toHaveValue('')
    await cancel.click()
    expect(writes).toEqual([])
    expect(server.herdrCalls()).toEqual([])
    const consoles = await page.request.get(`${server.baseURL}/api/agents/console`)
    expect(consoles.ok(), await consoles.text()).toBe(true)
    expect((await consoles.json()).agents).toEqual([])
  } finally { await server.cleanup() }
})

test('Map 预览打开后创建 Bot 的定义损坏，点击无关联 Bot 显示目标文件的读取错误', async ({ page }) => {
  const server = await startServer({ herdr: {} })
  try {
    const maps = installCreateBot(server)
    const source = 'create-task-v2.json'
    fs.copyFileSync(path.join(release, 'workflow-maps', source), path.join(maps, source))
    await page.goto(server.baseURL)
    await page.getByTestId('tab-scheduler').click()
    await page.getByRole('button', { name: '创建task-V2', exact: true }).click()
    const action = page.getByRole('region', { name: 'Map 预览', exact: true }).getByRole('button', { name: '无关联 Bot', exact: true })
    await expect(action).toBeEnabled()
    fs.writeFileSync(path.join(maps, mapFile), '{')
    const read = page.waitForResponse(`${server.baseURL}/api/scheduler/maps/${mapFile}`)
    await action.click()
    expect((await read).ok()).toBe(false)
    await expect(page.getByRole('heading', { name: mapFile, exact: true })).toBeVisible()
    await expect(page.getByRole('alert').filter({ hasText: '来源 Map 已失效' })).toBeVisible()
    await expect(page.getByRole('dialog', { name: /发起 Map/ })).toHaveCount(0)
    expect(server.herdrCalls()).toEqual([])
  } finally { await server.cleanup() }
})

test('创建 Bot 的 Map 缺失时仍可点击无关联 Bot，Scheduler 显示目标文件和读取错误', async ({ page }) => {
  const server = await startServer({ herdr: {} })
  try {
    fs.mkdirSync(path.join(server.cwd, 'meta-data/workflow-maps'), { recursive: true })
    fs.mkdirSync(path.join(server.cwd, 'meta-data/bots'), { recursive: true })
    const task = await openTaskList(page, server)
    const read = page.waitForResponse(`${server.baseURL}/api/scheduler/maps/${mapFile}`)
    await task.action.click()
    const failure = await read
    expect(failure.ok()).toBe(false)
    const error = await failure.json()
    expect(error.code).toBe('map-read-failed')
    await expect(page.getByTestId('tab-scheduler')).toHaveAttribute('aria-selected', 'true')
    await expect(page.getByRole('heading', { name: mapFile, exact: true })).toBeVisible()
    await expect(page.getByRole('alert').filter({ hasText: '来源 Map 已失效' })).toContainText(error.message)
    await expect(page.getByRole('dialog', { name: /发起 Map/ })).toHaveCount(0)
    expect(server.herdrCalls()).toEqual([])
  } finally { await server.cleanup() }
})
