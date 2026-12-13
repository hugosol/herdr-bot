import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import { MapRulesEditor } from '../../src/scheduler/maps/MapRulesEditor'

afterEach(() => vi.unstubAllGlobals())

it('preserves Markdown and file declarations in the same revisioned save', async () => {
  const map_input_rule = { description: '# 原材料\n\n保留 **格式**。  \n', files: [{ id: 'brief', required: true, description: '业务委托及约束。' }] }
  const revision = { file: 'map.json', original: '{"title":"Map"}' }
  const ruleUrl = '/api/scheduler/maps/map.json/inputs'
  const fetcher = vi.fn(async (request: RequestInfo | URL, init?: RequestInit) => {
    if (String(request) === '/api/tasks') return Response.json({ tasks: [], options: { agents: [], models: [], thinking: {}, skills: [], suites: [] } })
    if (String(request) === '/api/zones') return Response.json({ zones: [] })
    if (String(request) !== ruleUrl) throw new Error(`Unexpected request ${request}`)
    return Response.json(init?.method === 'POST' ? { title: 'Map', description: '', nodes: {}, map_input_rule } : { map_input_rule, revision })
  })
  vi.stubGlobal('fetch', fetcher)
  const onSaved = vi.fn()
  render(<MapRulesEditor file="map.json" onClose={vi.fn()} onSaved={onSaved} />)
  const prose = screen.getByRole('textbox', { name: 'Map 输入要求 Markdown' })
  await waitFor(() => expect(prose).toHaveValue(map_input_rule.description))
  expect(screen.getByRole('textbox', { name: 'Map 文件输入声明 JSON' })).toHaveValue(JSON.stringify(map_input_rule.files, null, 2))
  const edited = `${map_input_rule.description}\n补充说明。`
  fireEvent.change(prose, { target: { value: edited } })
  fireEvent.click(screen.getByRole('button', { name: '保存公开规则' }))
  await waitFor(() => expect(onSaved).toHaveBeenCalledOnce())
  const save = fetcher.mock.calls.find(([, init]) => init?.method === 'POST')
  expect(JSON.parse(String(save?.[1]?.body))).toEqual({ map_input_rule: { ...map_input_rule, description: edited }, revision })
})

it('loads unavailable defaults and saves selected or cleared values', async () => {
  const revision = { file: 'map.json', original: '{}' }
  const previous = { default_manager_task_id: 'task-retired', default_zone: 'test/retired' }
  const fetcher = vi.fn(async (request: RequestInfo | URL, init?: RequestInit) => {
    switch (String(request)) {
      case '/api/tasks': return Response.json({ tasks: [{ id: 'task-next', name: 'Coordinator', taskType: 'manager', agent: 'pi-durable',
        chatName: '{chat.no}', model: 'default', thinking: 'default', skill: null, prompt: '' }], options: { agents: ['pi-durable'], models: ['default'], thinking: {}, skills: [], suites: [] } })
      case '/api/zones': return Response.json({ zones: [{ id: 'test/available', path: 'C:/zones/available' }] })
      case '/api/scheduler/maps/map.json/inputs': return Response.json(init?.method === 'POST'
        ? { title: 'Map', description: '', nodes: {} } : { ...previous, revision })
      default: throw new Error(`Unexpected request ${request}`)
    }
  })
  vi.stubGlobal('fetch', fetcher)
  const onSaved = vi.fn()
  render(<MapRulesEditor file="map.json" onClose={vi.fn()} onSaved={onSaved} />)
  const manager = screen.getByRole('combobox', { name: '默认管理者 Task' })
  const zone = screen.getByRole('combobox', { name: '默认发起 zone' })
  await waitFor(() => expect(manager).not.toBeDisabled())
  expect(manager).toHaveValue('task-retired')
  expect(zone).toHaveValue('test/retired')
  expect(screen.getByRole('option', { name: 'task-retired（不可用）' })).toBeDisabled()
  expect(screen.getByRole('option', { name: 'test/retired（不可用）' })).toBeDisabled()
  fireEvent.change(manager, { target: { value: 'task-next' } })
  fireEvent.change(zone, { target: { value: 'test/available' } })
  fireEvent.click(screen.getByRole('button', { name: '保存公开规则' }))
  await waitFor(() => expect(onSaved).toHaveBeenCalledOnce())
  fireEvent.change(zone, { target: { value: '' } })
  fireEvent.click(screen.getByRole('button', { name: '保存公开规则' }))
  await waitFor(() => expect(onSaved).toHaveBeenCalledTimes(2))
  expect(fetcher.mock.calls.filter(([, init]) => init?.method === 'POST').map(([, init]) => JSON.parse(String(init?.body)))).toEqual([
    { default_manager_task_id: 'task-next', default_zone: 'test/available', revision },
    { default_manager_task_id: 'task-next', revision },
  ])
})
