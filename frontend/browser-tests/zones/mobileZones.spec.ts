import { execFileSync } from 'node:child_process'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'

import { expect, test, type Locator } from '@playwright/test'

import { startServer, type E2EServer } from '../support/support'
import {
  expectNoHorizontalOverflow,
  jsonPost,
  zoneRowFor,
} from '../support/ui'

let server: E2EServer | null = null
let zoneRoot: string | null = null

test.afterEach(async () => {
  try { await server?.cleanup() }
  finally {
    server = null
    if (zoneRoot !== null) {
      fs.rmSync(zoneRoot, { recursive: true, force: true })
      zoneRoot = null
    }
  }
})

test('手机宽度下同名 zone 可区分且 Git 状态与操作不溢出', async ({ page }) => {
  server = await startServer()
  zoneRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'herdr-bot ui zones '))
  const first = path.join(zoneRoot, 'one', 'alpha')
  const second = path.join(zoneRoot, 'two', 'alpha')
  fs.mkdirSync(first, { recursive: true })
  fs.mkdirSync(second, { recursive: true })
  execFileSync('git', ['init', first], { stdio: 'ignore' })
  fs.writeFileSync(path.join(first, 'untracked.txt'), 'pending\n', 'utf8')

  await jsonPost(server.baseURL, '/api/zones', { id: 'test/first', path: first })
  await jsonPost(server.baseURL, '/api/zones', { id: 'test/second', path: second })

  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto(`${server.baseURL}?layout=expanded`)
  await page.getByTestId('tab-files').click()
  await expect(page.getByTestId('zone-list')).toBeVisible()

  const firstRow = zoneRowFor(page, 'test/first')
  const secondRow = zoneRowFor(page, 'test/second')
  await expect(firstRow).toHaveCount(1)
  await expect(secondRow).toHaveCount(1)
  await expect(firstRow.locator('.zone-item__name')).toHaveText('alpha')
  await expect(secondRow.locator('.zone-item__name')).toHaveText('alpha')
  await expect(firstRow.getByTestId('open-zone')).toHaveAttribute('title', first)
  await expect(secondRow.getByTestId('open-zone')).toHaveAttribute('title', second)
  await expect(firstRow.getByTestId('zone-detail')).toHaveCount(0)
  await expect(secondRow.getByTestId('zone-detail')).toHaveCount(0)

  const badge = page.getByTestId('zone-badge')
  await expect(badge).toHaveCount(1)
  await expect(badge).toHaveAttribute('aria-label', '1 项待提交')
  await expectNoHorizontalOverflow(page)

  // 320px 是常见的小屏宽度：数字角标和操作按钮不能让列表横向溢出。
  await page.setViewportSize({ width: 320, height: 720 })
  await expect(firstRow.getByTestId('open-zone')).toBeVisible()
  await expectNoHorizontalOverflow(page)
})

test.describe('触屏文件浏览', () => {
  test.use({ hasTouch: true, reducedMotion: 'reduce', viewport: { width: 768, height: 900 } })

  test('平板与手机可点按目录、长路径文件和变更工具栏', async ({ page }) => {
    server = await startServer()
    zoneRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'herdr-browser-'))
    const directory = `src/${'directory'.repeat(5)}`
    const file = `${directory}/${'release'.repeat(6)}.html`
    fs.mkdirSync(path.join(zoneRoot, directory), { recursive: true })
    fs.writeFileSync(path.join(zoneRoot, file), '<h1>Touch preview</h1>')
    execFileSync('git', ['init', zoneRoot], { stdio: 'ignore' })
    await jsonPost(server.baseURL, '/api/zones', { id: 'test/touch', path: zoneRoot })

    async function tapTarget(target: Locator) {
      await expect(target).toBeEnabled()
      const bounds = await target.boundingBox()
      expect(bounds?.width).toBeGreaterThanOrEqual(44)
      expect(bounds?.height).toBeGreaterThanOrEqual(44)
      await target.tap({ position: { x: 20, y: 40 } })
    }

    await page.goto(server.baseURL)
    await page.getByRole('tab', { name: 'zone', exact: true }).tap()
    await zoneRowFor(page, 'test/touch').getByTestId('open-zone').tap()
    const browser = page.getByTestId('zone-browser')
    const src = browser.getByTestId('entry:src')
    const folder = browser.getByTestId(`entry:${directory}`)
    const entry = browser.getByTestId(`entry:${file}`)
    await tapTarget(src)
    await tapTarget(folder)
    await tapTarget(entry)
    await expect(browser.getByTestId('file-path')).toHaveText(file)
    expect(await browser.getByTestId('browser-tree').evaluate(tree => tree.scrollWidth <= tree.clientWidth)).toBe(true)

    await page.setViewportSize({ width: 320, height: 720 })
    await tapTarget(browser.getByTestId('back-to-file-list'))
    await tapTarget(src)
    await tapTarget(folder)
    await expect(browser.getByTestId('browser-current-path')).toHaveText(directory)
    expect(await browser.getByTestId('browser-mobile-list').evaluate(list => list.scrollWidth <= list.clientWidth)).toBe(true)
    await expectNoHorizontalOverflow(page)
    await tapTarget(entry)
    await expect(browser.getByTestId('file-path')).toHaveText(file)
    await expectNoHorizontalOverflow(page)
    await tapTarget(browser.getByTestId('read-html'))
    await expect(page.frameLocator('[data-testid="html-reader-frame"]').getByRole('heading')).toHaveText('Touch preview')
    await tapTarget(page.getByTestId('exit-html-reader'))
    await tapTarget(browser.getByTestId('back-to-file-list'))
    await tapTarget(browser.getByTestId('mobile-parent'))
    await expect(browser.getByTestId('browser-current-path')).toHaveText('src')
    await tapTarget(browser.getByRole('tab', { name: /变更/ }))
    await tapTarget(browser.getByRole('button', { name: '列表', exact: true }))
    const change = browser.getByTestId(`change:${file}`)
    await expect(change).toHaveText(file)
    await browser.getByRole('button', { name: '列表', exact: true }).press('Tab')
    await expect(change).toBeFocused()
    await expect(change).toBeInViewport({ ratio: 1 })
    await expect(change).toHaveCSS('outline-style', 'solid')
    await tapTarget(change)
    await expect(browser.getByTestId('diff-path')).toHaveText(file)
    await expectNoHorizontalOverflow(page)
    await tapTarget(browser.getByTestId('back-to-changes-list'))
    await expect(change).toBeVisible()
  })
})
