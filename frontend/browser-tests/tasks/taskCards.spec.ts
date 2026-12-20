import fs from 'node:fs'
import { expect, test } from '@playwright/test'
import { startServer } from '../support/support'
import { activate, expectNoHorizontalOverflow, saveTask, switchToTaskList } from '../support/ui'

test('卡面预览与保存结果一致，滚出视口停止播放，两种视图的分组悬停色相同', async ({ page }, info) => {
  const server = await startServer()
  try {
    await page.goto(`${server.baseURL}?layout=expanded`)
    await page.getByTestId('tab-tasks').click()
    await page.getByTestId('task-create-open').click()
    const editor = page.getByTestId('task-dialog')
    await editor.getByTestId('task-name').fill('夜间审查')
    const preview = editor.locator('figure')
    await editor.getByLabel('正面样式').selectOption('lights')
    await expect(preview.locator('.task-card__front')).toHaveCSS('background-color', 'rgb(21, 21, 21)')
    await editor.getByLabel('背面样式').selectOption('default')
    await expect(preview.locator('.task-card__back')).toHaveCSS('background-color', 'rgb(230, 224, 203)')
    await expect(preview.getByText('夜间审查')).toHaveCSS('color', 'rgb(63, 61, 54)')
    await editor.getByLabel('正面样式').selectOption('starfield')
    await expect(preview.getByText('夜间审查')).toBeVisible()
    await expect(preview.locator('.task-card__front')).toHaveCSS('background-image', /radial-gradient/)
    await editor.locator('.task-card-styles').screenshot({ path: info.outputPath('preview.png') })
    await editor.getByLabel('背面样式').selectOption('starfield')
    await expect(preview.locator('.task-card__back')).toHaveCSS('background-image', /radial-gradient/)
    await expect(preview.getByText(/思考：/)).toBeVisible()
    await expect(preview.locator('button')).toHaveCount(0)
    await saveTask(page)
    await expect(editor).toBeHidden()
    const saved = (await server.getTasks()).tasks.find(task => task.name === '夜间审查')!
    expect(saved).toMatchObject({ cardStyle: { front: 'starfield', back: 'starfield' } })
    const list = page.getByTestId('task-list')
    const card = list.locator(`[data-task-id="${saved.id}"]`)
    await expect(card.locator('.task-card__front')).toHaveCSS('background-image', /radial-gradient/)
    const group = list.locator('summary').first()
    const button = card.getByRole('button', { name: /group：夜间审查/ })
    async function hoverColors(target: typeof group) {
      await target.hover()
      return target.evaluate(async element => {
        await Promise.all(element.getAnimations({ subtree: true }).map(animation => animation.finished))
        const style = getComputedStyle(element)
        return [style.color, style.backgroundColor, getComputedStyle(element, '::before').backgroundColor]
      })
    }
    const cardColors = await hoverColors(group)
    await card.hover()
    const actionColors = await hoverColors(button)
    await switchToTaskList(page)
    expect(await hoverColors(group)).toEqual(cardColors)
    expect(await hoverColors(button)).toEqual(actionColors)

    const tasks = Array.from({ length: 48 }, (_, i) => ({ ...saved, id: `task-${i}`, name: `Task ${i}` }))
    fs.writeFileSync(server.storageFile, JSON.stringify({ tasks }))
    await page.setViewportSize({ width: 1280, height: 540 })
    await page.reload()
    await page.getByTestId('tab-tasks').click()
    const first = list.getByTestId('task-item').first()
    const last = list.getByTestId('task-item').last()
    const playing = () => first.evaluate(node => node.getAnimations({ subtree: true }).some(animation => animation.playState === 'running'))
    await first.scrollIntoViewIfNeeded()
    await expect.poll(playing).toBe(true)
    await last.scrollIntoViewIfNeeded()
    await expect(first).not.toBeInViewport()
    await expect.poll(playing).toBe(false)
    await first.scrollIntoViewIfNeeded()
    await expect.poll(playing).toBe(true)
  } finally {
    await server.cleanup()
  }
})

