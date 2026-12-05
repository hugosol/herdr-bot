import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import type { ExecutionRunDetail } from '../../src/controllers/workflowController'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { RunDetails, selectedRunId } from '../../src/workflow/RunDetails'

const initialScroll = Object.getOwnPropertyDescriptor(window, 'scrollY')!
afterEach(() => {
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
  Object.defineProperty(window, 'scrollY', initialScroll)
  window.history.replaceState(null, '', '/')
})

function savedDetail(id: string, name?: string): ExecutionRunDetail {
  return { id, kind: 'execution', managed: false, readError: null, startupError: null, reports: [], pendingReports: {}, run: {
    id, name, map: 'alpha.json', createdAt: 2000, managerTaskId: 'manager', zone: 'zone', workspaceName: 'workspace', mapInput: { runInput: 'request', files: [] }, mapOutput: { files: [] }, status: 'completed', manager: null, nodes: {},
  } }
}

function renameRequests(patch: (id: string, name: string) => Promise<Response>) {
  const records: Record<string, ExecutionRunDetail> = { first: savedDetail('first'), second: savedDetail('second', 'Second name') }
  const fetcher = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input)
    if (init?.method === 'PATCH') {
      const id = url.split('/').at(-1)!
      const response = await patch(id, JSON.parse(String(init.body)).name)
      if (response.ok) records[id] = await response.clone().json()
      return response
    }
    if (url === '/api/workflow/runs') return new Response(JSON.stringify({ pollIntervalSeconds: 86400, runs: Object.values(records) }))
    if (url === '/api/workflow/runs/first/map' || url === '/api/workflow/runs/second/map') return new Response(JSON.stringify({ title: 'Map title', description: '', nodes: {} }))
    if (url.startsWith('/api/workflow/runs/')) return new Response(JSON.stringify(records[url.split('/').at(-1)!]))
    return new Response(JSON.stringify({ message: 'Catalog unavailable' }), { status: 500 })
  })
  vi.stubGlobal('fetch', fetcher)
  vi.spyOn(window, 'scrollTo').mockImplementation(() => {})
  return fetcher
}

describe('Run input preparation', () => {
  it.each([true, false, undefined])('shows saved readiness honestly: %s', async inputsReady => {
    const detail = savedDetail('prepared-run')
    detail.run!.inputsReady = inputsReady
    vi.spyOn(window, 'scrollTo').mockImplementation(() => {})
    vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL) => {
      const url = String(input)
      if (url === '/api/workflow/runs') return new Response(JSON.stringify({ pollIntervalSeconds: 86400, runs: [detail] }))
      if (url === '/api/workflow/runs/prepared-run') return new Response(JSON.stringify(detail))
      if (url === '/api/workflow/runs/prepared-run/map') return new Response(JSON.stringify({ title: 'Map title', description: '', nodes: {} }))
      return new Response(JSON.stringify({ message: 'Unavailable' }), { status: 500 })
    }))
    render(<RunDetails onDurableLaunched={vi.fn()} id="prepared-run" active />)
    const preparation = await screen.findByRole('region', { name: '输入准备状态' })
    expect(preparation).toHaveTextContent(inputsReady === true ? '管理者已确认输入就绪' : inputsReady === false ? '输入尚未确认就绪' : '此历史记录未保存输入准备状态')
  })
})

