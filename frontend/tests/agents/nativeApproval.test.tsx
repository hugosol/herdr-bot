/// <reference lib="es2024.promise" />
import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { NativeConfirmationQueue } from '../../src/agents/NativeConfirmationQueue'
import type { ConsoleAgent, ConsoleDelegation } from '../../src/controllers/agentController'

const chief: ConsoleAgent = { agentId: 'chief', runId: 'run', conversationId: 1, name: 'Chief', status: 'ready', model: 'local', thinking: 'off' }
const original: Extract<ConsoleDelegation, { kind: 'map' }> = {
  kind: 'map', botId: 'review', botName: '方案评审', userInput: '对照文档核实方案。',
  dockId: 'work', cwd: 'C:\\work', dockSource: 'chief', mapName: '方案流程', mapFile: 'review.json',
  managerSource: 'default', managerTaskId: 'manager', managerTaskName: '评审管理者',
  materials: [{ id: 'source', dockId: 'docs', path: 'input/brief.md' }],
  files: [{ id: 'source', dockId: 'docs', path: 'C:\\docs\\input\\brief.md' }],
  outputRule: [{ id: 'report' }],
  inputs: [
    { id: 'source', mode: 'file', required: true },
    { id: 'language', mode: 'text', required: false, default: { text: '中文' } },
    { id: 'notes', mode: 'text', required: false, default: { text: '初始建议' } },
    { id: 'request', mode: 'text', required: true },
  ],
  parameters: { notes: '' },
}

function openReview() {
  const user = userEvent.setup()
  const decisions: { approved: boolean; feedback?: string; selection?: object }[] = []
  const rules = { variables: original.inputs.map(({ id, default: value }) => ({ id, default: value })),
    inputs: Object.fromEntries(original.inputs.map(({ id, mode, required }) => [id, { variable: id, mode, required }])) }
  const map = { title: original.mapName, description: '', nodes: {}, ...rules }
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    if (url === '/api/tasks') return Response.json({
      tasks: [{ id: 'manager', name: '评审管理者', taskType: 'manager', harness: 'pi-durable', model: 'local', thinking: 'off', skill: null, prompt: '' }],
      options: { harnesses: ['pi-durable'], models: ['local'], thinking: { 'pi-durable': { local: ['off'] } }, skills: [], suites: [] },
    })
    if (url === '/api/docks') return Response.json({ docks: [{ id: 'work', path: 'C:\\work' }, { id: 'docs', path: 'C:\\docs' }] })
    if (url === '/api/scheduler/maps/review.json') return Response.json(map)
    if (url === '/api/scheduler/maps/review.json/inputs') return Response.json({ ...rules, revision: { file: original.mapFile, original: JSON.stringify(map) } })
    if (url.endsWith('/commit')) {
      const body = JSON.parse(String(init?.body))
      decisions.push(body)
      return Response.json({ kind: 'delegation', requestId: url.split('/').at(-2), approved: body.approved, confirmationId: body.confirmationId })
    }
    throw new Error(`Unexpected request ${url}`)
  })
  render(<NativeConfirmationQueue agent={chief} active confirmations={[{ confirmationId: 'review-id', title: '确认委派',
    message: '原始操作内容', delegation: original, expiresAt: null, replaySafe: true }]} />)
  return { user, decisions }
}

afterEach(() => {
  vi.unstubAllGlobals()
  localStorage.removeItem('console:approval-intents:chief')
})

it('approves the original file, omitted default and explicit empty text without requiring manager-preparable inputs', async () => {
  const { user, decisions } = openReview()
  expect(await screen.findByRole('textbox', { name: /文本输入 language/ })).toHaveValue('中文')
  expect(screen.getByRole('textbox', { name: /文本输入 notes/ })).toHaveValue('')
  expect(screen.getByRole('textbox', { name: /文件输入 source/ })).toHaveValue(original.files[0].path)
  await user.click(screen.getByText('查看原始委派'))
  const details = within(screen.getByText('查看原始委派').closest('details')!)
  expect(details.getByText('report')).toBeVisible()
  expect(details.getByText('对照文档核实方案。')).toBeVisible()
  expect(screen.queryByRole('button', { name: '派发并自动完成' })).not.toBeInTheDocument()
  await user.click(screen.getByRole('button', { name: '确认发起' }))
  expect(await screen.findByText('批准已提交，不代表业务已完成。')).toBeVisible()
  expect(decisions[0].selection).not.toHaveProperty('autoComplete')
  expect(decisions[0].selection).toMatchObject({ kind: 'map', fileInputs: [{ id: 'source', path: original.files[0].path }] })
  expect(decisions[0].selection).toHaveProperty('parameters', { notes: '' })
})

