import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'

import { expect, test } from '@playwright/test'

import { startServer } from '../support/support'
import { jsonPost } from '../support/ui'

test.use({
  browserName: 'webkit',
  channel: '',
  viewport: { width: 390, height: 844 },
  isMobile: true,
  hasTouch: true,
})

test('WebKit 禁脚本阅读器记录滚动并在刷新后恢复', async ({ page }, testInfo) => {
  const server = await startServer()
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'herdr-reader-webkit-'))
  try {
    fs.writeFileSync(path.join(root, 'page.html'), '<!doctype html><h1>WebKit 阅读</h1>' +
      Array.from({ length: 100 }, (_, i) => `<p style="margin:0;height:60px">段落 ${i}</p>`).join(''))
    await jsonPost(server.baseURL, '/api/zones', { id: 'test/webkit-reader', path: root })
    const url = new URL(server.baseURL)
    url.search = new URLSearchParams({ readerZone: 'test/webkit-reader', readerFile: 'page.html', readerScroll: '0' }).toString()
    await page.goto(url.href)
    const frame = page.frameLocator('[data-testid="html-reader-frame"]')
    await expect(frame.getByRole('heading', { name: 'WebKit 阅读' })).toBeVisible()
    await expect(page.getByTestId('html-reader-frame')).toHaveAttribute('sandbox', 'allow-same-origin')
    const historyLength = await page.evaluate(() => history.length)
    await frame.getByRole('heading', { name: 'WebKit 阅读' }).click()
    await page.keyboard.press('PageDown')
    await page.keyboard.press('PageDown')
    await expect.poll(() => Number(new URL(page.url()).searchParams.get('readerScroll'))).toBeGreaterThan(500)
    const savedScroll = Number(new URL(page.url()).searchParams.get('readerScroll'))
    expect(await page.evaluate(() => history.length)).toBe(historyLength)

    await page.reload()
    await expect(page.getByTestId('html-reader-path')).toHaveText('page.html')
    await expect.poll(async () => Math.abs(await frame.locator('body').evaluate(element => element.ownerDocument.scrollingElement!.scrollTop) - savedScroll)).toBeLessThan(2)
    await page.screenshot({ path: testInfo.outputPath('webkit-reader-restored.png') })
    await page.getByTestId('exit-html-reader').click()
    await expect(page.getByTestId('html-reader')).toHaveCount(0)
    expect(new URL(page.url()).searchParams.has('readerScroll')).toBe(false)
  } finally {
    try { await server.cleanup() }
    finally { fs.rmSync(root, { recursive: true, force: true }) }
  }
})
