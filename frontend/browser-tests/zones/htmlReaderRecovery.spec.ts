import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'

import { expect, test } from '@playwright/test'

import { startServer, type E2EServer } from '../support/support'
import { expectNoHorizontalOverflow, jsonPost, zoneRowFor } from '../support/ui'

let server: E2EServer | null = null
let root: string | null = null

test.afterEach(async () => {
  try { await server?.cleanup() }
  finally {
    server = null
    if (root !== null) fs.rmSync(root, { recursive: true, force: true })
    root = null
  }
})

test('手机恢复 HTML 文件与滚动位置，切换文件和退出保持其他链接参数', async ({ page }, testInfo) => {
  server = await startServer()
  root = fs.mkdtempSync(path.join(os.tmpdir(), 'herdr-reader-'))
  const first = '阅读 one.html'
  const second = 'next.html'
  fs.writeFileSync(path.join(root, first), '<!doctype html><html><body><h1>阅读首页</h1>' +
    '<a href="next.html">下一篇</a><details><summary>查看详情</summary><p>折叠内容</p></details>' +
    Array.from({ length: 100 }, (_, i) => `<p style="margin:0;height:60px">段落 ${i}</p>`).join('') + '</body></html>')
  fs.writeFileSync(path.join(root, second), '<!doctype html><h1>第二篇</h1>')
  await jsonPost(server.baseURL, '/api/zones', { id: 'test/reader', path: root })

  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto(`${server.baseURL}?source=library&collection=guides#anchor`)
  await page.getByTestId('tab-files').click()
  await zoneRowFor(page, 'test/reader').getByTestId('open-zone').click()
  await page.getByTestId(`entry:${first}`).click()
  await page.getByTestId('read-html').click()
  const content = page.frameLocator('[data-testid="html-reader-frame"]')
  await expect(content.getByRole('heading', { name: '阅读首页' })).toBeVisible()
  await content.getByText('查看详情', { exact: true }).click()
  await expect(content.locator('details')).toHaveAttribute('open', '')
  const historyLength = await page.evaluate(() => history.length)
  await content.locator('body').hover()
  await page.mouse.wheel(0, 1200)
  await expect.poll(() => Number(new URL(page.url()).searchParams.get('readerScroll'))).toBeGreaterThan(500)
  const savedUrl = page.url()
  const savedScroll = Number(new URL(savedUrl).searchParams.get('readerScroll'))
  expect(new URL(savedUrl).searchParams.get('readerZone')).toBe('test/reader')
  expect(new URL(savedUrl).searchParams.get('readerFile')).toBe(first)
  expect(await page.evaluate(() => history.length)).toBe(historyLength)

  await page.reload()
  await expect(page.getByTestId('tab-files')).toHaveAttribute('aria-selected', 'true')
  await expect(content.getByRole('heading', { name: '阅读首页' })).toBeAttached()
  await expect.poll(async () => Math.abs(await content.locator('body').evaluate(element => element.ownerDocument.scrollingElement!.scrollTop) - savedScroll)).toBeLessThan(2)
  await expect(content.locator('details')).not.toHaveAttribute('open')
  await expectNoHorizontalOverflow(page)
  await page.screenshot({ path: testInfo.outputPath('reader-restored-mobile.png') })

  const direct = await page.context().newPage()
  await direct.goto(savedUrl)
  await expect(direct.getByTestId('html-reader-path')).toHaveText(first)
  await expect.poll(async () => Math.abs(await direct.frameLocator('[data-testid="html-reader-frame"]').locator('body').evaluate(element => element.ownerDocument.scrollingElement!.scrollTop) - savedScroll)).toBeLessThan(2)
  await direct.close()

  await content.getByRole('link', { name: '下一篇' }).click()
  await expect(content.getByRole('heading', { name: '第二篇' })).toBeVisible()
  await expect.poll(() => new URL(page.url()).searchParams.get('readerFile')).toBe(second)
  expect(new URL(page.url()).searchParams.get('readerScroll')).toBe('0')
  await page.reload()
  await expect(content.getByRole('heading', { name: '第二篇' })).toBeVisible()
  await page.getByTestId('exit-html-reader').click()
  await expect(page.getByTestId('html-reader')).toHaveCount(0)
  const exited = new URL(page.url())
  expect(exited.searchParams.has('readerZone')).toBe(false)
  expect(exited.searchParams.has('readerFile')).toBe(false)
  expect(exited.searchParams.has('readerScroll')).toBe(false)
  expect(exited.searchParams.get('source')).toBe('library')
  expect(exited.searchParams.get('collection')).toBe('guides')
  expect(exited.hash).toBe('#anchor')
})

test('失效 HTML 链接保留恢复目标，可重试或返回 zone', async ({ page }) => {
  server = await startServer()
  root = fs.mkdtempSync(path.join(os.tmpdir(), 'herdr-reader-errors-'))
  await jsonPost(server.baseURL, '/api/zones', { id: 'test/reader', path: root })
  const url = new URL(server.baseURL)
  url.search = new URLSearchParams({ source: 'library', readerZone: 'test/reader', readerFile: 'missing.html', readerScroll: '300' }).toString()
  await page.goto(url.href)
  await expect(page.getByTestId('html-reader-error')).toBeVisible()
  expect(new URL(page.url()).searchParams.get('readerFile')).toBe('missing.html')
  expect(new URL(page.url()).searchParams.get('readerScroll')).toBe('300')
  fs.writeFileSync(path.join(root, 'missing.html'), '<!doctype html><h1>文件已恢复</h1>')
  await page.getByRole('button', { name: '重试', exact: true }).click()
  await expect(page.frameLocator('[data-testid="html-reader-frame"]').getByRole('heading', { name: '文件已恢复' })).toBeVisible()
  fs.unlinkSync(path.join(root, 'missing.html'))
  await page.reload()
  await expect(page.getByTestId('html-reader-error')).toBeVisible()
  await page.getByRole('button', { name: '返回 zone', exact: true }).click()
  await expect(page.getByTestId('zone-browser')).toBeVisible()
  expect(new URL(page.url()).searchParams.has('readerFile')).toBe(false)
  expect(new URL(page.url()).searchParams.get('source')).toBe('library')

  const removed = await page.request.delete(`${server.baseURL}/api/zones`, { data: { id: 'test/reader' } })
  expect(removed.ok()).toBe(true)
  await page.goto(url.href)
  await expect(page.getByTestId('reader-recovery').getByRole('alert')).toContainText('已取消登记')
  expect(new URL(page.url()).searchParams.get('readerFile')).toBe('missing.html')
  await page.getByRole('button', { name: '返回 zone', exact: true }).click()
  await expect(page.getByTestId('zone-empty')).toBeVisible()
  expect(new URL(page.url()).searchParams.has('readerZone')).toBe(false)
  expect(new URL(page.url()).searchParams.get('source')).toBe('library')
})
