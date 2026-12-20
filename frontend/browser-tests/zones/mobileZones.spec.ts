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

test('本地分支比较只影响变更，窄屏交换后仍按源到目标审查', async ({ page }) => {
  server = await startServer()
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'zone-compare-'))
  zoneRoot = root
  const git = (...args: string[]) => execFileSync('git', ['-C', root, ...args], { encoding: 'utf8' }).trim()
  const write = (file: string, content: string) => fs.writeFileSync(path.join(root, file), content + '\n')
  function commit(message: string) {
    git('add', '--all')
    git('-c', 'user.name=Tester', '-c', 'user.email=test@example.org', 'commit', '--no-gpg-sign', '-m', message)
    return git('rev-parse', 'HEAD')
  }
  git('init', '-b', 'main')
  write('shared.txt', 'ancestor')
  const base = commit('common base')
  write('shared.txt', 'main text')
  write('main.txt', 'main only')
  const main = commit('main version')
  git('switch', '-c', 'topic', base)
  write('shared.txt', 'topic text')
  write('topic.txt', 'topic only')
  const topic = commit('topic version')
  git('update-ref', 'refs/remotes/origin/main', main)
  await jsonPost(server.baseURL, '/api/zones', { id: 'test/compare', path: root })
  await page.goto(server.baseURL)
  await page.getByTestId('tab-files').click()
  await zoneRowFor(page, 'test/compare').getByTestId('open-zone').click()
  const changes = page.getByTestId('browser-view-changes')
  await changes.click()
  await expect(changes).toHaveText('变更（0）')
  write('new.txt', 'untracked')
  await page.getByTestId('browser-refresh').click()
  await expect(changes).toHaveText('变更（1）')
  await page.getByTestId('commit-message').fill('keep my draft')
  await page.getByTestId('change:new.txt').click()
  await expect(page.getByTestId('diff-pane')).toContainText('untracked')
  const bar = page.getByRole('group', { name: '比较版本' })
  const source = bar.getByRole('button', { name: /^源/ })
  const target = bar.getByRole('button', { name: /^目标/ })
  const dialog = page.getByRole('dialog')
  const branch = dialog.getByRole('combobox')
  await source.click()
  await expect(branch).toHaveValue('topic')
  await expect(branch.locator('option')).toHaveText(['main', 'topic'])
  await branch.selectOption('main')
  await expect(dialog.getByText('main version')).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(page.getByTestId('diff-pane')).toContainText('untracked')
  await source.click()
  await expect(branch).toHaveValue('topic')
  await dialog.getByRole('textbox').fill(main.slice(0, 12))
  await dialog.getByText('main version').click()
  await expect(changes).toHaveText('变更（4）')
  await expect(page.getByTestId('diff-placeholder')).toBeVisible()
  await expect(page.getByTestId('commit-bar')).toHaveCount(0)
  await expect(bar.getByText('交换源和目标')).toBeDisabled()
  await target.click()
  await dialog.getByRole('textbox').fill('topic version')
  await dialog.getByText('topic version').click()
  await expect(changes).toHaveText('变更（3）')
  await expect(page.getByTestId('change:main.txt')).toHaveAttribute('data-change', 'deleted')
  await expect(page.getByTestId('change:topic.txt')).toHaveAttribute('data-change', 'added')
  await page.getByTestId('change:shared.txt').click()
  await expect(page.getByTestId('diff-old-removed')).toContainText('main text')
  await expect(page.getByTestId('diff-new-added')).toContainText('topic text')
  await page.getByTestId('browser-view-browse').click()
  await expect(page.getByTestId('entry:shared.txt')).not.toHaveAttribute('data-change', 'modified')
  await expect(page.getByTestId('entry:new.txt')).toHaveAttribute('data-change', 'added')
  await expect(bar).toBeHidden()
  await changes.click()
  await expect(page.getByTestId('diff-path')).toHaveText('shared.txt')
  await page.setViewportSize({ width: 320, height: 720 })
  await bar.getByText('交换源和目标').click()
  await expect(page.getByTestId('diff-pane')).toHaveCount(0)
  await page.getByTestId('change:shared.txt').click()
  await expect(page.getByTestId('diff-row-removed')).toContainText('topic text')
  await expect(page.getByTestId('diff-row-added')).toContainText('main text')
  await expectNoHorizontalOverflow(page)
  await target.click()
  await expect(dialog.getByText('topic version')).toBeVisible()
  await expectNoHorizontalOverflow(page)
  await dialog.getByText('topic version').click()
  await expect(changes).toHaveText('变更（0）')
  await expect(page.getByTestId('changes-empty')).toContainText('两个版本没有差异')
  await bar.getByText('恢复默认').click()
  await expect(page.getByTestId('commit-message')).toHaveValue('keep my draft')
  await expect(changes).toHaveText('变更（1）')
  expect(git('rev-parse', 'HEAD')).toBe(topic)
  expect(git('status', '--porcelain')).toBe('?? new.txt')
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