it('keeps saved-option editing available while the Run Map is malformed and refreshes the replacement', async () => {
  const base = '/api/workflow/runs/prepared-example'
  let launchOptions = { managerTaskId: '', zone: '', userInput: 'Saved original', fileInputs: [] }
  let map: object | null = null
  const preparation = () => ({ id: 'prepared-example', kind: 'prepared', managed: false, preparation: {
    id: 'prepared-example', mode: 'manual', map: 'source.json', createdAt: 2000, mapPath: 'C:/owned/prepared-example/map.json', launchOptions,
  } })
  vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input)
    if (url === '/api/workflow/runs') return Response.json({ pollIntervalSeconds: 86400, runs: [preparation()] })
    if (url === base) return Response.json(preparation())
    if (url === `${base}/map`) return map ? Response.json(map) : Response.json({ message: 'Invalid candidate JSON' }, { status: 500 })
    if (url === `${base}/launch-options` && init?.method === 'PUT') {
      launchOptions = JSON.parse(String(init.body))
      return Response.json(preparation())
    }
    if (url === `${base}/validate` && init?.method === 'POST') return Response.json({ workspaceName: 'owned' })
    if (url === '/api/tasks') return Response.json({ tasks: [], options: {} })
    if (url === '/api/zones') return Response.json({ zones: [] })
    throw new Error(`Unexpected request: ${url}`)
  }))
  render(<RunDetails onDurableLaunched={vi.fn()} id="prepared-example" active />)
  expect(await screen.findByText(/Invalid candidate JSON/)).toBeVisible()
  expect(screen.getByText('C:/owned/prepared-example/map.json')).toBeVisible()
  expect(screen.queryByText(/历史现场 \/ 未接管：/)).not.toBeInTheDocument()
  const input = screen.getByRole('textbox', { name: '本次要求' })
  expect(input).toHaveValue('Saved original')
  fireEvent.change(input, { target: { value: '  Unsaved requirement  ' } })
  expect(screen.getByRole('button', { name: '校验' })).toBeDisabled()
  map = { title: 'Replacement Map', description: 'New definition', nodes: {} }
  fireEvent.click(screen.getByRole('button', { name: '刷新 Run' }))
  expect(await screen.findByRole('heading', { name: 'Replacement Map' })).toBeVisible()
  expect(screen.queryByText(/Invalid candidate JSON/)).not.toBeInTheDocument()
  expect(input).toHaveValue('  Unsaved requirement  ')
  fireEvent.click(screen.getByRole('button', { name: '保存发起配置' }))
  await waitFor(() => expect(screen.getByRole('button', { name: '校验' })).toBeEnabled())
  expect(launchOptions.userInput).toBe('  Unsaved requirement  ')
  fireEvent.click(screen.getByRole('button', { name: '校验' }))
  expect(await screen.findByText(/校验通过/)).toHaveTextContent('owned')
})

describe('Run rename', () => {
  it('cancels without a write, rejects blank names and retains a failed draft before saving a trimmed duplicate name', async () => {
    const patch = vi.fn().mockResolvedValueOnce(new Response(JSON.stringify({ message: 'Disk unavailable' }), { status: 500 }))
      .mockImplementation(async (id: string, name: string) => new Response(JSON.stringify(savedDetail(id, name))))
    renameRequests(patch)
    const { rerender } = render(<RunDetails onDurableLaunched={vi.fn()} id="first" active />)
    await screen.findAllByRole('heading', { name: 'Map title' })
    fireEvent.click(screen.getByRole('button', { name: '重命名' }))
    expect(screen.getByRole('textbox', { name: 'name' })).toHaveValue('Map title')
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Discard me' } })
    fireEvent.click(screen.getByRole('button', { name: '取消' }))
    expect(patch).not.toHaveBeenCalled()
    fireEvent.click(screen.getByRole('button', { name: '重命名' }))
    fireEvent.change(screen.getByRole('textbox'), { target: { value: '   ' } })
    fireEvent.click(screen.getByRole('button', { name: '保存' }))
    expect(screen.getByText('名称不能为空。')).toHaveAttribute('role', 'alert')
    expect(patch).not.toHaveBeenCalled()
    fireEvent.change(screen.getByRole('textbox'), { target: { value: '  Second name  ' } })
    fireEvent.click(screen.getByRole('button', { name: '保存' }))
    expect(await screen.findByText('Disk unavailable')).toHaveAttribute('role', 'alert')
    expect(screen.getByRole('textbox')).toHaveValue('  Second name  ')
    fireEvent.click(screen.getByRole('button', { name: '保存' }))
    await screen.findByRole('heading', { name: 'Second name' })
    expect(patch).toHaveBeenLastCalledWith('first', 'Second name')
    rerender(<RunDetails onDurableLaunched={vi.fn()} id={null} active />)
    await screen.findByRole('link', { name: /Second name.*first/ })
    expect(screen.queryByRole('textbox')).not.toBeInTheDocument()
  })

  it('ignores a late rename result after the selected Run changes', async () => {
    let resolve!: (response: Response) => void
    const patch = vi.fn(() => new Promise<Response>(done => { resolve = done }))
    renameRequests(patch)
    const { rerender } = render(<RunDetails onDurableLaunched={vi.fn()} id="first" active />)
    await screen.findByRole('button', { name: '重命名' })
    fireEvent.click(screen.getByRole('button', { name: '重命名' }))
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Late first name' } })
    fireEvent.click(screen.getByRole('button', { name: '保存' }))
    await waitFor(() => expect(patch).toHaveBeenCalledOnce())
    rerender(<RunDetails onDurableLaunched={vi.fn()} id="second" active />)
    await screen.findByRole('heading', { name: 'Second name' })
    fireEvent.click(screen.getByRole('button', { name: '重命名' }))
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Second draft' } })
    await act(async () => { resolve(new Response(JSON.stringify(savedDetail('first', 'Late first name')))) })
    expect(screen.getByRole('heading', { name: 'Second name' })).toHaveTextContent('Second name')
    expect(screen.getByRole('textbox')).toHaveValue('Second draft')
  })
})

