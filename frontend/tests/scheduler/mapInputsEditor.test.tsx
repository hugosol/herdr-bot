import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import { MapRulesEditor } from '../../src/scheduler/maps/MapRulesEditor'

afterEach(() => vi.unstubAllGlobals())

it('preserves variable defaults and accepts edited bindings without discarding duplicate public names', async () => {
  const variables = [{ id: 'document', description: '原文', default: { text: '保留空白。  \n' } }]
  const inputs = { brief: { variable: 'document', required: true, mode: 'text' } }
  const outputs = { result: 'document' }
  const revision = { file: 'map.json', original: '{"title":"Map"}' }
  const ruleUrl = '/api/scheduler/maps/map.json/inputs'
  const fetcher = vi.fn(async (request: RequestInfo | URL, init?: RequestInit) => {
    if (String(request) === '/api/tasks') return Response.json({ tasks: [], options: { harnesses: [], models: [], thinking: {}, skills: [], suites: [] } })
    if (String(request) === '/api/docks') return Response.json({ docks: [] })
    if (String(request) !== ruleUrl) throw new Error(`Unexpected request ${request}`)
    return Response.json(init?.method === 'POST' ? { title: 'Map', description: '', nodes: {}, variables, inputs, outputs } : { variables, inputs, revision })
  })
  vi.stubGlobal('fetch', fetcher)
  const onSaved = vi.fn()
  render(<MapRulesEditor file="map.json" onClose={vi.fn()} onSaved={onSaved} />)
  const variableField = screen.getByRole('textbox', { name: 'variables JSON' })
  await waitFor(() => expect(variableField).toHaveValue(JSON.stringify(variables, null, 2)))
  expect(screen.getByRole('textbox', { name: 'inputs JSON' })).toHaveValue(JSON.stringify(inputs, null, 2))
  const output = screen.getByRole('textbox', { name: 'outputs JSON' })
  expect(output).toHaveValue('{}')
  const duplicate = String.raw`{"result":"other","r\u0065sult":"document"}`
  fireEvent.change(output, { target: { value: duplicate } })
  fireEvent.click(screen.getByRole('button', { name: '保存公开规则' }))
  expect(await screen.findByRole('alert')).toHaveTextContent('outputs JSON 键重复：result')
  expect(output).toHaveValue(duplicate)
  expect(fetcher.mock.calls.some(([, init]) => init?.method === 'POST')).toBe(false)
  fireEvent.change(output, { target: { value: JSON.stringify(outputs) } })
  fireEvent.click(screen.getByRole('button', { name: '保存公开规则' }))
  await waitFor(() => expect(onSaved).toHaveBeenCalledOnce())
  const save = fetcher.mock.calls.find(([, init]) => init?.method === 'POST')
  expect(JSON.parse(String(save?.[1]?.body))).toEqual({ variables, inputs, outputs, revision })
})

it('loads unavailable defaults and saves selected or cleared values', async () => {
  const revision = { file: 'map.json', original: '{}' }
  const bindings = { variables: [], inputs: {}, outputs: {} }
  const previous = { ...bindings, default_manager_task_id: 'task-retired', default_dock: 'test/retired' }
  const fetcher = vi.fn(async (request: RequestInfo | URL, init?: RequestInit) => {
    switch (String(request)) {
      case '/api/tasks': return Response.json({ tasks: [{ id: 'task-next', name: 'Coordinator', taskType: 'manager', harness: 'pi-durable',
        model: 'default', thinking: 'default', skill: null, prompt: '' }], options: { harnesses: ['pi-durable'], models: ['default'], thinking: {}, skills: [], suites: [] } })
      case '/api/docks': return Response.json({ docks: [{ id: 'test/available', path: 'C:/docks/available' }] })
      case '/api/scheduler/maps/map.json/inputs': return Response.json(init?.method === 'POST'
        ? { ...bindings, title: 'Map', description: '', nodes: {} } : { ...previous, revision })
      default: throw new Error(`Unexpected request ${request}`)
    }
  })
  vi.stubGlobal('fetch', fetcher)
  const onSaved = vi.fn()
  render(<MapRulesEditor file="map.json" onClose={vi.fn()} onSaved={onSaved} />)
  const manager = screen.getByRole('combobox', { name: '默认管理者 Task' })
  const dock = screen.getByRole('combobox', { name: '默认发起 Dock' })
  await waitFor(() => expect(manager).not.toBeDisabled())
  expect(manager).toHaveValue('task-retired')
  expect(dock).toHaveValue('test/retired')
  expect(screen.getByRole('option', { name: 'task-retired（不可用）' })).toBeDisabled()
  expect(screen.getByRole('option', { name: 'test/retired（不可用）' })).toBeDisabled()
  fireEvent.change(manager, { target: { value: 'task-next' } })
  fireEvent.change(dock, { target: { value: 'test/available' } })
  fireEvent.click(screen.getByRole('button', { name: '保存公开规则' }))
  await waitFor(() => expect(onSaved).toHaveBeenCalledOnce())
  fireEvent.change(dock, { target: { value: '' } })
  fireEvent.click(screen.getByRole('button', { name: '保存公开规则' }))
  await waitFor(() => expect(onSaved).toHaveBeenCalledTimes(2))
  expect(fetcher.mock.calls.filter(([, init]) => init?.method === 'POST').map(([, init]) => JSON.parse(String(init?.body)))).toEqual([
    { ...bindings, default_manager_task_id: 'task-next', default_dock: 'test/available', revision },
    { ...bindings, default_manager_task_id: 'task-next', revision },
  ])
})
