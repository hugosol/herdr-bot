import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { SchedulerPanel } from '../../src/scheduler/SchedulerPanel'

const legacy = { name: 'Review Bot', when: 'When asked', description: 'Review the work', input_rule: 'Brief', output_rule: 'Review notes' }
const visibility = () => screen.getByRole('checkbox', { name: '对 chief 可见（visible）' })
const jsonEditor = () => screen.getByRole('textbox', { name: 'Bot 内容 JSON' }) as HTMLTextAreaElement
const button = (name: string) => screen.getByRole('button', { name })

afterEach(() => vi.unstubAllGlobals())

function setup({ rejectSave = false, staleVisible = false } = {}) {
  let content: typeof legacy & { visible?: boolean; map_file?: string } = legacy
  const catalogBot = () => ({ visible: true, ...content, id: 'review' })
  const json = (value: unknown) => new Response(JSON.stringify(value))
  vi.stubGlobal('fetch', async (url: string, request?: RequestInit) => {
    switch (url) {
      case '/api/scheduler/bots': return json({ bots: [catalogBot()] })
      case '/api/scheduler/bots/new': return json({ ...legacy, visible: true })
      case '/api/scheduler/bots/edit': return json({
        id: 'review', content: staleVisible ? { ...content, visible: false } : content, revision: { file: 'review.json', original: JSON.stringify({ ...content, id: 'review' }) },
      })
      case '/api/scheduler/bots/save':
        if (rejectSave) return new Response(JSON.stringify({ message: 'Bot 文件已变化；请重新加载。' }), { status: 409 })
        content = JSON.parse(JSON.parse(String(request?.body)).content)
        return json(catalogBot())
      case '/api/scheduler/maps': return json({ files: ['review.json'], titles: { 'review.json': 'Review Map' } })
      case '/api/tasks': return json({
        tasks: [
          { id: 'worker', taskType: 'normal', harness: 'pi' },
          { id: 'console', taskType: 'normal', harness: 'pi-durable' },
          { id: 'chief', taskType: 'chief', harness: 'pi-durable' },
          { id: 'retired', taskType: 'chief', harness: 'omp' },
          { id: 'manager', taskType: 'manager', harness: 'pi-durable' },
        ].map(task => ({ ...task, name: task.id, model: 'default', thinking: 'default', skill: null, prompt: '' })),
        options: { harnesses: ['pi', 'pi-durable', 'omp'], models: ['default'], skills: [], suites: [], thinking: {} },
      })
      default: throw new Error(`Unexpected request: ${url}`)
    }
  })
  render(<SchedulerPanel onConsoleLaunched={vi.fn()} active view="bot" onViewChange={() => {}} onTask={() => {}} onDocks={() => {}} />)
  const user = userEvent.setup()
  async function openDetail() {
    const list = screen.getByRole('region', { name: '共享 Bot 列表' })
    await user.click(await within(list).findByRole('button', { name: 'Review Bot · review' }))
  }
  return {
    openDetail,
    user,
    saved: () => content,
    async open() {
      await openDetail()
      await user.click(button('编辑 Bot'))
      await screen.findByRole('form', { name: 'Bot 编辑' })
    },
    async save() {
      await user.click(button('保存 Bot'))
      await waitFor(() => expect(screen.queryByRole('form', { name: 'Bot 编辑' })).not.toBeInTheDocument())
    },
  }
}