describe('Run detail navigation', () => {
  it('clears selection on the explicit list route without losing filters or the prior list scroll', async () => {
    // Only HTTP and viewport APIs are substituted: the real refresh hook and
    // mounted RunList handle the route changes, not a navigation test double.
    vi.stubGlobal('fetch', vi.fn(async (input: RequestInfo | URL) => {
      const url = String(input)
      if (url === '/api/workflow/runs') return new Response(JSON.stringify({
        pollIntervalSeconds: 86400,
        runs: [
          { id: 'alpha-run', kind: 'execution', managed: true, readError: null, run: { map: 'alpha.json', status: 'running', createdAt: 2000, nodes: {} } },
          { id: 'beta-run', kind: 'execution', managed: false, readError: 'broken saved record', run: null },
        ],
      }))
      if (url === '/api/workflow/runs/beta-run') return new Response(JSON.stringify({
        id: 'beta-run', kind: 'execution', managed: false, run: null, readError: 'broken saved record', startupError: null, reports: [], pendingReports: {},
      }))
      throw new Error(`Unexpected request: ${url}`)
    }))
    const scrollTo = vi.spyOn(window, 'scrollTo').mockImplementation(() => {})
    window.history.replaceState(null, '', '/#workflow')
    expect(selectedRunId()).toBeNull()
    const { rerender } = render(<RunDetails onDurableLaunched={vi.fn()} id={selectedRunId()} active />)
    await screen.findByRole('link', { name: /beta-run/ })
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'beta' } })
    Object.defineProperty(window, 'scrollY', { configurable: true, value: 480 })
    fireEvent.scroll(window)
    const link = screen.getByRole('link', { name: /beta-run/ })
    fireEvent.click(link)
    window.history.replaceState(null, '', '/#workflow/beta-run')
    expect(selectedRunId()).toBe('beta-run')
    rerender(<RunDetails onDurableLaunched={vi.fn()} id={selectedRunId()} active />)
    await screen.findByRole('link', { name: '返回全部 Run' })
    expect(await screen.findByRole('alert')).toHaveTextContent('broken saved record')
    expect(screen.queryByRole('searchbox')).not.toBeInTheDocument()
    expect(screen.queryByRole('table')).not.toBeInTheDocument()
    Object.defineProperty(window, 'scrollY', { configurable: true, value: 0 })
    window.history.replaceState(null, '', '/#workflow')
    rerender(<RunDetails onDurableLaunched={vi.fn()} id={selectedRunId()} active />)
    expect(screen.getByRole('searchbox')).toHaveValue('beta')
    expect(screen.getByRole('link', { name: /beta-run/ })).toBeVisible()
    expect(screen.queryByRole('link', { name: /alpha-run/ })).not.toBeInTheDocument()
    expect(scrollTo).toHaveBeenLastCalledWith(0, 480)
  })
})
