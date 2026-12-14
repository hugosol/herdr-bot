
import { expect, test } from '@playwright/test'
import { startServer, type E2EServer } from '../support/support'

// S1/P2 + owned P4: keyboard events exercise native focus/activation. Keeping
// server inline alongside tabs, returning to chat unconditionally, or losing
// focus on return must fail, even though a click handler might otherwise work.
test('P2/P4: keyboard opens a same-page server view and returns to each originating tab', async ({ page, context }) => {
  server = await startServer({ safeShutdown: true })
  await page.goto(`${server.baseURL}?layout=expanded`)
  await expect(page.getByRole('button', { name: '收起导航' })).toBeVisible()
  await page.keyboard.press('Tab')
  await expect(page.getByRole('button', { name: '收起导航' })).toBeFocused()
  await page.keyboard.press('Tab')
  await expect(page.getByRole('button', { name: 'chief bot', exact: true })).toBeFocused()
  await page.keyboard.press('Tab')
  await expect(page.getByRole('button', { name: 'server', exact: true })).toBeFocused()
  // Traverse the visible native controls rather than assuming an old tab count.
  const navigation = page.getByRole('tablist', { name: 'herdr-bot 主界面分区' })
  const selectedTab = navigation.getByRole('tab', { selected: true })
  const scheduler = navigation.getByRole('tab', { name: 'scheduler', exact: true })
  const controls = await page.locator('button').count()
  for (let i = 0; i < controls && !await scheduler.evaluate(node => node === document.activeElement); i++) await page.keyboard.press('Tab')
  await expect(scheduler).toBeFocused()
  await page.keyboard.press('Space')
  await expect(selectedTab).toHaveText('scheduler')
  await page.keyboard.press('Home')
  const originalURL = page.url()
  for (const [index, label] of ['Orchestrate', 'chat', 'zone', 'trigger', 'task', 'suite', 'bot', 'scheduler', 'config'].entries()) {
    if (index > 0) await page.keyboard.press('ArrowRight')
    await expect(selectedTab).toHaveText(label)
    for (let i = 0; i <= index; i++) await page.keyboard.press('Shift+Tab')
    await expect(page.getByRole('button', { name: 'server', exact: true })).toBeFocused()
    await page.keyboard.press(index % 2 === 0 ? 'Enter' : 'Space')
    await expect(page.getByRole('region', { name: 'Server', exact: true })).toBeVisible()
    await expect(page.getByRole('tablist')).toHaveCount(0)
    await expect(page.getByRole('tabpanel')).toHaveCount(0)
    await expect(page.getByTestId('server-back')).toHaveAccessibleName('返回')
    await expect(page.getByTestId('server-button')).toHaveCount(0)
    await expect(page.getByTestId('server-back')).toBeFocused()
    expect(page.url()).toBe(originalURL)
    expect(context.pages()).toHaveLength(1)
    await page.keyboard.press('Tab')
    await expect(page.getByTestId('start-button')).toBeFocused()
    await page.keyboard.press('Shift+Tab')
    await page.keyboard.press('Enter')
    await expect(navigation.getByRole('tab', { name: label, exact: true })).toBeFocused()
    await expect(selectedTab).toHaveText(label)
    await expect(page.getByRole('region', { name: 'Server', exact: true })).toHaveCount(0)
  }
  await page.getByRole('button', { name: 'server', exact: true }).click()
  await page.reload()
  await expect(selectedTab).toHaveText('Orchestrate')
})


test('mobile menu preserves the current draft and closes on Escape, backdrop or selection', async ({ page }) => {
  server = await startServer()
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto(server.baseURL)
  await page.getByRole('tab', { name: 'trigger' }).click()
  await page.getByRole('button', { name: '新增 Trigger' }).click()
  await page.getByLabel('动作类型').selectOption('send_message')
  const message = page.getByLabel('消息正文')
  await message.fill('保留草稿')
  const toggle = page.getByRole('button', { name: '展开导航' })
  const main = page.locator('main')
  const width = await main.evaluate(element => element.clientWidth)
  await toggle.click()
  await expect(page.getByRole('tab', { name: 'trigger' })).toBeFocused()
  expect(await main.evaluate(element => element.clientWidth)).toBe(width)
  await page.keyboard.press('Escape')
  await expect(toggle).toBeFocused()
  await toggle.click()
  await page.mouse.click(370, 200)
  await expect(toggle).toBeFocused()
  await toggle.click()
  await page.getByRole('tab', { name: 'suite' }).click()
  await expect(page.getByRole('heading', { level: 1, name: 'Suite' })).toBeVisible()
  await toggle.click()
  await page.getByRole('tab', { name: 'trigger' }).click()
  await expect(message).toHaveValue('保留草稿')
})