it('filters visible Bots without saving, combines search and groups, and clears an empty result', async () => {
  const bots = [
    { ...legacy, id: 'open', name: 'Open review', visible: true, group: 'Review' },
    { ...legacy, id: 'closed', name: 'Closed review', visible: false, group: 'Review' },
    { ...legacy, id: 'other', name: 'Other Bot', visible: true, group: 'Other' },
  ]
  const fetcher = vi.fn(async (url: string) => new Response(JSON.stringify(url === '/api/scheduler/bots'
    ? { bots } : { tasks: [], options: { harnesses: [], models: [], skills: [], suites: [], thinking: {} } })))
  vi.stubGlobal('fetch', fetcher)
  render(<SchedulerPanel onConsoleLaunched={vi.fn()} active view="bot" onViewChange={() => {}} onTask={() => {}} onDocks={() => {}} />)
  const user = userEvent.setup()
  const list = within(screen.getByRole('region', { name: '共享 Bot 列表' }))
  const toggle = await list.findByRole('button', { name: '仅显示 visible Bot' })
  const requests = fetcher.mock.calls.length
  expect(list.getAllByRole('listitem')).toHaveLength(2)
  expect(toggle).toHaveAttribute('aria-pressed', 'true')
  expect(list.queryByRole('button', { name: 'Closed review · closed' })).not.toBeInTheDocument()
  expect(list.getByRole('status')).toHaveTextContent('显示 2 / 3 个 Bot')
  await user.click(toggle)
  expect(list.getByRole('button', { name: 'Closed review · closed' })).toBeInTheDocument()
  toggle.focus()
  await user.keyboard(' ')
  expect(toggle).toHaveAttribute('aria-pressed', 'true')
  const chooser = list.getByRole('button', { name: /分组筛选/ })
  await user.click(chooser)
  await user.click(list.getByRole('checkbox', { name: 'Review' }))
  await user.click(list.getByRole('button', { name: '排除' }))
  expect(list.getByRole('button', { name: 'Other Bot · other' })).toBeVisible()
  expect(list.queryByRole('button', { name: 'Open review · open' })).not.toBeInTheDocument()
  await user.click(list.getByRole('checkbox', { name: 'Other' }))
  expect(list.queryByRole('listitem')).not.toBeInTheDocument()
  await user.click(list.getByRole('button', { name: '仅显示' }))
  expect(list.getAllByRole('listitem')).toHaveLength(2)
  await user.click(list.getByRole('checkbox', { name: 'Other' }))
  await user.keyboard('{Escape}')
  expect(chooser).toHaveFocus()
  expect(list.getByRole('status')).toHaveTextContent('显示 1 / 3 个 Bot')
  await user.type(list.getByRole('searchbox'), 'Closed')
  expect(list.getByText('没有匹配的 Bot。清除筛选可查看全部。')).toBeInTheDocument()
  await user.click(toggle)
  expect(list.getByRole('button', { name: 'Closed review · closed' })).toBeInTheDocument()
  await user.click(toggle)
  await user.click(list.getByRole('button', { name: '清除筛选' }))
  expect(toggle).toHaveAttribute('aria-pressed', 'false')
  expect(list.getByRole('searchbox')).toHaveValue('')
  expect(chooser).toHaveTextContent('全部分组')
  expect(list.getByRole('status')).toHaveTextContent('显示 3 / 3 个 Bot')
  expect(fetcher.mock.calls).toHaveLength(requests)
})

it('toggles visible directly from details and preserves all other Bot fields', async () => {
  const editor = setup()
  await editor.openDetail()
  const toggle = screen.getByRole('button', { name: '对 chief 可见（visible）' })
  expect(toggle).toHaveAttribute('aria-pressed', 'true')
  for (const visible of [false, true]) {
    await editor.user.click(toggle)
    await waitFor(() => expect(toggle).toHaveAttribute('aria-pressed', String(visible)))
    expect(editor.saved()).toEqual({ ...legacy, visible })
    expect(screen.queryByRole('form', { name: 'Bot 编辑' })).not.toBeInTheDocument()
  }
})

