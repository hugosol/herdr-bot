

import { expect, test } from '@playwright/test'

import { startServer, type E2EServer } from '../support/support'

let server: E2EServer | null = null


function contrastRatio(foreground: string, background: string): number {
  const rgb = (css: string): [number, number, number] => {
    const match = css.match(/rgba?\(([^)]+)\)/)
    if (match === null) throw new Error(`无法解析颜色：${css}`)
    const [red, green, blue] = match[1].split(',').slice(0, 3).map(Number)
    return [red, green, blue]
  }
  const luminance = (css: string) => {
    const channels = rgb(css).map((channel) => {
      const value = channel / 255
      return value <= 0.03928 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4
    })
    return 0.2126 * channels[0] + 0.7152 * channels[1] + 0.0722 * channels[2]
  }
  const first = luminance(foreground)
  const second = luminance(background)
  return (Math.max(first, second) + 0.05) / (Math.min(first, second) + 0.05)
}

test.afterEach(async () => {
  try { await server?.cleanup() }
  finally { server = null }
})

test('顶层标签、Task 预设选择和下拉文字对比度', async ({ page }) => {
  server = await startServer()
  await page.goto(server.baseURL)

  await expect(page.getByTestId('tab-orchestrate')).toHaveAttribute('aria-selected', 'true')

  await page.getByTestId('tab-tasks').click()
  await expect(page.getByTestId('task-empty')).toBeVisible()
  await page.getByTestId('task-create-open').click()
  const dialog = page.getByTestId('task-dialog')
  await expect(dialog).toBeVisible()

  // 选中项文本与控件值一致；实际渲染颜色对深色背景保持可读对比度。
  const model = page.getByTestId('task-model')
  const initialModel = await model.evaluate((select: HTMLSelectElement) => {
    const control = getComputedStyle(select)
    const option = select.selectedOptions[0]
    const optionStyle = getComputedStyle(option)
    return {
      color: control.color,
      backgroundColor: control.backgroundColor,
      optionColor: optionStyle.color,
      selectedText: option.textContent,
    }
  })
  expect(initialModel.selectedText).toBe('Default Model')
  expect(contrastRatio(initialModel.color, initialModel.backgroundColor)).toBeGreaterThan(4.5)
  expect(contrastRatio(initialModel.optionColor, initialModel.backgroundColor)).toBeGreaterThan(4.5)

  await model.selectOption('deepseek-flash')
  const selectedModel = await model.evaluate((select: HTMLSelectElement) => ({
    value: select.value,
    selectedText: select.selectedOptions[0]?.textContent ?? '',
    color: getComputedStyle(select).color,
    backgroundColor: getComputedStyle(select).backgroundColor,
  }))
  expect(selectedModel.value).toBe('deepseek-flash')
  expect(selectedModel.selectedText).toBe('DeepSeek-Flash')
  expect(contrastRatio(selectedModel.color, selectedModel.backgroundColor)).toBeGreaterThan(4.5)

  const thinking = page.getByTestId('task-thinking')
  const skill = page.getByTestId('task-skill')
  await expect(thinking).toHaveValue('default')
  await expect(skill).toHaveValue('')
  expect(
    await thinking.evaluate((select: HTMLSelectElement) => select.selectedOptions[0]?.textContent),
  ).toBe('沿用 Harness 默认值')
  expect(await skill.evaluate((select: HTMLSelectElement) => select.selectedOptions[0]?.textContent)).toBe('无')

})



