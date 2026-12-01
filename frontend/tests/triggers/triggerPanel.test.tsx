import { act, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { TriggerPanel } from '../../src/triggers/TriggerPanel'

const json = (value: unknown, status = 200) => new Response(JSON.stringify(value), { status })
const item = (index: number, definition: unknown, error: string | null = null) => ({ index, definition, error })
const bot = (id: string, name: string, binding: object) => ({ id, name, when: '', description: '', input_rule: '', output_rule: '', ...binding })
const task = (id: string, name: string, taskType: 'normal' | 'manager' | 'chief') => ({
  id, name, taskType, chatName: '{task.name}', agent: 'omp', model: 'default', thinking: '', skill: null, prompt: 'TASK FIXED PROMPT',
})
const call = (bot_id: string, extra: object = {}) => ({ type: 'call_bot', bot_id, zone_id: 'work', input: '', file_inputs: [], ...extra })
const startup = { type: 'startup' }
const definition = (id: string, action: unknown, extra: object = {}) => ({ id, enabled: true, condition: startup, action, fallbacks: [], ...extra })

function mockReads(triggers: () => Response | Promise<Response>, overrides: Record<string, () => Response> = {}) {
  const routes: Record<string, () => Response | Promise<Response>> = {
    '/api/triggers': triggers,
    '/api/scheduler/bots': () => json({ bots: [bot('daily', 'Daily Bot', { task_id: 'write' }), bot('chief', 'Chief Bot', { task_id: 'chief-task' }), bot('plan', 'Plan Bot', { map_file: 'plan.json' }), bot('audit', 'Audit Bot', { script: 'tools/audit.ts' }), bot('lost-task', 'Former Task Bot', { task_id: 'deleted-task' }), bot('lost-map', 'Former Map Bot', { map_file: 'deleted.json' })] }),
    '/api/tasks': () => json({ tasks: [task('write', 'Write report', 'normal'), task('chief-task', 'Coordinate work', 'chief'), task('manager', 'Lead review', 'manager')], options: { agents: ['omp'], models: ['default'], thinking: {}, skills: [] } }),
    '/api/scheduler/maps': () => json({ files: ['plan.json'], titles: { 'plan.json': 'Submission flow' } }),
    ...overrides,
  }
  vi.stubGlobal('fetch', vi.fn(async (url: string, init?: RequestInit) => {
    if (!routes[url] || (init?.method && init.method !== 'GET')) throw new Error(`Unexpected request: ${init?.method ?? 'GET'} ${url}`)
    return routes[url]()
  }))
}

afterEach(() => vi.unstubAllGlobals())

const row = (id: string) => screen.getByRole('button', { name: id })

describe('Trigger panel', () => {
  it('shows configured states, condition summaries, Bot names, target kinds, and message destinations', async () => {
    mockReads(() => json({ items: [
      item(0, definition('startup-report', call('daily'))),
      item(1, definition('weekly-review', call('plan'), { enabled: false, condition: { type: 'cron', expression: '15 6 * * MON', time_zone: 'America/New_York' } })),
      item(2, definition('audit-script', call('audit'), { condition: { type: 'once', at: '2099-10-04T09:30:00+08:00' } })),
      item(3, definition('post-chat', { type: 'send_message', target: { type: 'chat', chat_id: 'chat-123' }, input: 'ping' })),
      item(4, definition('post-chief', { type: 'send_message', target: { type: 'current_chief' }, input: 'hi' })),
      item(5, definition('unknown-bot', call('deleted-bot'))),
      item(6, definition('unknown-task', call('lost-task'))),
      item(7, definition('unknown-map', call('lost-map'))),
      item(8, definition('invalid-cron', call('daily'), { condition: { type: 'cron', expression: false, time_zone: 'UTC' } }), 'invalid-condition-fields'),
      item(9, null, 'invalid-trigger-fields'),
      item(10, definition('launch-chief', call('chief'))),
    ] }))
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    expect(screen.getByText('当前为只读页面。直接修改配置文件后，需要重启服务才能生效。')).toBeVisible()
    await screen.findByRole('button', { name: 'startup-report', description: /Task：Write report/ })
    expect(row('startup-report')).toHaveTextContent(/已启用.*Bot：Daily Bot.*Task：Write report.*后端启动/)
    expect(row('weekly-review')).toHaveTextContent(/已停用.*Bot：Plan Bot.*Map：Submission flow.*15 6 \* \* MON.*America\/New_York/)
    expect(row('audit-script')).toHaveTextContent(/Bot：Audit Bot.*Script：tools\/audit.ts.*2099-10-04T09:30:00\+08:00/)
    expect(row('post-chat')).toHaveTextContent('Chat：chat-123')
    expect(row('post-chief')).toHaveTextContent('当前 chief')
    expect(row('launch-chief')).toHaveTextContent('Bot：Chief Bot')
    expect(row('launch-chief')).toHaveTextContent('Task：Coordinate work')
    expect(row('launch-chief')).not.toHaveTextContent('不可用')
    expect(row('unknown-bot')).toHaveTextContent('Bot：deleted-bot（不可用）')
    expect(row('unknown-task')).toHaveTextContent('Task：deleted-task（不可用）')
    expect(row('unknown-map')).toHaveTextContent('Map：deleted.json（不可用）')
    expect(row('invalid-cron')).toHaveTextContent(/无效.*Bot：Daily Bot/)
    await user.click(row('post-chat'))
    const message = screen.getByRole('region', { name: '主动作' })
    expect(message).toHaveTextContent('Chat：chat-123')
    expect(within(message).getByLabelText('消息正文').textContent).toBe('ping')
    expect(within(message).queryByText('Zone')).not.toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: /返回 Trigger 列表/ }))
    await user.click(row('invalid-cron'))
    let detail = screen.getByRole('region', { name: 'invalid-cron' })
    expect(within(detail).getByRole('alert')).toHaveTextContent('invalid-condition-fields')
    expect(within(detail).getByLabelText('原始定义').textContent).toContain('"expression": false')
    await user.click(within(detail).getByRole('button', { name: /返回 Trigger 列表/ }))
    expect(row('invalid-cron')).toHaveFocus()
    await user.click(row('配置项 10'))
    detail = screen.getByRole('region', { name: '配置项 10' })
    expect(within(detail).getByLabelText('原始定义').textContent).toBe('null')
  })

  it('shows the configured condition, materials, manager, and each fallback in source order without merging Task prompts', async () => {
    mockReads(() => json({ items: [item(0, definition('full-review', call('plan', {
      manager_task_id: 'manager', zone_id: 'review-zone', input: '  review\r\n\tquestion  ',
      file_inputs: [{ id: 'brief', zone_id: 'source-zone', path: 'docs/brief.md' }, { id: 'chart', zone_id: 'plot-zone', path: 'daily/chart.csv' }],
    }), {
      condition: { type: 'cron', expression: '5 8 1 * *', time_zone: 'Asia/Shanghai' },
      fallbacks: [
        { on: { domain: 'map', error: 'AgentStartRejected' }, action: call('daily', { input: '  fallback one\n', zone_id: 'backup-zone', file_inputs: [{ id: 'note', zone_id: 'backup-zone', path: 'backup.txt' }] }) },
        { on: { domain: 'chat', error: 'ChiefAbsent' }, action: { type: 'send_message', target: { type: 'current_chief' }, input: '\tsecond choice ' } },
      ],
    }))] }))
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await screen.findByText('Map：Submission flow')
    await user.click(row('full-review'))
    const detail = screen.getByRole('region', { name: 'full-review' })
    expect(within(detail).getByRole('heading', { name: 'full-review' })).toHaveFocus()
    const condition = within(detail).getByRole('region', { name: '触发条件' })
    expect(condition).toHaveTextContent('5 8 1 * *')
    expect(condition).toHaveTextContent('Asia/Shanghai')
    const primary = within(detail).getByRole('region', { name: '主动作' })
    expect(primary).toHaveTextContent('Lead review')
    expect(primary).toHaveTextContent('review-zone')
    expect(within(primary).getByLabelText('初始输入').textContent).toBe('  review\r\n\tquestion  ')
    expect(within(primary).getByRole('list', { name: '文件输入' })).toHaveTextContent(/brief.*source-zone.*docs\/brief.md.*chart.*plot-zone.*daily\/chart.csv/)
    const fallbacks = within(within(detail).getByRole('list', { name: '有序降级' })).getAllByRole('listitem').filter(entry => entry.parentElement?.tagName === 'OL')
    expect(fallbacks.map(entry => within(entry).getByRole('heading').textContent)).toEqual(['map / AgentStartRejected', 'chat / ChiefAbsent'])
    expect(fallbacks[0]).toHaveTextContent(/Bot：Daily Bot.*Task：Write report.*backup-zone.*backup.txt/)
    expect(within(fallbacks[0]).getByLabelText('初始输入').textContent).toBe('  fallback one\n')
    expect(fallbacks[1]).toHaveTextContent('当前 chief')
    expect(within(fallbacks[1]).getByLabelText('消息正文').textContent).toBe('\tsecond choice ')
    expect(detail).not.toHaveTextContent('TASK FIXED PROMPT')
  })

  it('distinguishes loading from an empty configuration file', async () => {
    let finish!: (response: Response) => void
    mockReads(() => new Promise<Response>(resolve => { finish = resolve }))
    render(<TriggerPanel active />)
    expect(screen.getByRole('status')).toHaveTextContent('正在读取 Trigger 配置')
    expect(screen.queryByText('没有配置 Trigger。')).not.toBeInTheDocument()
    await act(async () => finish(json({ items: [] })))
    expect(screen.getByText('没有配置 Trigger。')).toBeVisible()
  })

  it.each([
    ['HTTP error', () => json({ code: 'invalid', message: 'Trigger 配置必须是数组。' }, 422), 'Trigger 配置必须是数组。'],
    ['malformed response', () => json({ items: [{ index: 0, error: null }] }), 'Trigger 配置响应无效。'],
    ['non-JSON HTTP error', () => new Response('offline', { status: 503 }), 'Trigger 配置读取失败：HTTP 503'],
    ['network error', () => Promise.reject(new TypeError('offline')), '无法读取 Trigger 配置。'],
  ] as const)('shows %s instead of an empty list', async (_, response, message) => {
    mockReads(response)
    render(<TriggerPanel active />)
    expect(await screen.findByRole('alert')).toHaveTextContent(message)
    expect(screen.queryByText('没有配置 Trigger。')).not.toBeInTheDocument()
  })

  it('keeps Trigger definitions available when independent catalog reads fail', async () => {
    mockReads(() => json({ items: [item(0, definition('still-readable', call('daily', { input: 'copy this' })), 'configured diagnostic'), item(1, definition('map-readable', call('plan')))] }), {
      '/api/tasks': () => json({ code: 'task-read', message: '读取 Task 失败。' }, 500),
    })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    expect(await screen.findByRole('alert')).toHaveTextContent('读取 Task 失败。')
    expect(row('still-readable')).toHaveTextContent('Task：write（不可用）')
    expect(row('map-readable')).toHaveTextContent('Map：Submission flow')
    await user.click(row('still-readable'))
    expect(screen.getByLabelText('初始输入').textContent).toBe('copy this')
    expect(screen.getByLabelText('原始定义').textContent).toContain('"bot_id": "daily"')
  })

  it('shows the configured Bot ID and preserves raw details when the Bot catalog is unreadable', async () => {
    mockReads(() => json({ items: [item(0, definition('no-catalog', call('daily')), 'configured diagnostic')] }), {
      '/api/scheduler/bots': () => json({ message: '读取 Bot 失败。' }, 500),
    })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    expect(await screen.findByRole('alert')).toHaveTextContent('读取 Bot 失败。')
    expect(row('no-catalog')).toHaveTextContent('Bot：daily（不可用）')
    await user.click(row('no-catalog'))
    expect(screen.getByLabelText('原始定义').textContent).toContain('"bot_id": "daily"')
  })
})