it.each([
  { options: { rejectSave: true }, message: 'Bot 文件已变化；请重新加载。' },
  { options: { staleVisible: true }, message: 'visible 已变化；请刷新后重新切换。' },
])('keeps the displayed state when an inline toggle fails: $message', async ({ options, message }) => {
  const editor = setup(options)
  await editor.openDetail()
  const toggle = screen.getByRole('button', { name: '对 chief 可见（visible）' })
  await editor.user.click(toggle)
  expect(await screen.findByRole('alert')).toHaveTextContent(message)
  expect(toggle).toHaveAttribute('aria-pressed', 'true')
  expect(toggle).toBeEnabled()
  expect(editor.saved()).toEqual(legacy)
})

it('defaults new Bot drafts to open and tracks raw JSON changes without rewriting the draft', async () => {
  const editor = setup()
  await editor.user.click(button('新增 Bot'))
  expect(await screen.findByRole('checkbox', { name: '对 chief 可见（visible）' })).toBeChecked()
  fireEvent.change(jsonEditor(), { target: { value: '{ "visible": false }' } })
  expect(visibility()).not.toBeChecked()
  const unfinished = '{ "visible": '
  fireEvent.change(jsonEditor(), { target: { value: unfinished } })
  expect(visibility()).toBeDisabled()
  expect(jsonEditor()).toHaveValue(unfinished)
  fireEvent.change(jsonEditor(), { target: { value: JSON.stringify(legacy) } })
  expect(visibility()).toBeChecked()
  expect(JSON.parse(jsonEditor().value)).toEqual(legacy)
})

it('binds a pi-durable chief for Trigger without exposing manager or retired chief targets', async () => {
  const editor = setup()
  await editor.open()
  const select = screen.getByRole('combobox', { name: 'Task' })
  const tasks = within(select)
  expect(await tasks.findByRole('option', { name: 'worker · worker' })).toBeEnabled()
  expect(tasks.getByRole('option', { name: /console.*仅 Trigger/ })).toBeEnabled()
  expect(tasks.queryByRole('option', { name: /manager|retired/ })).not.toBeInTheDocument()
  fireEvent.change(jsonEditor(), { target: { value: JSON.stringify({ ...legacy, task_id: 'manager' }) } })
  expect(select).toBeInvalid()
  await editor.user.click(button('保存 Bot'))
  expect(editor.saved()).toEqual(legacy)
  await editor.user.selectOptions(select, tasks.getByRole('option', { name: /chief.*仅 Trigger/ }))
  expect(select).toBeValid()
  expect(select).toHaveAccessibleDescription(/不能用于 Map 节点或 chief 委派/)
  await editor.save()
  expect(editor.saved()).toEqual({ ...legacy, task_id: 'chief' })
  await editor.open()
  expect(screen.getByRole('combobox', { name: 'Task' })).toHaveDisplayValue(/chief.*仅 Trigger/)
  expect(screen.queryByText(/当前引用无效/)).not.toBeInTheDocument()
})

it('defaults legacy Bots to open and keeps a closed Bot editable when changing its target', async () => {
  const editor = setup()
  await editor.open()
  expect(visibility()).toBeChecked()
  await editor.user.click(visibility())
  expect(JSON.parse(jsonEditor().value)).toEqual({ ...legacy, visible: false })
  await editor.save()
  expect(editor.saved()).toEqual({ ...legacy, visible: false })
  expect(screen.queryByRole('button', { name: 'Review Bot · review' })).not.toBeInTheDocument()
  await editor.user.click(button('仅显示 visible Bot'))
  await editor.open()
  expect(visibility()).not.toBeChecked()
  const map = screen.getByRole('combobox', { name: 'Map' })
  await waitFor(() => expect(map).toBeEnabled())
  await editor.user.selectOptions(map, 'review.json')
  await editor.save()
  expect(editor.saved()).toEqual({ ...legacy, visible: false, map_file: 'review.json' })

  await editor.open()
  expect(visibility()).not.toBeChecked()
  await editor.user.click(visibility())
  await editor.save()
  expect(editor.saved()).toEqual({ ...legacy, visible: true, map_file: 'review.json' })
  await editor.open()
  expect(visibility()).toBeChecked()
})