it('locks both Task actions, checks a lost automatic decision once and keeps Enter manual on the next review', async () => {
  const user = userEvent.setup()
  const task = { id: 'audit', name: '审查', taskType: 'normal', harness: 'pi', model: 'default', thinking: 'default', skill: null, prompt: '' }
  const delegation = {
    kind: 'task' as const, taskId: task.id, taskName: task.name, botId: 'worker', botName: '审查员',
    dockId: 'work', dockSource: 'chief' as const, cwd: 'C:/work', userInput: '检查变更',
    materials: [], files: [], outputRule: [{ id: 'summary' }],
  }
  const confirmations = ['first', 'second'].map(confirmationId => ({
    confirmationId, title: '委派审查', message: '检查变更', delegation, expiresAt: null, replaySafe: true as const,
  }))
  const commits: { url: string; selection: object }[] = []
  const queries: string[] = []
  const first = Promise.withResolvers<Response>()
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    if (url === '/api/tasks') return Response.json({ tasks: [task], options: {
      harnesses: ['pi'], models: ['default'], thinking: { pi: { default: [] } }, skills: [], suites: [],
    } })
    if (url === '/api/docks') return Response.json({ docks: [{ id: 'work', path: 'C:/work' }] })
    const { pathname, searchParams } = new URL(url, window.location.href)
    if (init?.method === 'POST') {
      const { selection, confirmationId } = JSON.parse(String(init.body))
      commits.push({ url, selection })
      if (confirmationId === 'first') return first.promise
      return Response.json({ kind: 'delegation', requestId: pathname.split('/').at(-2), confirmationId, approved: true })
    }
    queries.push(pathname)
    return Response.json({ kind: 'delegation', requestId: pathname.split('/').at(-1), confirmationId: searchParams.get('confirmationId'), approved: true })
  })
  const { rerender } = render(<NativeConfirmationQueue agent={chief} active confirmations={[confirmations[0]]} />)
  const automatic = screen.getByRole('button', { name: '派发并自动完成' })
  const manual = screen.getByRole('button', { name: '确认发起' })
  expect(automatic).toHaveAccessibleDescription(/自动批准成果.*全部在线受管实例/)
  const output = await screen.findByLabelText('交付名称 1')
  await user.clear(output)
  expect(manual).toBeDisabled()
  expect(automatic).toBeDisabled()
  await user.type(output, 'review')
  await user.dblClick(automatic)
  expect(manual).toBeDisabled()
  expect(automatic).toBeDisabled()
  expect(commits).toHaveLength(1)
  expect(commits[0].selection).toMatchObject({ kind: 'task', outputRule: [{ id: 'review' }], autoComplete: true })
  first.reject(new Error('Lost response'))
  await user.click(await screen.findByRole('button', { name: '核实委派结果' }))
  expect(queries).toEqual([commits[0].url.replace(/\/commit$/, '')])
  await screen.findByText('批准已提交，不代表业务已完成。')
  rerender(<NativeConfirmationQueue agent={chief} active confirmations={[confirmations[1]]} />)
  await vi.waitFor(() => expect(screen.getByRole('button', { name: '确认发起' })).toBeEnabled())
  const next = screen.getByLabelText('交付名称 1')
  expect(next).toHaveValue('summary')
  await user.type(next, '{Enter}')
  expect(commits).toHaveLength(2)
  expect(commits[1].selection).toMatchObject({ kind: 'task', outputRule: [{ id: 'summary' }] })
  expect(commits[1].selection).not.toHaveProperty('autoComplete')
})

it('returns from refusal without losing edits, then sends feedback only in the refusal', async () => {
  const { user, decisions } = openReview()
  const request = await screen.findByRole('textbox', { name: /文本输入 request/ })
  await user.type(request, '待核对')
  await user.click(screen.getByRole('button', { name: '拒绝委派' }))
  await user.click(screen.getByRole('button', { name: '返回' }))
  expect(request).toHaveValue('待核对')
  expect(decisions).toEqual([])
  await user.click(screen.getByRole('button', { name: '拒绝委派' }))
  await user.type(screen.getByRole('textbox', { name: /拒绝原因/ }), '补充依据')
  await user.click(screen.getByRole('button', { name: '确认拒绝' }))
  expect(await screen.findByText('已拒绝本次操作。')).toBeVisible()
  expect(decisions).toEqual([{ agentId: 'chief', runId: 'run', confirmationId: 'review-id', approved: false, feedback: '补充依据' }])
})
