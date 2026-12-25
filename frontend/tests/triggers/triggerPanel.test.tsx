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
const definition = (id: string, action: unknown, extra: object = {}) => ({ id, enabled: true, condition: startup, action, ...extra })

function mockReads(triggers: () => Response | Promise<Response>, overrides: Record<string, () => Response> = {}, writes: Record<string, (body: unknown) => Response | Promise<Response>> = {}) {
  const routes: Record<string, () => Response | Promise<Response>> = {
    '/api/triggers': triggers,
    '/api/scheduler/bots': () => json({ bots: [bot('daily', 'Daily Bot', { task_id: 'write', visible: false }), bot('other', 'Other Task Bot', { task_id: 'other-task' }), bot('ordinary', 'Ordinary durable Bot', { task_id: 'ordinary-task' }), bot('manager-bot', 'Manager Bot', { task_id: 'manager' }), bot('chief', 'Chief Bot', { task_id: 'chief-task' }), bot('plan', 'Plan Bot', { map_file: 'plan.json' }), bot('audit', 'Audit Bot', { script: 'tools/audit.ts' }), bot('lost-task', 'Former Task Bot', { task_id: 'deleted-task' }), bot('lost-map', 'Former Map Bot', { map_file: 'deleted.json' }), bot('unbound', 'Unbound Bot', {}), bot('ambiguous', 'Ambiguous Bot', { task_id: 'write', script: 'tools/audit.ts' })] }),
    '/api/tasks': () => json({ tasks: [{ ...task('write', 'Write report', 'normal'), defaultDock: 'work' }, { ...task('other-task', 'Other task', 'normal'), prompt: 'OTHER TASK DEFAULT' }, { ...task('ordinary-task', 'Durable worker', 'normal'), harness: 'pi-durable', defaultDock: 'materials' }, task('chief-task', 'Coordinate work', 'chief'), task('manager', 'Lead review', 'manager')], options: { harnesses: ['omp', 'pi-durable'], models: ['default', 'durable-model'], thinking: { omp: { default: [] }, 'pi-durable': { default: [], 'durable-model': ['high'] } }, skills: [], suites: [] } }),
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
  it.each([
    { launch: { stage: 'failed', harnessStartOutcome: 'not_started', inputSubmitted: false, inputOutcome: 'not-submitted',
      failure: { stage: 'start', code: 'herdr-command-failed', message: '终端忙' } }, expected: /Daily.*harness 未启动.*初始指示未提交.*终端忙/ },
    { launch: { stage: 'succeeded', harnessStartOutcome: 'started', agentId: 'admitted', inputSubmitted: true },
      expected: /Daily.*harness 已启动.*Agent 已接入.*已发起原生调用/ },
  ])('AH21 Trigger 显示发起结果 $launch.stage，不宣称业务完成', async ({ launch, expected }) => {
    const user = userEvent.setup()
    mockReads(() => json({ revision: 'one', items: [{ ...item(0, definition('daily-launch', call('daily'))), latestAgentLaunches: [
      { launchId: 'one', name: 'Daily', taskId: 'write', dock: 'C:/work', ...launch },
    ] }] }))
    render(<TriggerPanel active />)
    await user.click(await screen.findByRole('button', { name: 'daily-launch' }))
    const results = screen.getByRole('region', { name: '最近一次触发的 Agent 发起结果' })
    expect(results).toHaveTextContent(expected)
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

  it('saves an ordinary pi-durable startup Trigger with its Dock and model, and no role or Herdr options', async () => {
    const save = vi.fn((body: unknown) => {
      if (typeof body !== 'object' || body === null || !('definition' in body)) throw new Error('Missing saved definition')
      return json({ revision: 'saved', items: [item(0, body.definition)] })
    })
    mockReads(() => json({ revision: 'empty', items: [] }), {}, {
      '/api/triggers/validate-action': () => json({ valid: true }),
      '/api/triggers/save': save,
    })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await screen.findByText('没有配置 Trigger。')
    await user.click(screen.getByRole('button', { name: '新增 Trigger' }))
    const id = screen.getByRole('heading', { level: 2 }).textContent!
    await user.click(screen.getByLabelText('启用规则'))
    const edit = screen.getByRole('button', { name: '编辑发起配置' })
    await waitFor(() => expect(edit).toBeEnabled())
    await user.click(edit)
    const dialog = within(await screen.findByRole('dialog', { name: '发起配置' }))
    await user.selectOptions(dialog.getByLabelText('发起类型'), 'task')
    await user.selectOptions(dialog.getByLabelText('Bot'), 'ordinary')
    expect(dialog.getByRole('checkbox', { name: '发送初始指示' })).toBeChecked()
    expect(dialog.getByLabelText('Dock', { exact: true })).toHaveValue('materials')
    expect(dialog.queryByLabelText('Suite')).not.toBeInTheDocument()
    expect(dialog.queryByLabelText('初始 Skill')).not.toBeInTheDocument()
    await user.selectOptions(dialog.getByLabelText('model'), 'durable-model')
    await user.selectOptions(dialog.getByLabelText('thinking'), 'high')
    await user.clear(dialog.getByLabelText('Task prompt'))
    await user.type(dialog.getByLabelText('Task prompt'), 'saved prompt')
    await user.type(dialog.getByLabelText('初始 input（可为空）'), 'first request')
    await user.click(dialog.getByRole('button', { name: '确认发起配置' }))
    await user.click(screen.getByRole('button', { name: '保存规则' }))
    await screen.findByText('规则已保存并生效。')
    expect(save).toHaveBeenCalledWith({ revision: 'empty', definition: { id, enabled: true, condition: { type: 'startup' },
      action: call('ordinary', { dock_id: 'materials', input: 'first request', task_launch: {
        harness: 'pi-durable', model: 'durable-model', thinking: 'high', prompt: 'saved prompt',
      } }),
    } })
    expect(screen.getByLabelText('Task prompt')).toHaveTextContent('saved prompt')
    expect(screen.getByLabelText('初始输入')).toHaveTextContent('first request')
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
    expect(saves[1]).toEqual({ revision: 'original', definition: { id, enabled: false,
      condition: { type: 'cron', expression: '0 9 * * 1', time_zone: 'UTC' },
      action: call('daily', { input: 'new snapshot', task_launch: { harness: 'omp', suite: null, skill: null, model: 'default', thinking: '', prompt: 'TASK FIXED PROMPT' } }),
    } })
    expect(saves[1]).not.toHaveProperty('index')
    expect(screen.getByRole('heading', { level: 2 })).toHaveTextContent(id)
    await user.click(screen.getByRole('button', { name: '编辑规则' }))
    await user.click(screen.getByLabelText('启用规则'))
    await user.click(screen.getByRole('button', { name: '保存规则' }))
    await screen.findByText('规则已保存并生效。')
    expect(saves[2]).toMatchObject({ revision: 'saved', index: 1, definition: { id, enabled: true } })
  })

  it('groups rules by condition, preserving order within each group and leaving targets in details', async () => {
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
    const catalog = await screen.findByRole('region', { name: 'Trigger 列表' })
    const lists = within(catalog).getAllByRole('list')
    expect(lists.map(list => within(list).getAllByRole('button').map(button => button.textContent))).toEqual([
      ['startup-report', 'post-agent', 'post-chief', 'unknown-bot', 'unknown-task', 'unknown-map', 'launch-chief'],
      ['weekly-review每周一 06:15'], ['audit-script2099年10月4日 09:30'], ['invalid-cron配置无效', '配置项 10配置无效'],
    ])
    expect(screen.getByRole('switch', { name: 'startup-report' })).toBeChecked()
    expect(screen.getByRole('switch', { name: 'weekly-review' })).not.toBeChecked()
    expect(within(lists[3]).queryByRole('switch')).not.toBeInTheDocument()
    expect(catalog).not.toHaveTextContent(/Bot：|Agent：|当前 chief|America\/New_York/)
    for (const [name, label, target] of [
      ['startup-report', 'Bot：Daily Bot', 'Task：Write report'],
      ['weekly-review', 'Bot：Plan Bot', 'Map：Submission flow'],
      ['audit-script', 'Bot：Audit Bot', 'Script：tools/audit.ts'],
      ['post-chief', '当前 chief'],
      ['launch-chief', 'Bot：Chief Bot', 'Task：Coordinate work'],
      ['unknown-bot', 'Bot：deleted-bot（不可用）'],
      ['unknown-task', 'Task：deleted-task（不可用）'],
      ['unknown-map', 'Map：deleted.json（不可用）'],
    ]) {
      await user.click(row(name))
      const action = within(screen.getByRole('region', { name: '动作' }))
      expect(await action.findByText(label)).toBeVisible()
      if (target) expect(action.getByText(target)).toBeVisible()
      await user.click(screen.getByRole('button', { name: /返回 Trigger 列表/ }))
    }
    await user.click(row('post-agent'))
    const message = screen.getByRole('region', { name: '动作' })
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

  it('shows the configured condition, materials and manager without merging Task prompts', async () => {
    mockReads(() => json({ revision: 'original', items: [item(0, definition('full-review', call('plan', {
      manager_task_id: 'manager', dock_id: 'review-dock', input: '  review\r\n\tquestion  ',
      file_inputs: [{ id: 'brief', dock_id: 'source-dock', path: 'docs/brief.md' }, { id: 'chart', dock_id: 'plot-dock', path: 'daily/chart.csv' }],
    }), {
      condition: { type: 'cron', expression: '5 8 1 * *', time_zone: 'Asia/Shanghai' },
    }))] }))
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await user.click(await screen.findByRole('button', { name: 'full-review' }))
    await screen.findByText('Map：Submission flow')
    const detail = screen.getByRole('region', { name: 'full-review' })
    expect(within(detail).getByRole('heading', { name: 'full-review' })).toHaveFocus()
    const condition = within(detail).getByRole('region', { name: '触发条件' })
    expect(condition).toHaveTextContent('5 8 1 * *')
    expect(condition).toHaveTextContent('Asia/Shanghai')
    const action = within(detail).getByRole('region', { name: '动作' })
    expect(action).toHaveTextContent('Lead review')
    expect(action).toHaveTextContent('review-dock')
    expect(action).toHaveTextContent(/文件输入 brief.*source-dock.*docs\/brief.md.*文件输入 chart.*plot-dock.*daily\/chart.csv/)
    expect(within(action).getByLabelText('本次要求').textContent).toBe('  review\r\n\tquestion  ')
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
    for (const name of ['Unbound Bot', 'Ambiguous Bot', 'Former Task Bot', 'Plan Bot', 'Manager Bot']) {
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

  it.each([
    { input: '  新名称  ', title: '新名称', fields: { name: '新名称' } },
    { input: '   ', title: 'second', fields: {} },
  ])('keeps the selected same-name rule after changing its name to "$input"', async ({ input, title, fields }) => {
    const first = item(0, definition('first', call('daily'), { name: '同名' }))
    const second = definition('second', call('audit'))
    const saved = { ...second, ...fields }
    const save = vi.fn(() => json({ revision: 'saved', items: [first, item(1, saved)] }))
    mockReads(() => json({ revision: 'original', items: [first, item(1, { ...second, name: ' 同名 ' })] }), {}, {
      '/api/triggers/save': save,
    })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await user.click((await screen.findAllByRole('button', { name: '同名' }))[1])
    expect(screen.getByText('second')).toBeVisible()
    await user.click(row('编辑规则'))
    expect(screen.queryByRole('button', { name: '删除规则' })).not.toBeInTheDocument()
    const name = screen.getByRole('textbox', { name: '规则名称' })
    expect(name).toHaveValue('同名')
    await user.clear(name)
    await user.type(name, input)
    await user.click(row('保存规则'))
    expect(await screen.findByRole('heading', { name: title })).toHaveFocus()
    expect(save).toHaveBeenCalledWith({ revision: 'original', index: 1, definition: saved })
    await user.click(row('← 返回 Trigger 列表'))
    expect(row(title)).toHaveFocus()
    await user.click(row('同名'))
    expect(await screen.findByText('Bot：Daily Bot')).toBeVisible()
  })

  it('keeps an invalid rule selected on delete failure and focuses the remaining row after retry', async () => {
    const keep = item(0, definition('keep', call('daily')))
    const broken = item(1, { id: 'broken', name: '故障规则' }, '缺少动作')
    const remove = vi.fn(() => json({ revision: 'deleted', items: [keep] }))
      .mockImplementationOnce(() => json({ message: '配置已变更' }, 409))
    const confirm = vi.fn(() => true).mockReturnValueOnce(false)
    vi.stubGlobal('confirm', confirm)
    mockReads(() => json({ revision: 'original', items: [keep, broken] }), {}, { '/api/triggers/delete': remove })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await user.click(await screen.findByRole('button', { name: '故障规则' }))
    await user.click(row('删除规则'))
    expect(confirm).toHaveBeenCalledWith(expect.stringMatching(/故障规则.*broken/))
    expect(remove).not.toHaveBeenCalled()
    await user.click(row('删除规则'))
    expect(await screen.findByText('配置已变更')).toBeVisible()
    expect(screen.getByRole('heading', { name: '故障规则' })).toBeVisible()
    expect(screen.getByLabelText('原始定义')).toHaveTextContent('broken')
    expect(remove).toHaveBeenCalledWith({ revision: 'original', index: 1 })
    await user.click(row('删除规则'))
    expect(await screen.findByRole('button', { name: 'keep' })).toHaveFocus()
    expect(screen.queryByRole('button', { name: '故障规则' })).not.toBeInTheDocument()
  })

  it('saves only enabled at the source index, blocks pending writes and keeps the last confirmed state on conflict', async () => {
    const user = userEvent.setup()
    const scheduled = item(0, definition('weekly', call('daily'), { condition: { type: 'cron', expression: '0 9 * * 1', time_zone: 'UTC' } }))
    const rule = definition('startup', call('daily', { input: '  keep this  ', task_launch: { sendInitialMessage: false } }), { name: '启动助手' })
    const disabled = { ...rule, enabled: false }
    let finish!: (response: Response) => void
    const save = vi.fn((_body: unknown) => Promise.resolve(json({ message: '配置已变更' }, 409)))
      .mockImplementationOnce(() => new Promise<Response>(resolve => { finish = resolve }))
    mockReads(() => json({ revision: 'one', items: [scheduled, item(1, rule)] }), {}, { '/api/triggers/save': save })
    render(<TriggerPanel active />)
    const toggle = await screen.findByRole('switch', { name: '启动助手' })
    await user.click(toggle)
    expect(save).toHaveBeenCalledWith({ revision: 'one', index: 1, definition: disabled })
    expect(toggle).toBeDisabled()
    expect(screen.getByRole('switch', { name: 'weekly' })).toBeDisabled()
    await user.click(toggle)
    expect(save).toHaveBeenCalledTimes(1)
    await act(async () => finish(json({ revision: 'two', items: [scheduled, item(1, disabled)] })))
    expect(toggle).not.toBeChecked()
    await user.click(toggle)
    expect(await screen.findByRole('alert')).toHaveTextContent('配置已变更')
    expect(save).toHaveBeenLastCalledWith({ revision: 'two', index: 1, definition: rule })
    expect(toggle).toBeEnabled()
    expect(toggle).not.toBeChecked()
    expect(row('启动助手')).toBeVisible()
  })

  it('shows configured wall time but expires at the actual instant without changing enabled', async () => {
    vi.useFakeTimers({ now: Date.parse('2030-01-01T01:29:59Z') })
    try {
      const condition = { type: 'once', at: '2030-01-01T09:30:00+08:00' }
      mockReads(() => json({ revision: 'one', items: [item(0, definition('reminder', call('daily'), { condition }))] }))
      await act(async () => { render(<TriggerPanel active />) })
      expect(row('reminder')).toHaveTextContent('2030年1月1日 09:30')
      expect(screen.queryByText('已过期')).not.toBeInTheDocument()
      await act(async () => { await vi.advanceTimersByTimeAsync(1000) })
      expect(row('reminder')).toHaveTextContent('已过期')
      expect(screen.getByRole('switch', { name: 'reminder' })).toBeChecked()
    } finally { vi.useRealTimers() }
  })

  it('changes the displayed document only after reload succeeds', async () => {
    const message = { type: 'send_message', target: { type: 'current_chief' }, input: 'Original note' }
    const rule = definition('message', message)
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

  it.each([{ type: 'current_chief' }, { type: 'agent', agent_id: 'agent-123' }])('saves message text without changing its target %j', async target => {
    const original = '  Original\r\n\tnote  '
    const rule = definition('message-edit', { type: 'send_message', target, input: original })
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
    const rule = definition('change-action', { type: 'send_message', target: { type: 'current_chief' }, input: 'old message' })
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
    expect(within(screen.getByRole('region', { name: '动作' })).getByLabelText('初始输入')).toHaveTextContent('Chief Bot input')
  })

  it.each([
    { botId: 'daily', launch: { harness: 'omp', suite: null, skill: 'configured-skill', model: 'default' } },
    { botId: 'ordinary', launch: { harness: 'pi-durable', model: 'configured-model' } },
    { botId: 'chief', launch: { harness: 'pi-durable', model: 'configured-model' } },
  ])('AH19 roundtrips launch-only mode for $botId without losing configured message fields', async ({ botId, launch }) => {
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
    expect(within(screen.getByRole('region', { name: '动作' })).getByText('仅启动')).toBeVisible()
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
    await user.click(await screen.findByRole('button', { name: 'map-readable' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('读取 Task 失败。')
    expect(screen.getByText('Map：Submission flow')).toBeVisible()
    await user.click(row('← 返回 Trigger 列表'))
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
    await user.click(row('still-readable'))
    expect(await screen.findByText('Task：write（不可用）')).toBeVisible()
    expect(screen.getByLabelText('初始输入').textContent).toBe('copy this')
    expect(screen.getByLabelText('原始定义').textContent).toContain('"bot_id": "daily"')
  })

  it('shows the configured Bot ID and preserves raw details when the Bot catalog is unreadable', async () => {
    mockReads(() => json({ revision: 'original', items: [item(0, definition('no-catalog', call('daily')), 'configured diagnostic')] }), {
      '/api/scheduler/bots': () => json({ message: '读取 Bot 失败。' }, 500),
    })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await user.click(await screen.findByRole('button', { name: 'no-catalog' }))
    expect(await screen.findByText('读取 Bot 失败。')).toBeVisible()
    expect(screen.getByText('Bot：daily（不可用）')).toBeVisible()
    expect(screen.getByLabelText('原始定义').textContent).toContain('"bot_id": "daily"')
  })
})
