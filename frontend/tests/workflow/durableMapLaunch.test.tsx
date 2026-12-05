import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { RunLaunchForm } from '../../src/workflow/launch/RunLaunchForm'
import { PreparedRunView } from '../../src/workflow/PreparedRunView'
import type { Preparation } from '../../src/controllers/workflowController'

const input = { managerTaskId: 'durable-manager', zone: 'owned-zone', userInput: 'Keep this original input' }
const chat = { chatId: 'map-chat', runId: 'map-process', conversationId: 7, name: 'Durable manager', model: 'fixture/model', thinking: 'off', status: 'ready' }
const tasks = [{ id: 'durable-manager', name: 'Durable manager', taskType: 'manager', agent: 'pi-durable', chatName: '{task.name}', model: 'fixture', thinking: 'off', skill: null, prompt: '' }]
afterEach(() => vi.unstubAllGlobals())

it.each([false, true])('opens the visible durable manager after approved launch, prepared=%s', async prepared => {
  const user = userEvent.setup()
  const calls: { url: string; body: unknown }[] = []
  const previewURL = prepared ? '/api/workflow/runs/prepared-map/launch-preview' : '/api/scheduler/maps/owned.json/launch-preview'
  vi.stubGlobal('fetch', vi.fn(async (request: RequestInfo | URL, init?: RequestInit) => {
    const url = String(request)
    if (url === '/api/tasks') return Response.json({ tasks, options: { agents: ['pi-durable'], models: ['fixture'], thinking: { 'pi-durable': { fixture: ['off'] } }, skills: [] } })
    if (url === '/api/zones') return Response.json({ zones: [{ id: 'owned-zone', path: 'C:/owned/zone' }] })
    calls.push({ url, body: init?.body ? JSON.parse(String(init.body)) : null })
    if (url === previewURL) return Response.json({ previewId: 'owned-preview', title: '确认独立 Map', message: input.userInput, expiresAt: Date.now() + 60_000 })
    if (url === '/api/workflow/launches/owned-preview/commit') return Response.json({ kind: 'durable', chat })
    throw new Error(`Unexpected request ${url}`)
  }))
  const onDurableLaunched = vi.fn()
  if (prepared) {
    const preparation: Preparation = { id: 'prepared-map', map: 'owned.json', createdAt: 1, mapPath: 'C:/owned/map.json', mode: 'manual', origin: { kind: 'scheduler' }, launchOptions: input }
    render(<PreparedRunView preparation={preparation} map={null} active refreshRevision={0} onSaved={vi.fn()} onDurableLaunched={onDurableLaunched} />)
  } else {
    render(<RunLaunchForm file="owned.json" active onClose={vi.fn()} onNode={vi.fn()} onBot={vi.fn()} onTask={vi.fn()} onZones={vi.fn()} onDurableLaunched={onDurableLaunched} />)
    await waitFor(() => expect(screen.getByRole('combobox', { name: '管理者 Task' })).toBeEnabled())
    await user.selectOptions(screen.getByRole('combobox', { name: '管理者 Task' }), input.managerTaskId)
    await user.selectOptions(screen.getByRole('combobox', { name: '管理者 zone' }), input.zone)
    await user.type(screen.getByRole('textbox', { name: '本次要求' }), input.userInput)
  }
  await user.click(screen.getByRole('button', { name: prepared ? '正式启动' : '发起流程' }))
  expect(await screen.findByRole('dialog')).toHaveTextContent(input.userInput)
  expect(onDurableLaunched).not.toHaveBeenCalled()
  expect(calls).toEqual([{ url: previewURL, body: prepared ? null : input }])
  await user.click(screen.getByRole('button', { name: '批准本次操作' }))
  await waitFor(() => expect(onDurableLaunched).toHaveBeenCalledWith(chat))
  expect(calls).toEqual([{ url: previewURL, body: prepared ? null : input }, { url: '/api/workflow/launches/owned-preview/commit', body: { approved: true } }])
})