test.describe('mobile navigation interruption', () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true })

  for (const input of ['touch', 'keyboard']) {
    test(`a countdown interrupts the drawer and accepts ${input} cancellation`, async ({ page }) => {
      server = await startServer({ safeShutdown: true })
      await page.goto(server.baseURL)
      const toggle = page.getByRole('button', { name: '展开导航' })
      await toggle.tap()
      await expect(page.getByRole('tab', { name: 'Orchestrate', exact: true })).toBeFocused()
      const start = await page.request.post(`${server.baseURL}/api/shutdown/start`)
      expect(start.ok()).toBe(true)
      const cancel = page.getByRole('button', { name: '取消关机' })
      await expect(cancel).toBeFocused()
      await page.keyboard.press('Escape')
      await expect(cancel).toBeFocused()
      const url = `${server.baseURL}/api/shutdown/cancel`
      // Drop only the first outgoing request. No synthetic success or observation.
      if (input === 'keyboard') {
        await page.route(url, route => route.abort(), { times: 1 })
        await page.keyboard.press('Enter')
        await expect(page.getByRole('alert')).toContainText('取消未确认，电脑仍可能关机')
        await expect(page.getByTestId('shutdown-result')).toHaveCount(0)
        await expect(cancel).toBeFocused()
      }
      const response = page.waitForResponse(r => r.url() === url && r.request().method() === 'POST')
      if (input === 'touch') await cancel.tap()
      else await page.keyboard.press('Space')
      expect((await response).status()).toBe(200)
      await expect(page.getByTestId('shutdown-result')).toContainText('取消成功')
      await expect(page.getByTestId('shutdown-result-back')).toBeFocused()
      await page.keyboard.press('Enter')
      await expect(toggle).toBeFocused()
      await expect(page.getByRole('navigation', { name: '主导航' }).getByRole('tab', { selected: true })).toHaveText('Orchestrate')
      await toggle.tap()
      await page.getByRole('tab', { name: 'suite' }).tap()
      await expect(page.getByRole('heading', { name: 'Suite', level: 1 })).toBeVisible()
    })
  }

  test('a shared desktop preference survives reload, the breakpoint and rotation without pushing content', async ({ page }) => {
    server = await startServer()
    await page.goto(`${server.baseURL}?layout=expanded&other=keep`)
    const toggle = page.getByRole('button', { name: '展开导航' })
    const main = page.getByRole('main')
    const navigation = page.getByRole('navigation', { name: '主导航' })
    const home = navigation.getByRole('tab', { name: 'Orchestrate', exact: true, selected: true })
    await expect(home).toBeVisible()
    await navigation.getByRole('tab', { name: 'chat', exact: true }).tap()
    await expect(page.getByTestId('panel-sessions')).toBeVisible()
    await page.reload()
    await expect(home).toBeVisible()
    await expect(page.getByRole('tabpanel', { name: '对话' })).toBeVisible()
    for (const [width, height] of [[390, 844], [701, 700], [700, 701], [844, 390], [390, 844]]) {
      await page.setViewportSize({ width, height })
      if (width > 700) {
        await expect(page.getByRole('button', { name: '收起导航' })).toBeVisible()
        await expect(navigation.getByRole('tab')).toHaveCount(9)
      } else {
        await expect(toggle).toBeVisible()
        await expect(navigation.getByRole('tab')).toHaveCount(4)
        const before = await main.boundingBox()
        await toggle.tap()
        await expect(navigation.getByRole('tab')).toHaveCount(9)
        expect(await page.locator('main').boundingBox()).toEqual(before)
        await page.keyboard.press('Escape')
        await expect(toggle).toBeFocused()
      }
      expect(new URL(page.url()).searchParams.get('layout')).toBe('expanded')
      expect(new URL(page.url()).searchParams.get('other')).toBe('keep')
    }
  })
})

let server: E2EServer | null = null
test.afterEach(async () => { await server?.cleanup(); server = null })

test('P1: compact work navigation expands on desktop and reload preserves layout but returns to Orchestrate', async ({ page }) => {
  server = await startServer()
  await page.goto(server.baseURL)
  await expect(page.getByRole('navigation', { name: '主导航' }).getByRole('tab', { selected: true })).toHaveText('Orchestrate')
  await expect(page.getByRole('tab', { name: 'trigger', exact: true })).toBeVisible()
  await expect(page.getByRole('tab', { name: 'task', exact: true })).toHaveCount(0)
  await page.getByRole('button', { name: '展开导航' }).click()
  await page.getByRole('tab', { name: 'scheduler', exact: true }).click()
  await expect(page.getByTestId('panel-scheduler')).toBeVisible()
  await page.reload()
  await expect(page.getByRole('navigation', { name: '主导航' }).getByRole('tab', { selected: true })).toHaveText('Orchestrate')
  await expect(page.getByRole('button', { name: '收起导航' })).toBeVisible()
  await expect(page.getByRole('heading', { name: 'Orchestrate', level: 1 })).toBeVisible()
  await expect(page.getByRole('tabpanel', { name: '对话' })).toBeVisible()
})
