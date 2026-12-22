import fs from 'node:fs'
import path from 'node:path'
import { expect, test } from '@playwright/test'
import { startServer, writeSuite } from '../support/support'
import { expectDialogInsideViewport, expectNoHorizontalOverflow, jsonPost, scrollToDialogAction, switchToTaskList, zoneRowFor } from '../support/ui'

// P49 approved seam: production browser UI + public HTTP, real disk and TOML.
// Source: ticket 07. Plausible violation: navigation loses concrete selections, a
// narrow dialog clips actions, or failures pretend to save/erase the user's draft.
// Each viewport exercises the controls, observes public persisted values, and
// captures both normal and error states. No page routes, in-memory API or Herdr double.
for (const profile of [
  { name: 'desktop', width: 1280, height: 900 },
  { name: 'mobile-viewport', width: 390, height: 844 },
]) {
  test(`P49 ${profile.name}: edit, navigate, persist and correct real failures`, async ({ page, browser }, info) => {
    await page.setViewportSize({ width: profile.width, height: profile.height })
    const server = await startServer()
    // Shipped options with isolated real entry files and a test-owned roots snapshot.
    // Launch is rejected before Herdr; no local toolkit installation is required.
    const metadata = fs.readFileSync(server.metadataFile, 'utf8')
    const actions: string[] = []
    const responses: unknown[] = []
    page.on('response', async response => {
      if (response.url().startsWith(`${server.baseURL}/api/`) && !response.url().includes('/sessions')) {
        try { responses.push({ url: response.url(), status: response.status(), body: await response.json() }) } catch { /* SSE is not a JSON receipt. */ }
      }
    })
    const dialog = page.getByTestId('task-dialog')
    const action = async (id: string) => {
      const control = page.getByTestId(id)
      await control.scrollIntoViewIfNeeded()
      await control.click()
      actions.push(`click ${id}`)
    }
    const capture = async (name: string, dialogId = 'task-dialog') => {
      await expectNoHorizontalOverflow(page)
      await expectDialogInsideViewport(page.getByTestId(dialogId))
      const file = info.outputPath(`${profile.name}-${name}.png`)
      await page.screenshot({ path: file })
      await info.attach(name, { path: file, contentType: 'image/png' })
      actions.push(`screenshot ${name}; no page overflow; dialog within viewport`)
    }
    const draft = {
      name: 'P49 发布巡检',
      harness: 'omp', taskType: 'normal', model: 'gpt-6.1-sol', thinking: 'high', skill: 'code-review',
      prompt: '第一行：检查发布\n第二行：保留中文、"引号" 与 C:\\alpha',
    }
    try {
      await page.goto(server.baseURL)
      if (profile.name === 'mobile-viewport') await page.getByRole('button', { name: '展开导航' }).click()
      await action('tab-tasks')
      await action('task-create-open')
      await page.getByTestId('task-name').fill(draft.name)
      await page.getByTestId('task-model').selectOption('gpt-6.1-sol')
      await page.getByTestId('task-thinking').selectOption('high')
      await page.getByTestId('task-skill').selectOption('code-review')
      await page.getByTestId('task-prompt').fill(draft.prompt)
      actions.push('fill all preset fields')
      await page.getByTestId('task-name').scrollIntoViewIfNeeded()
      await capture('preset')
      await action('task-next')
      await expect(page.getByTestId('task-suite')).toHaveValue('')
      await capture('extensions')
      await action('task-back')
      for (const [id, expected] of [['name', draft.name], ['harness', 'omp'], ['model', 'gpt-6.1-sol'], ['thinking', 'high'], ['skill', 'code-review'], ['prompt', draft.prompt]]) {
        await expect(page.getByTestId(`task-${id}`)).toHaveValue(expected)
      }
      await action('task-next')
      await action('task-next')
      for (const [id, expected] of Object.entries({ name: draft.name, harness: 'oh-my-pi', model: 'GPT-6.1-Sol', thinking: 'high', skill: '/code-review', prompt: draft.prompt, discovery: '关闭' })) {
        await expect(page.getByTestId(`summary-${id}`)).toHaveText(expected)
      }
      expect((await server.getTasks()).tasks).toEqual([])
      await capture('summary')
      await scrollToDialogAction(dialog, page.getByTestId('save-task'))
      await capture('summary-actions')
      await action('save-task')
      await expect(page.getByTestId('task-feedback')).toHaveAttribute('data-kind', 'success')
      const saved = (await server.getTasks()).tasks[0]
      expect(saved).toEqual({ id: expect.any(String), ...draft })
      actions.push('public GET matches all summary literals; nothing saved before explicit save')

      await switchToTaskList(page)
      actions.push('click 切换到列表视图')
      await action('task-edit')
      await page.getByTestId('task-name').fill('P49 编辑后巡检')
      await page.getByTestId('task-harness').selectOption('pi')
      await expect(page.getByTestId('task-model')).toHaveValue('default')
      await expect(page.getByTestId('task-thinking')).toHaveValue('default')
      await page.getByTestId('task-model').selectOption('deepseek-flash')
      await page.getByTestId('task-thinking').selectOption('off')
      await page.getByTestId('task-skill').selectOption('teach')
      await page.getByTestId('task-prompt').fill('编辑第一行\n编辑第二行')
      await action('task-next')
      await action('task-back')
      await expect(page.getByTestId('task-prompt')).toHaveValue('编辑第一行\n编辑第二行')
      await expect(page.getByTestId('task-thinking')).toHaveValue('off')
      await action('task-next')
      await action('task-next')
      const edited = { ...saved, name: 'P49 编辑后巡检', harness: 'pi', model: 'deepseek-flash', thinking: 'off', skill: 'teach', prompt: '编辑第一行\n编辑第二行' }
      const originalMode = fs.statSync(server.storageFile).mode
      fs.chmodSync(server.storageFile, 0o444)
      try {
        await action('save-task')
        await expect(page.getByTestId('task-form-error')).toHaveAttribute('data-kind', 'error')
        expect((await server.getTasks()).tasks).toEqual([saved])
        await page.getByTestId('task-form-error').scrollIntoViewIfNeeded()
        await capture('persistence-error')
      } finally { fs.chmodSync(server.storageFile, originalMode) }
      await action('task-back')
      await action('task-back')
      await expect(page.getByTestId('task-name')).toHaveValue(edited.name)
      await expect(page.getByTestId('task-prompt')).toHaveValue(edited.prompt)
      await action('task-next')
      await action('task-next')
      await action('save-task')
      await expect(page.getByTestId('task-feedback')).toHaveAttribute('data-kind', 'success')
      expect((await server.getTasks()).tasks).toEqual([edited])
      actions.push('real read-only storage rejected; prior task unchanged; draft retained; retry persisted edited values')

      // Suite replaces the retired optional-extension picker. A missing Suite
      // remains an explicit invalid reference until the user chooses none.
      const directory = writeSuite(server, { id: 'responsive-tools-pi', name: '视口工具集', harness: 'pi' })
      await action('task-edit')
      await action('task-next')
      await page.getByTestId('task-suite').selectOption('responsive-tools-pi')
      await action('task-next')
      await action('save-task')
      await expect(page.getByTestId('task-feedback')).toHaveAttribute('data-kind', 'success')
      const selected = { ...edited, suite: 'responsive-tools-pi' }
      expect((await server.getTasks()).tasks).toEqual([selected])
      fs.unlinkSync(path.join(directory, 'suite.json'))
      await action('task-edit')
      await expect(page.getByTestId('task-selection-error')).toContainText('responsive-tools-pi')
      await action('task-next')
      await expect(page.getByTestId('task-suite-issue')).toContainText('responsive-tools-pi')
      await capture('unavailable-selection')
      await page.getByTestId('task-suite').selectOption('')
      await action('task-next')
      await expect(page.getByTestId('summary-suite')).toHaveText('不选 Suite')
      await action('save-task')
      await expect(page.getByTestId('task-feedback')).toHaveAttribute('data-kind', 'success')
      expect((await server.getTasks()).tasks).toEqual([edited])
      actions.push('missing Suite reference shown; explicit correction persists; no old extension selector')

      // Real missing-file dependency, not a mocked error response. No real harness
      // or fixture is launched: the service must reject during dependency checks.
      const missing = path.join(path.dirname(server.metadataFile), 'missing-model-cost.ts')
      const broken = metadata.replace(/(id = 'pi-model-cost'[\s\S]*?entrypoint = )'[^']+'/, `$1'${missing}'`)
      expect(broken).not.toBe(metadata)
      fs.writeFileSync(server.metadataFile, broken)
      const zonePath = path.join(path.dirname(server.metadataFile), 'p49-zone')
      fs.mkdirSync(zonePath)
      const zone = (await jsonPost(server.baseURL, '/api/zones', { id: 'test/zone', path: zonePath })).zones[0].id
      if (profile.name === 'mobile-viewport') await page.getByRole('button', { name: '展开导航' }).click()
      await action('tab-files')
      await zoneRowFor(page, zone).getByTestId('zone-launch-agent').click()
      await expect(page.getByTestId('agent-name-preview')).toHaveAttribute('data-state', 'ready')
      await page.getByTestId('agent-input').fill('P49 依赖失败后修正\n保留本次输入')
      await action('agent-launch-submit')
      await expect(page.getByTestId('agent-request-error')).toContainText(missing)
      await expect(page.getByTestId('agent-request-error')).toContainText('不存在')
      await expect(page.getByTestId('agent-request-error')).toContainText('未创建 Herdr Tab、未启动 harness、未提交输入')
      await expect(page.getByTestId('agent-launch-success')).toHaveCount(0)
      await page.getByTestId('agent-request-error').scrollIntoViewIfNeeded()
      await capture('dependency-error', 'agent-launch-dialog')
      await scrollToDialogAction(page.getByTestId('agent-launch-dialog'), page.getByTestId('agent-launch-close'))
      await capture('dependency-actions', 'agent-launch-dialog')
      await expect(page.getByTestId('agent-input')).toHaveValue('P49 依赖失败后修正\n保留本次输入')
      fs.writeFileSync(server.metadataFile, metadata)
      await action('agent-launch-close')
      await zoneRowFor(page, zone).getByTestId('zone-launch-agent').click()
      await expect(page.getByTestId('agent-name-preview')).toHaveAttribute('data-state', 'ready')
      await action('agent-launch-close')
      actions.push('missing real dependency rejected before side effects; input retained; restored metadata; reopened launch; no successful real harness launch claimed')
      await server.restart()
      expect((await server.getTasks()).tasks).toEqual([{ ...edited }])
      actions.push('real process restart retains corrected edited task')
    } finally {
      const record = { profile, browser: browser.version(), service: 'built Axum executable + Vite production assets', metadata: 'shipped meta-data/task-options.toml options, isolated roots and real sentinel entry files; isolated copy modified for faults', baseURL: server.baseURL, actions, responses, limitation: 'P49 viewport only; not real phone touch, keyboard, input or P50/H2; no successful Herdr/harness launch tested' }
      fs.writeFileSync(info.outputPath(`${profile.name}-operations.json`), JSON.stringify(record, null, 2))
      await server.cleanup()
    }
  })
}
