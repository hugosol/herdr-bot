import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { SchedulerPanel } from '../../src/scheduler/SchedulerPanel'

const legacy = { name: 'Review Bot', when: 'When asked', description: 'Review the work', input_rule: 'Brief', output_rule: 'Review notes' }
const visibility = () => screen.getByRole('checkbox', { name: 'visible' })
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
      case '/api/tasks': return json({ tasks: [], options: { agents: [], models: [], skills: [], thinking: {} } })
      default: throw new Error(`Unexpected request: ${url}`)
    }
  })
  render(<SchedulerPanel active view="bot" onViewChange={() => {}} onTask={() => {}} onZones={() => {}} />)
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
      await user.click(button('edit'))
      await screen.findByRole('form', { name: 'Bot 编辑' })
    },
    async save() {
      await user.click(button('save'))
      await waitFor(() => expect(screen.queryByRole('form', { name: 'Bot 编辑' })).not.toBeInTheDocument())
    },
  }
}

it('toggles visible directly from details and preserves all other Bot fields', async () => {
  const editor = setup()
  await editor.openDetail()
  const toggle = screen.getByRole('button', { name: 'visible' })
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
  const toggle = screen.getByRole('button', { name: 'visible' })
  await editor.user.click(toggle)
  expect(await screen.findByRole('alert')).toHaveTextContent(message)
  expect(toggle).toHaveAttribute('aria-pressed', 'true')
  expect(toggle).toBeEnabled()
  expect(editor.saved()).toEqual(legacy)
})

it('defaults new Bot drafts to open and tracks raw JSON changes without rewriting the draft', async () => {
  const editor = setup()
  await editor.user.click(button('new'))
  expect(await screen.findByRole('checkbox', { name: 'visible' })).toBeChecked()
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

it('defaults legacy Bots to open and keeps a closed Bot editable when changing its target', async () => {
  const editor = setup()
  await editor.open()
  expect(visibility()).toBeChecked()
  await editor.user.click(visibility())
  expect(JSON.parse(jsonEditor().value)).toEqual({ ...legacy, visible: false })
  await editor.save()
  expect(editor.saved()).toEqual({ ...legacy, visible: false })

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
