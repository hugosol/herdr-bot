import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { SchedulerPanel } from '../../src/scheduler/SchedulerPanel'

const legacy = { name: 'Review Bot', when: 'When asked', description: 'Review the work', input_rule: 'Brief', output_rule: 'Review notes' }
const visibility = () => screen.getByRole('checkbox', { name: '向 chief 开放' })
const jsonEditor = () => screen.getByRole('textbox', { name: 'Bot 内容 JSON' }) as HTMLTextAreaElement
const button = (name: string) => screen.getByRole('button', { name })

afterEach(() => vi.unstubAllGlobals())

function setup() {
  let content: typeof legacy & { visible?: boolean; map_file?: string } = legacy
  const catalogBot = () => ({ visible: true, ...content, id: 'review' })
  const json = (value: unknown) => new Response(JSON.stringify(value))
  vi.stubGlobal('fetch', async (url: string, request?: RequestInit) => {
    switch (url) {
      case '/api/scheduler/bots': return json({ bots: [catalogBot()] })
      case '/api/scheduler/bots/new': return json({ ...legacy, visible: true })
      case '/api/scheduler/bots/edit': return json({
        id: 'review', content, revision: { file: 'review.json', original: JSON.stringify({ ...content, id: 'review' }) },
      })
      case '/api/scheduler/bots/save':
        content = JSON.parse(JSON.parse(String(request?.body)).content)
        return json(catalogBot())
      case '/api/scheduler/maps': return json({ files: ['review.json'], titles: { 'review.json': 'Review Map' } })
      case '/api/tasks': return json({ tasks: [], options: { agents: [], models: [], skills: [], thinking: {} } })
      default: throw new Error(`Unexpected request: ${url}`)
    }
  })
  render(<SchedulerPanel active view="bot" onViewChange={() => {}} onTask={() => {}} onZones={() => {}} />)
  const user = userEvent.setup()
  return {
    user,
    saved: () => content,
    async open() {
      const list = screen.getByRole('region', { name: '共享 Bot 列表' })
      await user.click(await within(list).findByRole('button', { name: 'Review Bot · review' }))
      await user.click(button('edit'))
      await screen.findByRole('form', { name: 'Bot 编辑' })
    },
    async save() {
      await user.click(button('save'))
      await waitFor(() => expect(screen.queryByRole('form', { name: 'Bot 编辑' })).not.toBeInTheDocument())
    },
  }
}

it('defaults new Bot drafts to open and tracks raw JSON changes without rewriting the draft', async () => {
  const editor = setup()
  await editor.user.click(button('new'))
  expect(await screen.findByRole('checkbox', { name: '向 chief 开放' })).toBeChecked()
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
