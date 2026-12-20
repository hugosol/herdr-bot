import fs from 'node:fs'
import { expect, test } from '@playwright/test'
import { startServer } from '../support/support'
import { activate, expectNoHorizontalOverflow, switchToTaskList } from '../support/ui'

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
          { ...preset, id: 'review', name: '代码审查' },
          { ...preset, id: 'release', name: '发布巡检' },
          { ...preset, id: 'long', name: '检查前端、后端和部署环境的全部依赖并生成可供复核的报告' },
          manager,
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
        await list.screenshot({ path: info.outputPath('cards.png') })
        await activate(disabled, touch)
        await expect(chat).toHaveCount(0)
        if (touch) await disabled.getByRole('button', { name: '翻转卡片：流程管理' }).tap()
        await activate(disabled.getByTestId('task-edit'), touch)
        await expect(page.getByTestId('task-name')).toHaveValue(manager.name)
        await activate(page.getByTestId('task-cancel'), touch)
        await activate(review.getByTestId('task-create-chat'), touch)
        await expect(chat.getByTestId('task')).toHaveValue('review')
        await activate(chat.getByTestId('chat-create-close'), touch)
        if (touch) await flip.tap()
        else await review.hover()
        const remove = review.getByTestId('task-delete')
        if (touch) await remove.tap({ trial: true })
        else await remove.click({ trial: true })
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
