import { act, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { TriggerPanel } from '../../src/triggers/TriggerPanel'

const json = (value: unknown, status = 200) => new Response(JSON.stringify(value), { status })
const item = (index: number, definition: unknown, error: string | null = null) => ({ index, definition, error })
const bot = (id: string, name: string, binding: object) => ({ id, name, visible: true, when: '', description: '', input_rule: '', output_rule: '', ...binding })
const task = (id: string, name: string, taskType: 'normal' | 'manager' | 'chief') => ({
  id, name, taskType, harness: taskType === 'normal' ? 'omp' : 'pi-durable', model: 'default', thinking: '', skill: null, prompt: 'TASK FIXED PROMPT',
})
const call = (bot_id: string, extra: object = {}) => ({ type: 'call_bot', bot_id, dock_id: 'work', input: '', file_inputs: [], ...extra })
const startup = { type: 'startup' }
const definition = (id: string, action: unknown, extra: object = {}) => ({ id, enabled: true, condition: startup, action, fallbacks: [], ...extra })

function mockReads(triggers: () => Response | Promise<Response>, overrides: Record<string, () => Response> = {}, writes: Record<string, (body: unknown) => Response | Promise<Response>> = {}) {
  const routes: Record<string, () => Response | Promise<Response>> = {
    '/api/triggers': triggers,
    '/api/scheduler/bots': () => json({ bots: [bot('daily', 'Daily Bot', { task_id: 'write', visible: false }), bot('other', 'Other Task Bot', { task_id: 'other-task' }), bot('chief', 'Chief Bot', { task_id: 'chief-task' }), bot('plan', 'Plan Bot', { map_file: 'plan.json' }), bot('audit', 'Audit Bot', { script: 'tools/audit.ts' }), bot('lost-task', 'Former Task Bot', { task_id: 'deleted-task' }), bot('lost-map', 'Former Map Bot', { map_file: 'deleted.json' }), bot('unbound', 'Unbound Bot', {}), bot('ambiguous', 'Ambiguous Bot', { task_id: 'write', script: 'tools/audit.ts' })] }),
    '/api/tasks': () => json({ tasks: [{ ...task('write', 'Write report', 'normal'), defaultDock: 'work' }, { ...task('other-task', 'Other task', 'normal'), prompt: 'OTHER TASK DEFAULT' }, task('chief-task', 'Coordinate work', 'chief'), task('manager', 'Lead review', 'manager')], options: { harnesses: ['omp', 'pi-durable'], models: ['default'], thinking: { omp: { default: [] }, 'pi-durable': { default: [] } }, skills: [], suites: [] } }),
    '/api/scheduler/maps': () => json({ files: ['plan.json'], titles: { 'plan.json': 'Submission flow' } }),
    '/api/scheduler/maps/plan.json': () => json({ title: 'Submission flow', description: '', nodes: {}, variables: [{ id: 'document' }], inputs: { brief: { variable: 'document', mode: 'file', required: true } } }),
    '/api/docks': () => json({ docks: [{ id: 'work', path: 'C:/work' }, { id: 'materials', path: 'C:/materials' }] }),
    ...overrides,
  }
  vi.stubGlobal('fetch', vi.fn(async (url: string, init?: RequestInit) => {
    if (init?.method === 'POST' && writes[url]) return writes[url](JSON.parse(String(init.body)))
    if (routes[url] && (!init?.method || init.method === 'GET')) return routes[url]()
    throw new Error(`Unexpected request: ${init?.method ?? 'GET'} ${url}`)
  }))
}

afterEach(() => vi.unstubAllGlobals())

const row = (id: string) => screen.getByRole('button', { name: id })

describe('Trigger panel', () => {
  // P38 S1: the fallback's input receipt proves only invocation. Showing
  // just the final status would also erase the first harness's refusal.
  it('AH21 Trigger 逐次保留未启动与已发起原生调用，不宣称业务完成', async () => {
    const user = userEvent.setup()
    mockReads(() => json({ revision: 'one', items: [{ ...item(0, definition('daily-launch', call('daily'))), latestAgentLaunches: [
      { launchId: 'one', name: 'Primary', taskId: 'write', dock: 'C:/work', stage: 'failed', harnessStartOutcome: 'not_started',
        inputSubmitted: false, inputOutcome: 'not-submitted', failure: { stage: 'start', code: 'herdr-command-failed', message: '终端忙' } },
      { launchId: 'two', name: 'Backup', taskId: 'other-task', dock: 'C:/work', stage: 'succeeded', harnessStartOutcome: 'started',
        agentId: 'admitted', inputSubmitted: true },
    ] }] }))
    render(<TriggerPanel active />)
    await user.click(await screen.findByRole('button', { name: 'daily-launch' }))
    const results = screen.getByRole('region', { name: '最近一次触发的 Agent 发起结果' })
    expect(results).toHaveTextContent(/Primary.*harness 未启动.*初始指示未提交.*终端忙.*Backup.*harness 已启动.*Agent 已接入.*已发起原生调用/)
    expect(results).not.toHaveTextContent(/业务已完成|模型已处理/)
  })
  it('discards new drafts on cancel or back without writing and restores the creation entry', async () => {
    const saves = vi.fn(() => json({ revision: 'saved', items: [] }))
    mockReads(() => json({ revision: 'empty', items: [] }), {}, { '/api/triggers/save': saves })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await screen.findByText('没有配置 Trigger。')
    const create = screen.getByRole('button', { name: '新增 Trigger' })
    for (const exit of ['取消编辑', '← 返回 Trigger 列表']) {
      await user.click(create)
      expect(screen.getByRole('heading', { level: 2 })).toHaveTextContent(/^trigger-[0-9-]+$/)
      expect(screen.getByLabelText('启用规则')).not.toBeChecked()
      expect(screen.getByLabelText('条件类型')).toHaveValue('startup')
      expect(screen.getByLabelText('动作类型')).toHaveValue('call_bot')
      expect(screen.getByRole('button', { name: '保存规则' })).toBeDisabled()
      expect(screen.queryByText('没有配置 Trigger。')).not.toBeInTheDocument()
      await user.selectOptions(screen.getByLabelText('动作类型'), 'send_message')
      await user.type(screen.getByLabelText('消息正文'), 'discard this')
      await user.click(screen.getByRole('button', { name: exit }))
      expect(screen.getByText('没有配置 Trigger。')).toBeVisible()
      expect(create).toHaveFocus()
    }
    expect(saves).not.toHaveBeenCalled()
  })

  it('can choose a Bot when creating the first rule in an empty file', async () => {
    mockReads(() => json({ revision: 'empty', items: [] }))
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await screen.findByText('没有配置 Trigger。')
    await user.click(screen.getByRole('button', { name: '新增 Trigger' }))
    const launch = screen.getByRole('button', { name: '编辑发起配置' })
    await waitFor(() => expect(launch).toBeEnabled())
    await user.click(launch)
    const dialog = within(await screen.findByRole('dialog', { name: '发起配置' }))
    await user.selectOptions(dialog.getByLabelText('发起类型'), 'task')
    await user.selectOptions(dialog.getByLabelText('Bot'), 'daily')
    expect(dialog.getByLabelText('Task prompt')).toHaveValue('TASK FIXED PROMPT')
  })

  it('creates a Bot snapshot through the shared dialog then edits the saved rule instead of appending again', async () => {
    const existing = definition('existing', { type: 'send_message', target: { type: 'current_chief' }, input: 'keep' })
    const saves: { revision: string; index?: number; definition: typeof existing }[] = []
    mockReads(() => json({ revision: 'original', items: [item(0, existing)] }), {}, {
      '/api/triggers/validate-action': () => json({ valid: true }),
      '/api/triggers/save': body => {
        const saved = body as typeof saves[number]
        saves.push(saved)
        if (saves.length === 1) return json({ message: '条件无效' }, 400)
        return json({ revision: 'saved', items: [item(0, existing), item(1, saved.definition)] })
      },
    })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await screen.findByRole('button', { name: 'existing' })
    await user.click(screen.getByRole('button', { name: '新增 Trigger' }))
    const id = screen.getByRole('heading', { level: 2 }).textContent!
    await user.click(screen.getByRole('button', { name: '编辑发起配置' }))
    let dialog = within(await screen.findByRole('dialog', { name: '发起配置' }))
    expect(dialog.getByLabelText('Bot')).toHaveValue('')
    expect(dialog.getByRole('button', { name: '确认发起配置' })).toBeDisabled()
    await user.click(dialog.getByRole('button', { name: '取消' }))
    expect(screen.getByRole('button', { name: '保存规则' })).toBeDisabled()
    await user.click(screen.getByRole('button', { name: '编辑发起配置' }))
    dialog = within(await screen.findByRole('dialog', { name: '发起配置' }))
    await user.selectOptions(dialog.getByLabelText('发起类型'), 'task')
    await user.selectOptions(dialog.getByLabelText('Bot'), 'daily')
    await user.type(dialog.getByLabelText('初始 input（可为空）'), 'new snapshot')
    await user.click(dialog.getByRole('button', { name: '确认发起配置' }))
    await user.selectOptions(screen.getByLabelText('条件类型'), 'cron')
    await user.type(screen.getByLabelText('Cron 表达式'), 'bad cron')
    await user.click(screen.getByRole('button', { name: '保存规则' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('条件无效')
    expect(screen.getByLabelText('Cron 表达式')).toHaveValue('bad cron')
    expect(screen.getByLabelText('初始输入')).toHaveTextContent('new snapshot')
    await user.clear(screen.getByLabelText('Cron 表达式'))
    await user.type(screen.getByLabelText('Cron 表达式'), '0 9 * * 1')
    await user.click(screen.getByRole('button', { name: '保存规则' }))
    await screen.findByText('规则已保存并生效。')
    expect(saves[1]).toMatchObject({ revision: 'original', definition: { id, enabled: false,
      condition: { type: 'cron', expression: '0 9 * * 1', time_zone: 'UTC' }, fallbacks: [],
      action: { type: 'call_bot', bot_id: 'daily', input: 'new snapshot', task_launch: { harness: 'omp', prompt: 'TASK FIXED PROMPT' } },
    } })
    expect(saves[1]).not.toHaveProperty('index')
    expect(screen.getByRole('heading', { level: 2 })).toHaveTextContent(id)
    await user.click(screen.getByRole('button', { name: '编辑规则' }))
    await user.click(screen.getByLabelText('启用规则'))
    await user.click(screen.getByRole('button', { name: '保存规则' }))
    await screen.findByText('规则已保存并生效。')
    expect(saves[2]).toMatchObject({ revision: 'saved', index: 1, definition: { id, enabled: true } })
  })

  it('shows configured states, condition summaries, Bot names, target kinds, and message destinations', async () => {
    mockReads(() => json({ revision: 'original', items: [
      item(0, definition('startup-report', call('daily'))),
      item(1, definition('weekly-review', call('plan'), { enabled: false, condition: { type: 'cron', expression: '15 6 * * MON', time_zone: 'America/New_York' } })),
      item(2, definition('audit-script', call('audit'), { condition: { type: 'once', at: '2099-10-04T09:30:00+08:00' } })),
      item(3, definition('post-agent', { type: 'send_message', target: { type: 'agent', agent_id: 'agent-123' }, input: 'ping' })),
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
    expect(screen.getByRole('button', { name: '重新加载规则' })).toBeVisible()
    await screen.findByRole('button', { name: 'startup-report', description: /Task：Write report/ })
    expect(row('startup-report')).toHaveTextContent(/已启用.*Bot：Daily Bot.*Task：Write report.*后端启动/)
    expect(row('weekly-review')).toHaveTextContent(/已停用.*Bot：Plan Bot.*Map：Submission flow.*15 6 \* \* MON.*America\/New_York/)
    expect(row('audit-script')).toHaveTextContent(/Bot：Audit Bot.*Script：tools\/audit.ts.*2099-10-04T09:30:00\+08:00/)
    expect(row('post-agent')).toHaveTextContent('Agent：agent-123')
    expect(row('post-chief')).toHaveTextContent('当前 chief')
    expect(row('launch-chief')).toHaveTextContent('Bot：Chief Bot')
    expect(row('launch-chief')).toHaveTextContent('Task：Coordinate work')
    expect(row('launch-chief')).not.toHaveTextContent('不可用')
    expect(row('unknown-bot')).toHaveTextContent('Bot：deleted-bot（不可用）')
    expect(row('unknown-task')).toHaveTextContent('Task：deleted-task（不可用）')
    expect(row('unknown-map')).toHaveTextContent('Map：deleted.json（不可用）')
    expect(row('invalid-cron')).toHaveTextContent(/无效.*Bot：Daily Bot/)
    await user.click(row('post-agent'))
    const message = screen.getByRole('region', { name: '主动作' })
    expect(message).toHaveTextContent('Agent：agent-123')
    expect(within(message).getByLabelText('消息正文').textContent).toBe('ping')
    expect(within(message).queryByText('Dock')).not.toBeInTheDocument()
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
    mockReads(() => json({ revision: 'original', items: [item(0, definition('full-review', call('plan', {
      manager_task_id: 'manager', dock_id: 'review-dock', input: '  review\r\n\tquestion  ',
      file_inputs: [{ id: 'brief', dock_id: 'source-dock', path: 'docs/brief.md' }, { id: 'chart', dock_id: 'plot-dock', path: 'daily/chart.csv' }],
    }), {
      condition: { type: 'cron', expression: '5 8 1 * *', time_zone: 'Asia/Shanghai' },
      fallbacks: [
        { on: { domain: 'map', error: 'HarnessStartRejected' }, action: call('daily', { input: '  fallback one\n', task_launch: { harness: 'omp', suite: 'saved-tools', skill: null, model: 'default', thinking: 'default', prompt: 'backup prompt' }, dock_id: 'backup-dock', file_inputs: [{ id: 'note', dock_id: 'backup-dock', path: 'backup.txt' }] }) },
        { on: { domain: 'agent', error: 'ChiefAbsent' }, action: { type: 'send_message', target: { type: 'current_chief' }, input: '\tsecond choice ' } },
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
    expect(primary).toHaveTextContent('review-dock')
    expect(primary).toHaveTextContent(/文件输入 brief.*source-dock.*docs\/brief.md.*文件输入 chart.*plot-dock.*daily\/chart.csv/)
    expect(within(primary).getByLabelText('本次要求').textContent).toBe('  review\r\n\tquestion  ')
    const fallbacks = within(within(detail).getByRole('list', { name: '有序降级' })).getAllByRole('listitem').filter(entry => entry.parentElement?.tagName === 'OL')
    expect(fallbacks.map(entry => within(entry).getByRole('heading').textContent)).toEqual(['map / HarnessStartRejected', 'agent / ChiefAbsent'])
    expect(fallbacks[0]).toHaveTextContent(/Bot：Daily Bot.*Task：Write report.*backup-dock/)
    expect(fallbacks[0]).toHaveTextContent('saved-tools')
    expect(fallbacks[0]).not.toHaveTextContent('Workspace')
    expect(within(fallbacks[0]).getByLabelText('初始输入').textContent).toBe('  fallback one\n')
    expect(fallbacks[1]).toHaveTextContent('当前 chief')
    expect(within(fallbacks[1]).getByLabelText('消息正文').textContent).toBe('\tsecond choice ')
    expect(detail).not.toHaveTextContent('TASK FIXED PROMPT')
  })

  it('AH19 keeps same-type edits, resets on type changes, and saves only the confirmed snapshot', async () => {
    const legacy = { id: 'legacy', dock_id: 'materials', path: 'legacy.txt' }
    const rule = definition('editable', call('daily', { file_inputs: [legacy] }))
    const validations: unknown[] = []
    const saves: unknown[] = []
    mockReads(() => json({ revision: 'original', items: [item(0, rule)] }), {}, {
      '/api/triggers/validate-action': body => {
        validations.push(body)
        return validations.length === 1 ? json({ code: 'invalid', message: '发起配置不兼容' }, 422) : json({ valid: true })
      },
      '/api/triggers/save': body => {
        saves.push(body)
        if (saves.length === 1) return json({ code: 'invalid-condition', message: '时间格式无效' }, 422)
        expect(body).toHaveProperty('definition')
        if (typeof body !== 'object' || body === null || !('definition' in body)) throw new Error('Missing saved definition')
        return json({ revision: 'updated', items: [item(0, body.definition)] })
      },
    })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await user.click(await screen.findByRole('button', { name: 'editable' }))
    await user.click(screen.getByRole('button', { name: '编辑规则' }))
    const open = () => user.click(screen.getByRole('button', { name: '编辑发起配置' }))
    await open()
    let dialog = within(await screen.findByRole('dialog', { name: '发起配置' }))
    const bot = await dialog.findByRole('combobox', { name: 'Bot' })
    expect(dialog.getByLabelText('Task prompt')).toHaveValue('TASK FIXED PROMPT')
    expect(dialog.queryByLabelText(/快捷标题|Agent 名称/)).not.toBeInTheDocument()
    expect(dialog.getByText('legacy.txt')).toBeVisible()
    for (const name of ['Unbound Bot', 'Ambiguous Bot', 'Former Task Bot', 'Plan Bot']) {
      expect(dialog.queryByRole('option', { name })).not.toBeInTheDocument()
    }
    await user.clear(dialog.getByLabelText('Task prompt'))
    await user.type(dialog.getByLabelText('初始 input（可为空）'), 'keep me')
    await user.selectOptions(bot, 'other')
    expect(dialog.getByLabelText('Task prompt')).toHaveValue('')
    expect(dialog.getByLabelText('初始 input（可为空）')).toHaveValue('keep me')
    await user.click(dialog.getByRole('button', { name: '确认发起配置' }))
    expect(await dialog.findByRole('alert')).toHaveTextContent('发起配置不兼容')
    expect(dialog.getByLabelText('初始 input（可为空）')).toHaveValue('keep me')
    expect(validations[0]).toMatchObject({ action: { bot_id: 'other', input: 'keep me', file_inputs: [legacy] } })
    await user.click(dialog.getByRole('button', { name: '取消' }))
    expect(saves).toEqual([])
    await open()
    dialog = within(await screen.findByRole('dialog', { name: '发起配置' }))
    await user.selectOptions(await dialog.findByLabelText('发起类型'), 'map')
    await user.selectOptions(dialog.getByLabelText('Bot'), 'plan')
    expect(await dialog.findByLabelText('本次要求')).toHaveValue('')
    expect(dialog.queryByRole('checkbox', { name: '发送初始指示' })).not.toBeInTheDocument()
    expect(dialog.queryByText('legacy.txt')).not.toBeInTheDocument()
    await user.selectOptions(dialog.getByLabelText('发起类型'), 'script')
    await user.selectOptions(dialog.getByLabelText('Bot'), 'audit')
    expect(dialog.getByLabelText('初始 input（可为空）')).toHaveValue('')
    expect(dialog.queryByRole('checkbox', { name: '发送初始指示' })).not.toBeInTheDocument()
    await user.selectOptions(dialog.getByLabelText('发起类型'), 'task')
    await user.selectOptions(dialog.getByLabelText('Bot'), 'daily')
    expect(dialog.getByLabelText('Dock', { exact: true })).toHaveValue('work')
    expect(dialog.getByLabelText('Task prompt')).toHaveValue('TASK FIXED PROMPT')
    await user.clear(dialog.getByLabelText('Task prompt'))
    expect(dialog.queryByLabelText('Herdr Workspace')).not.toBeInTheDocument()
    await user.type(dialog.getByLabelText('初始 input（可为空）'), 'snapshot input')
    await user.click(dialog.getByRole('button', { name: '确认发起配置' }))
    expect(await screen.findByLabelText('初始输入')).toHaveTextContent('snapshot input')
    expect(saves).toEqual([])
    await user.selectOptions(screen.getByLabelText('条件类型'), 'once')
    const at = screen.getByLabelText('时间（RFC3339）')
    await user.type(at, 'bad time')
    await user.click(screen.getByRole('button', { name: '保存规则' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('时间格式无效')
    expect(at).toHaveValue('bad time')
    await user.clear(at)
    await user.type(at, '2099-12-01T09:00:00Z')
    await user.click(screen.getByRole('button', { name: '保存规则' }))
    expect(await screen.findByText('规则已保存并生效。')).toBeVisible()
    expect(saves[1]).toEqual({ revision: 'original', index: 0, definition: {
      ...rule, condition: { type: 'once', at: '2099-12-01T09:00:00Z' }, action: call('daily', {
        input: 'snapshot input', task_launch: { harness: 'omp', model: 'default', thinking: '', suite: null, skill: null, prompt: '' },
      }),
    } })
    expect(screen.getByLabelText('初始输入')).toHaveTextContent('snapshot input')
    await user.click(screen.getByRole('button', { name: '编辑规则' }))
    await open()
    const reopened = within(await screen.findByRole('dialog', { name: '发起配置' }))
    expect(reopened.getByLabelText('Task prompt')).toHaveValue('')
    expect(reopened.queryByLabelText('Herdr Workspace')).not.toBeInTheDocument()
    expect(reopened.getByLabelText('初始 input（可为空）')).toHaveValue('snapshot input')
  })

  it('keeps Map launch values and compatible materials while exposing new and obsolete file bindings', async () => {
    const brief = { id: 'brief', dock_id: 'materials', path: 'reports/brief.txt' }
    const obsolete = { id: 'old', dock_id: 'materials', path: 'old.txt' }
    const rule = definition('uses-map', call('plan', { manager_task_id: 'manager', input: 'original brief', file_inputs: [brief, obsolete], parameters: { new: 'old text' } }))
    const validations: unknown[] = []
    mockReads(() => json({ revision: 'original', items: [item(0, rule)] }), {
      '/api/scheduler/bots': () => json({ bots: [bot('plan', 'Original Map', { map_file: 'plan.json' }), bot('next', 'Next Map', { map_file: 'next.json' }), bot('missing', 'Missing Map', { map_file: 'missing.json' })] }),
      '/api/scheduler/maps': () => json({ files: ['plan.json', 'next.json'] }),
      '/api/scheduler/maps/next.json': () => json({ title: 'Next Map', description: '', nodes: {}, variables: [{ id: 'note' }, { id: 'document' }], inputs: {
        brief: { variable: 'note', mode: 'file', required: true }, new: { variable: 'document', mode: 'file', required: true },
      } }),
    }, {
      '/api/triggers/validate-action': body => {
        validations.push(body)
        return validations.length === 1 ? json({ code: 'invalid', message: '文件输入 new 不可读' }, 422) : json({ valid: true })
      },
    })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await user.click(await screen.findByRole('button', { name: 'uses-map' }))
    await user.click(screen.getByRole('button', { name: '编辑规则' }))
    await user.click(screen.getByRole('button', { name: '编辑发起配置' }))
    const dialog = within(await screen.findByRole('dialog', { name: '发起配置' }))
    expect(dialog.queryByRole('option', { name: 'Missing Map' })).not.toBeInTheDocument()
    await user.selectOptions(dialog.getByLabelText('Bot'), 'next')
    expect(await dialog.findByLabelText('文件输入 new（必需）')).toHaveValue('')
    expect(dialog.getByLabelText('管理者 Task')).toHaveValue('manager')
    expect(dialog.getByLabelText('管理者 Dock')).toHaveValue('work')
    expect(dialog.getByLabelText('本次要求')).toHaveValue('original brief')
    expect(dialog.getByLabelText('文件输入 brief（必需）')).toHaveValue('reports/brief.txt')
    expect(dialog.getByLabelText('文件 brief 的 Dock')).toHaveValue('materials')
    expect(dialog.getByText('old.txt')).toBeVisible()
    await user.click(dialog.getByRole('button', { name: '移除 old' }))
    expect(dialog.getByText('old text')).toBeVisible()
    await user.click(dialog.getByRole('button', { name: '移除文本 new' }))
    await user.type(dialog.getByLabelText('文件输入 new（必需）'), 'missing.txt')
    await user.click(dialog.getByRole('button', { name: '确认发起配置' }))
    expect(await dialog.findByRole('alert')).toHaveTextContent('文件输入 new 不可读')
    await user.clear(dialog.getByLabelText('文件输入 new（必需）'))
    await user.type(dialog.getByLabelText('文件输入 new（必需）'), 'report.txt')
    await user.click(dialog.getByRole('button', { name: '确认发起配置' }))
    expect(await screen.findByLabelText('本次要求')).toHaveTextContent('original brief')
    expect(validations[1]).toEqual({ action: call('next', {
      manager_task_id: 'manager', input: 'original brief', file_inputs: [brief, { id: 'new', dock_id: 'work', path: 'report.txt' }],
    }) })
  })

  it('fills the selected Map defaults without replacing the current draft dock', async () => {
    const rule = definition('map-defaults', call('plan'))
    let validated: unknown
    mockReads(() => json({ revision: 'original', items: [item(0, rule)] }), {
      '/api/scheduler/maps/plan.json': () => json({ title: 'Submission flow', description: '', nodes: {},
        variables: [], default_manager_task_id: 'manager', default_dock: 'materials' }),
    }, {
      '/api/triggers/validate-action': action => { validated = action; return json({ valid: true }) },
    })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await user.click(await screen.findByRole('button', { name: 'map-defaults' }))
    await user.click(screen.getByRole('button', { name: '编辑规则' }))
    await user.click(screen.getByRole('button', { name: '编辑发起配置' }))
    const dialog = within(await screen.findByRole('dialog', { name: '发起配置' }))
    const confirm = dialog.getByRole('button', { name: '确认发起配置' })
    await screen.findByDisplayValue('Lead review')
    expect(dialog.getByRole('combobox', { name: '管理者 Task' })).toHaveValue('manager')
    expect(dialog.getByRole('combobox', { name: '管理者 Dock' })).toHaveValue('work')
    await user.click(confirm)
    expect(await screen.findByRole('button', { name: '编辑发起配置' })).toBeVisible()
    expect(validated).toEqual({ action: call('plan', { manager_task_id: 'manager' }) })
  })

  it('sends generic Map parameters separate from the saved Run requirements', async () => {
    const rule = definition('repo-review', call('repo', { manager_task_id: 'manager', input: 'Review the workflow', parameters: { notes: '' } }))
    const file = 'github-repository-exploration.json'
    let validated: unknown
    mockReads(() => json({ revision: 'original', items: [item(0, rule)] }), {
      '/api/scheduler/bots': () => json({ bots: [bot('repo', 'Repo Map', { map_file: file })] }),
      '/api/scheduler/maps': () => json({ files: [file] }),
      [`/api/scheduler/maps/${file}`]: () => json({ title: 'Repo Map', description: '', nodes: {},
        variables: [{ id: 'repo', description: '仓库链接' }, { id: 'folder' }, { id: 'note' }], inputs: {
          github_url: { variable: 'repo', mode: 'text', required: true },
          parent_directory: { variable: 'folder', mode: 'text', required: true },
          notes: { variable: 'note', mode: 'text', required: false },
        } }),
    }, {
      '/api/triggers/validate-action': action => { validated = action; return json({ valid: true }) },
    })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await user.click(await screen.findByRole('button', { name: 'repo-review' }))
    await user.click(screen.getByRole('button', { name: '编辑规则' }))
    await user.click(screen.getByRole('button', { name: '编辑发起配置' }))
    const dialog = within(await screen.findByRole('dialog', { name: '发起配置' }))
    await user.type(await dialog.findByRole('textbox', { name: /github_url.*仓库链接/ }), 'https://github.com/example/repo')
    expect(dialog.getByRole('button', { name: '不提供 notes' })).toBeVisible()
    await user.type(dialog.getByLabelText(/parent_directory/), 'D:/repos')
    await user.click(dialog.getByRole('button', { name: '确认发起配置' }))
    expect(await screen.findByText(/https:\/\/github.com\/example\/repo/)).toBeVisible()
    expect(validated).toEqual({ action: call('repo', { manager_task_id: 'manager', input: 'Review the workflow',
      parameters: { github_url: 'https://github.com/example/repo', parent_directory: 'D:/repos', notes: '' },
    }) })
  })

  it('keeps fallback details read-only and changes the displayed document only after reload succeeds', async () => {
    const message = { type: 'send_message', target: { type: 'current_chief' }, input: 'Original note' }
    const rule = definition('message', message, { fallbacks: [{ on: { domain: 'agent', error: 'ChiefAbsent' }, action: call('daily') }] })
    let attempt = 0
    mockReads(() => json({ revision: 'original', items: [item(0, rule)] }), {}, {
      '/api/triggers/reload': () => ++attempt === 1 ? json({ code: 'invalid', message: '加载失败' }, 422) : json({ revision: 'next', items: [item(0, { ...rule, action: { ...message, input: 'New note' } })] }),
    })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await user.click(await screen.findByRole('button', { name: 'message' }))
    await user.click(screen.getByRole('button', { name: '编辑规则' }))
    expect(screen.getByRole('checkbox', { name: '启用规则' })).toBeChecked()
    expect(screen.queryByRole('button', { name: '编辑发起配置' })).not.toBeInTheDocument()
    expect(screen.getByRole('textbox', { name: '消息正文' })).toHaveValue('Original note')
    await user.click(screen.getByRole('button', { name: '取消编辑' }))
    await user.click(screen.getByRole('button', { name: '重新加载规则' }))
    expect(await screen.findByText('加载失败')).toBeVisible()
    expect(screen.getByLabelText('消息正文')).toHaveTextContent('Original note')
    await user.click(screen.getByRole('button', { name: '重新加载规则' }))
    expect(await screen.findByText('规则已重新加载。')).toBeVisible()
    expect(screen.getByLabelText('消息正文')).toHaveTextContent('New note')
  })

  it.each([{ type: 'current_chief' }, { type: 'agent', agent_id: 'agent-123' }])('saves message text without changing its target %j or fallbacks', async target => {
    const original = '  Original\r\n\tnote  '
    const rule = definition('message-edit', { type: 'send_message', target, input: original }, {
      fallbacks: [{ on: { domain: 'agent', error: 'ChiefAbsent' }, action: call('daily') }],
    })
    const saves: { definition: typeof rule }[] = []
    mockReads(() => json({ revision: 'original', items: [item(0, rule)] }), {}, {
      '/api/triggers/save': body => {
        saves.push(body as { definition: typeof rule })
        if (saves.length === 1) return json({ code: 'conflict', message: '配置已变更' }, 409)
        return json({ revision: 'saved', items: [item(0, saves.at(-1)!.definition)] })
      },
    })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await user.click(await screen.findByRole('button', { name: 'message-edit' }))
    await user.click(screen.getByRole('button', { name: '编辑规则' }))
    await user.clear(screen.getByRole('textbox', { name: '消息正文' }))
    await user.type(screen.getByRole('textbox', { name: '消息正文' }), 'discard')
    await user.click(screen.getByRole('button', { name: '取消编辑' }))
    expect(saves).toEqual([])
    expect(screen.getByLabelText('消息正文').textContent).toBe(original)
    await user.click(screen.getByRole('button', { name: '编辑规则' }))
    await user.click(screen.getByRole('button', { name: '保存规则' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('配置已变更')
    expect(saves[0].definition).toEqual(rule)
    const updated = '  修改后的正文\n\n保留空行与尾部空格  '
    await user.clear(screen.getByRole('textbox', { name: '消息正文' }))
    await user.type(screen.getByRole('textbox', { name: '消息正文' }), updated)
    await user.click(screen.getByRole('button', { name: '保存规则' }))
    await screen.findByText('规则已保存并生效。')
    expect(saves[1].definition).toEqual({ ...rule, action: { type: 'send_message', target, input: updated } })
    expect(screen.getByLabelText('消息正文').textContent).toBe(updated)
    await user.click(screen.getByRole('button', { name: '编辑规则' }))
    expect(screen.getByRole('textbox', { name: '消息正文' })).toHaveValue(updated)
    await user.clear(screen.getByRole('textbox', { name: '消息正文' }))
    await user.click(screen.getByRole('button', { name: '保存规则' }))
    await screen.findByText('规则已保存并生效。')
    expect(saves[2].definition).toEqual({ ...rule, action: { type: 'send_message', target, input: '' } })
  })

  it('changes a message rule to a durable Chief Bot without saving Herdr options or stale text', async () => {
    const rule = definition('change-action', { type: 'send_message', target: { type: 'current_chief' }, input: 'old message' }, {
      fallbacks: [{ on: { domain: 'agent', error: 'ChiefAbsent' }, action: call('daily') }],
    })
    const writes: unknown[] = []
    mockReads(() => json({ revision: 'original', items: [item(0, rule)] }), {}, {
      '/api/triggers/validate-action': () => json({ valid: true }),
      '/api/triggers/save': body => {
        const { definition } = body as { definition: unknown }
        writes.push(definition)
        return json({ revision: 'saved', items: [item(0, definition)] })
      },
    })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await user.click(await screen.findByRole('button', { name: 'change-action' }))
    await user.click(screen.getByRole('button', { name: '编辑规则' }))
    await user.type(screen.getByLabelText('消息正文'), ' must not be sent')
    await user.selectOptions(screen.getByLabelText('动作类型'), 'call_bot')
    expect(screen.getByRole('button', { name: '保存规则' })).toBeDisabled()
    await user.click(screen.getByRole('button', { name: '编辑发起配置' }))
    const dialog = within(await screen.findByRole('dialog', { name: '发起配置' }))
    await user.selectOptions(dialog.getByLabelText('发起类型'), 'task')
    await user.selectOptions(dialog.getByLabelText('Bot'), 'chief')
    await user.selectOptions(await dialog.findByLabelText('Dock', { exact: true }), 'work')
    expect(dialog.getByLabelText('Task prompt')).toHaveValue('TASK FIXED PROMPT')
    for (const label of ['Suite', '初始 Skill', 'Herdr Workspace']) expect(dialog.queryByLabelText(label)).not.toBeInTheDocument()
    await user.type(dialog.getByLabelText('初始 input（可为空）'), 'Chief Bot input')
    await user.click(dialog.getByRole('button', { name: '确认发起配置' }))
    await user.click(screen.getByRole('button', { name: '保存规则' }))
    await screen.findByText('规则已保存并生效。')
    expect(writes).toEqual([{ ...rule, action: call('chief', { input: 'Chief Bot input', task_launch: {
      harness: 'pi-durable', model: 'default', thinking: '', prompt: 'TASK FIXED PROMPT',
    } }) }])
    expect(within(screen.getByRole('region', { name: '主动作' })).getByLabelText('初始输入')).toHaveTextContent('Chief Bot input')
  })

  it.each([
    { botId: 'daily', launch: { harness: 'omp', suite: null, skill: 'configured-skill', model: 'default' } },
    { botId: 'chief', launch: { harness: 'pi-durable', model: 'configured-model' } },
  ])('AH19 roundtrips launch-only mode for $launch.harness without losing configured message fields', async ({ botId, launch }) => {
    const file = { id: 'brief', dock_id: 'materials', path: 'brief.txt' }
    const snapshot = { ...launch, thinking: 'default', prompt: '固定指示' }
    const rule = definition('launch-only', call(botId, { input: '已配置输入', file_inputs: [file], task_launch: snapshot }))
    const validate = vi.fn((_body: unknown) => json({ valid: true }))
    const save = vi.fn((body: unknown) => {
      const { definition } = body as { definition: unknown }
      return json({ revision: 'saved', items: [item(0, definition)] })
    })
    mockReads(() => json({ revision: 'original', items: [item(0, rule)] }), {}, {
      '/api/triggers/validate-action': validate,
      '/api/triggers/save': save,
    })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await user.click(await screen.findByRole('button', { name: 'launch-only' }))
    const open = async () => {
      await user.click(screen.getByRole('button', { name: '编辑规则' }))
      await user.click(screen.getByRole('button', { name: '编辑发起配置' }))
      return within(await screen.findByRole('dialog', { name: '发起配置' }))
    }
    let dialog = await open()
    let send = await dialog.findByRole('checkbox', { name: '发送初始指示' })
    expect(send).toBeChecked()
    const input = dialog.getByLabelText('初始 input（可为空）')
    expect(input).toHaveValue('已配置输入')
    await user.clear(input)
    await user.type(input, '已配置输入 / 草稿')
    await user.click(send)
    expect(dialog.queryByLabelText('初始 Skill')).not.toBeInTheDocument()
    expect(dialog.queryByLabelText('Task prompt')).not.toBeInTheDocument()
    expect(dialog.queryByLabelText('初始 input（可为空）')).not.toBeInTheDocument()
    expect(dialog.queryByText(file.path)).not.toBeInTheDocument()
    expect(dialog.getByLabelText('Dock', { exact: true })).toHaveValue('work')
    await user.click(send)
    expect(dialog.getByLabelText('初始 input（可为空）')).toHaveValue('已配置输入 / 草稿')
    expect(dialog.getByText(file.path)).toBeVisible()
    await user.click(send)
    await user.click(dialog.getByRole('button', { name: '确认发起配置' }))
    const configured = call(botId, { input: '已配置输入 / 草稿', file_inputs: [file], task_launch: { ...snapshot, sendInitialMessage: false } })
    expect(validate).toHaveBeenCalledWith({ action: configured })
    await user.click(screen.getByRole('button', { name: '保存规则' }))
    await screen.findByText('规则已保存并生效。')
    expect(save).toHaveBeenCalledWith({ revision: 'original', index: 0, definition: { ...rule, action: configured } })
    expect(within(screen.getByRole('region', { name: '主动作' })).getByText('仅启动')).toBeVisible()
    dialog = await open()
    send = await dialog.findByRole('checkbox', { name: '发送初始指示' })
    expect(send).not.toBeChecked()
    await user.click(send)
    expect(dialog.getByLabelText('Task prompt')).toHaveValue('固定指示')
    expect(dialog.getByLabelText('初始 input（可为空）')).toHaveValue('已配置输入 / 草稿')
    expect(dialog.getByText(file.path)).toBeVisible()
    if (launch.harness === 'omp') expect(dialog.getByLabelText('初始 Skill')).toHaveValue('configured-skill')
    await user.click(dialog.getByRole('button', { name: '确认发起配置' }))
    expect(validate).toHaveBeenLastCalledWith({ action: call(botId, {
      input: '已配置输入 / 草稿', file_inputs: [file], task_launch: snapshot,
    }) })
  })

  it('distinguishes loading from an empty configuration file', async () => {
    let finish!: (response: Response) => void
    mockReads(() => new Promise<Response>(resolve => { finish = resolve }))
    render(<TriggerPanel active />)
    expect(screen.getByRole('status')).toHaveTextContent('正在读取 Trigger 配置')
    expect(screen.queryByText('没有配置 Trigger。')).not.toBeInTheDocument()
    await act(async () => finish(json({ revision: 'original', items: [] })))
    expect(screen.getByText('没有配置 Trigger。')).toBeVisible()
  })

  it.each([
    ['HTTP error', () => json({ code: 'invalid', message: 'Trigger 配置必须是数组。' }, 422), 'Trigger 配置必须是数组。'],
    ['malformed response', () => json({ revision: 'original', items: [{ index: 0, error: null }] }), 'Trigger 配置响应无效。'],
    ['non-JSON HTTP error', () => new Response('offline', { status: 503 }), 'Trigger 配置读取失败：HTTP 503'],
    ['network error', () => Promise.reject(new TypeError('offline')), '无法读取 Trigger 配置。'],
  ] as const)('shows %s instead of an empty list', async (_, response, message) => {
    mockReads(response)
    render(<TriggerPanel active />)
    expect(await screen.findByRole('alert')).toHaveTextContent(message)
    expect(screen.queryByText('没有配置 Trigger。')).not.toBeInTheDocument()
  })

  it('keeps Trigger definitions available when independent catalog reads fail', async () => {
    mockReads(() => json({ revision: 'original', items: [item(0, definition('still-readable', call('daily', { input: 'copy this' })), 'configured diagnostic'), item(1, definition('map-readable', call('plan')))] }), {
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
    mockReads(() => json({ revision: 'original', items: [item(0, definition('no-catalog', call('daily')), 'configured diagnostic')] }), {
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