for (const touch of [false, true]) {
  test.describe(touch ? '触屏' : '鼠标', () => {
    test.use({ hasTouch: touch, viewport: touch ? { width: 390, height: 844 } : { width: 1280, height: 800 } })

    test('Task 卡片正反面都能发起 Chat，管理按钮独立操作', async ({ page }, info) => {
      const server = await startServer()
      try {
        const preset = {
          agent: 'omp', taskType: 'normal', model: 'gpt-6.1-sol', thinking: 'high', group: '开发',
          chatName: '{task.name}', skill: null, prompt: '',
        }
        const manager = { ...preset, id: 'manager', name: '流程管理', taskType: 'manager', agent: 'pi-durable', model: 'default', thinking: 'default' }
        fs.writeFileSync(server.storageFile, JSON.stringify({ tasks: [
          { ...preset, id: 'review', name: '代码审查', cardStyle: { front: 'starfield', back: 'starfield' } },
          { ...preset, id: 'release', name: '发布巡检', cardStyle: { front: 'unknown' } },
          { ...preset, id: 'swapped', name: '需求分析', cardStyle: { front: 'lights', back: 'default' } },
          { ...preset, id: 'long', name: '检查前端、后端和部署环境的全部依赖并生成可供复核的报告' },
          { ...manager, cardStyle: { front: 'starfield', back: 'starfield' } },
        ] }))
        async function openTasks() {
          await page.goto(`${server.baseURL}?layout=expanded`)
          if (touch) await page.getByRole('button', { name: '展开导航' }).tap()
          await activate(page.getByTestId('tab-tasks'), touch)
        }
        await openTasks()
        const list = page.getByTestId('task-list')
        const review = list.locator('[data-task-id="review"]')
        const disabled = list.locator('[data-task-id="manager"]')
        const chat = page.getByTestId('chat-creation-dialog')
        const flip = review.getByRole('button', { name: '翻转卡片：代码审查' })
        await expect(review.getByTestId('task-create-chat')).toBeVisible()
        await expectNoHorizontalOverflow(page)
        const front = review.locator('.task-card__front')
        const back = review.locator('.task-card__back')
        const movingStars = () => review.evaluate(card =>
          ['front', 'back'].map(face => card.querySelector(`.task-card__${face}`)!
            .getAnimations({ subtree: true }).filter(animation => animation.playState === 'running').length))
        await expect(front).toHaveCSS('background-image', /radial-gradient/)
        await expect(back).toHaveCSS('background-image', /radial-gradient/)
        await expect(disabled.locator('.task-card__front')).toHaveCSS('background-color', 'rgb(55, 55, 55)')
        await expect(disabled.locator('.task-card__back')).toHaveCSS('background-image', 'none')
        const release = list.locator('[data-task-id="release"]')
        const swapped = list.locator('[data-task-id="swapped"]')
        await expect(release.locator('.task-card__front')).toHaveCSS('background-color', 'rgb(230, 224, 203)')
        await expect(release.locator('.task-card__back')).toHaveCSS('background-color', 'rgb(21, 21, 21)')
        await expect(swapped.locator('.task-card__front')).toHaveCSS('background-color', 'rgb(21, 21, 21)')
        await expect(swapped.locator('.task-card__back')).toHaveCSS('background-color', 'rgb(230, 224, 203)')
        await expect.poll(movingStars).toEqual([3, 0])
        await page.emulateMedia({ reducedMotion: 'reduce' })
        await expect.poll(movingStars).toEqual([0, 0])
        await page.emulateMedia({ reducedMotion: 'no-preference' })
        await expect.poll(movingStars).toEqual([3, 0])
        await list.screenshot({ path: info.outputPath('cards.png') })
        if (touch) await swapped.getByRole('button', { name: '翻转卡片：需求分析' }).tap()
        else await swapped.hover()
        await swapped.getByTestId('task-edit').click({ trial: true })
        await list.screenshot({ path: info.outputPath('light-back.png') })
        await activate(disabled, touch)
        await expect(chat).toHaveCount(0)
        if (touch) await disabled.getByRole('button', { name: '翻转卡片：流程管理' }).tap()
        await activate(disabled.getByTestId('task-edit'), touch)
        await expect(page.getByTestId('task-name')).toHaveValue(manager.name)
        await page.getByLabel('背面样式').focus()
        await expect(page.getByText('背面预览')).toBeVisible()
        await page.locator('.task-card-styles').screenshot({ path: info.outputPath('back-preview.png') })
        await activate(page.getByTestId('task-cancel'), touch)
        await activate(review.getByTestId('task-create-chat'), touch)
        await expect(chat.getByTestId('task')).toHaveValue('review')
        await activate(chat.getByTestId('chat-create-close'), touch)
        if (touch) await flip.tap()
        else await review.hover()
        const remove = review.getByTestId('task-delete')
        if (touch) await remove.tap({ trial: true })
        else await remove.click({ trial: true })
        await expect.poll(movingStars).toEqual([0, 3])
        await list.screenshot({ path: info.outputPath('flipped.png') })
        await activate(review.getByTestId('task-delete'), touch)
        await expect(page.getByTestId('task-delete-dialog')).toBeVisible()
        await expect(chat).toHaveCount(0)
        await activate(page.getByTestId('task-delete-cancel'), touch)
        if (!touch) await review.hover()
        await activate(review.getByRole('button', { name: /group：代码审查/ }), touch)
        await expect(page.getByRole('dialog', { name: '代码审查 · group' })).toBeVisible()
        await expect(chat).toHaveCount(0)
        await activate(page.getByRole('button', { name: '取消', exact: true }), touch)
        if (!touch) await review.hover()
        await activate(review.getByTestId('task-create-chat'), touch)
        await expect(chat.getByTestId('task')).toHaveValue('review')
        await activate(chat.getByTestId('chat-create-close'), touch)
        await switchToTaskList(page, touch)
        await expect(review.getByText('查看配置与提示词')).toBeVisible()
        await openTasks()
        await expect(page.getByRole('button', { name: '切换到列表视图' })).toBeVisible()
      } finally {
        await server.cleanup()
      }
    })
  })
}
