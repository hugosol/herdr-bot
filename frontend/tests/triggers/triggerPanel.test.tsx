import { act, fireEvent, render, screen, within } from '@testing-library/react'
import userEvent, { type UserEvent } from '@testing-library/user-event'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { TriggerPanel } from '../../src/triggers/TriggerPanel'

const json = (value: unknown, status = 200) => new Response(JSON.stringify(value), { status })
const item = (index: number, definition: unknown, error: string | null = null) => ({ index, definition, error })
const bot = (id: string, name: string, binding: object) => ({ id, name, visible: true, when: '', description: '', input_rule: '', output_rule: '', ...binding })
const task = (id: string, name: string, taskType: 'normal' | 'manager' | 'chief') => ({
  id, name, taskType, harness: taskType === 'normal' ? 'omp' : 'pi-durable', model: 'default', thinking: 'default', skill: null, prompt: 'TASK FIXED PROMPT',
})
const startup = { type: 'startup' }
const once = { type: 'once', at: '2099-10-04T09:30:00+08:00' }
const dailyLaunch = { harness: 'omp', suite: null, model: 'default', thinking: 'default', skill: null, prompt: 'TASK FIXED PROMPT' }
const daily = { type: 'task', task_id: 'write', launch: dailyLaunch }
const plan = { type: 'map', map_file: 'plan.json', manager_task_id: 'manager' }
const audit = { type: 'script', script: 'tools/audit.ts' }
const call = (bot_id: string, snapshot: object) => ({ type: 'call_bot', bot_id, snapshot: { dock_id: 'work', input: '', file_inputs: [], ...snapshot } })
const definition = (id: string, action: unknown, extra: object = {}) => ({ id, enabled: true, condition: startup, action, ...extra })
const message = (id: string, input: string) => definition(id, { type: 'send_message', input }, { condition: once })

function mockReads(triggers: () => Response | Promise<Response>, overrides: Record<string, () => Response> = {}, writes: Record<string, (body: unknown) => Response | Promise<Response>> = {}) {
  const routes: Record<string, () => Response | Promise<Response>> = {
    '/api/triggers': triggers,
    '/api/scheduler/bots': () => json({ bots: [
      bot('daily', 'Daily Bot', { task_id: 'write', visible: false }), bot('other', 'Other Task Bot', { task_id: 'other-task' }),
      bot('ordinary', 'Ordinary durable Bot', { task_id: 'ordinary-task' }), bot('manager-bot', 'Manager Bot', { task_id: 'manager' }),
      bot('chief', 'Chief Bot', { task_id: 'chief-task' }), bot('plan', 'Plan Bot', { map_file: 'plan.json' }),
      bot('audit', 'Audit Bot', { script: 'tools/audit.ts' }), bot('lost-task', 'Former Task Bot', { task_id: 'deleted-task' }),
      bot('lost-map', 'Former Map Bot', { map_file: 'deleted.json' }), bot('unbound', 'Unbound Bot', {}),
      bot('ambiguous', 'Ambiguous Bot', { task_id: 'write', script: 'tools/audit.ts' }),
    ] }),
    '/api/tasks': () => json({ tasks: [
      { ...task('write', 'Write report', 'normal'), defaultDock: 'work' },
      { ...task('other-task', 'Other task', 'normal'), prompt: 'OTHER TASK DEFAULT' },
      { ...task('ordinary-task', 'Durable worker', 'normal'), harness: 'pi-durable', defaultDock: 'materials' },
      task('chief-task', 'Coordinate work', 'chief'), task('manager', 'Lead review', 'manager'),
    ], options: { harnesses: ['omp', 'pi-durable'], models: ['default', 'durable-model'],
      thinking: { omp: { default: [] }, 'pi-durable': { default: [], 'durable-model': ['high'] } }, skills: [], suites: [] } }),
    '/api/scheduler/maps': () => json({ files: ['plan.json'], titles: { 'plan.json': 'Submission flow' } }),
    '/api/scheduler/maps/plan.json': () => json({ title: 'Submission flow', description: '', nodes: {}, variables: [{ id: 'document' }], inputs: { brief: { variable: 'document', mode: 'file', required: true } } }),
    '/api/docks': () => json({ docks: [{ id: 'work', path: 'C:/work' }, { id: 'materials', path: 'C:/materials' }] }),
    ...overrides,
  }
  vi.stubGlobal('fetch', vi.fn(async (url: string, init?: RequestInit) => {
    if (init?.method === 'POST' && writes[url]) return writes[url](JSON.parse(String(init.body)))
    if (routes[url] && (!init?.method || init.method === 'GET')) return routes[url]()
    throw new Error('Unexpected request: ' + (init?.method ?? 'GET') + ' ' + url)
  }))
}

function saved(body: unknown) {
  if (typeof body !== 'object' || !body || !('definition' in body)) throw new Error('Missing saved definition')
  return json({ revision: 'saved', items: [item(0, body.definition)] })
}

afterEach(() => vi.unstubAllGlobals())

const button = (name: string | RegExp) => screen.getByRole('button', { name })
const back = /返回 Trigger 列表/
const chief = '向当前 chief 发送消息'

async function edit(user: UserEvent, name: string) {
  await user.click(await screen.findByRole('button', { name }))
  await user.click(button('编辑规则'))
  expect(screen.getByRole('heading', { name: '编辑 Trigger' })).toHaveFocus()
}

describe('Trigger panel', () => {
  it('protects changed drafts on cancel or back without writing and restores the creation entry', async () => {
    const saves = vi.fn(saved)
    const confirm = vi.fn(() => true)
    vi.stubGlobal('confirm', confirm)
    mockReads(() => json({ revision: 'empty', items: [] }), {}, { '/api/triggers/save': saves })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await screen.findByText('没有配置 Trigger。')
    for (const exit of ['取消编辑', back]) {
      await user.click(button('新增 Trigger'))
      expect(screen.getByRole('heading', { name: '新增 Trigger' })).toHaveFocus()
      expect(screen.getByLabelText('启用规则')).not.toBeChecked()
      expect(button('服务启动')).toHaveAttribute('aria-pressed', 'true')
      expect(button('调用 Bot')).toHaveAttribute('aria-pressed', 'true')
      expect(button(chief)).toBeDisabled()
      expect(button('保存规则')).toBeDisabled()
      expect(screen.queryByText('没有配置 Trigger。')).not.toBeInTheDocument()
      await user.click(button('定时触发'))
      await user.click(button(chief))
      await user.type(screen.getByLabelText('消息正文'), 'discard this')
      confirm.mockReturnValueOnce(false)
      await user.click(button(exit))
      expect(screen.getByLabelText('消息正文')).toHaveValue('discard this')
      await user.click(button(exit))
      expect(screen.getByText('没有配置 Trigger。')).toBeVisible()
      expect(button('新增 Trigger')).toHaveFocus()
    }
    expect(saves).not.toHaveBeenCalled()
  })

  it('saves an ordinary pi-durable startup Trigger with its Dock and model, and no role or Herdr options', async () => {
    const save = vi.fn(saved)
    mockReads(() => json({ revision: 'empty', items: [] }), {}, { '/api/triggers/save': save })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await screen.findByText('没有配置 Trigger。')
    await user.click(button('新增 Trigger'))
    const id = screen.getByText(/^trigger-[0-9-]+$/).textContent!
    await user.click(screen.getByLabelText('启用规则'))
    await user.click(button('Task'))
    await user.selectOptions(await screen.findByLabelText('Bot'), 'ordinary')
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
    expect(button('启动并发送')).toHaveAttribute('aria-pressed', 'true')
    expect(screen.getByLabelText('Dock')).toHaveValue('materials')
    expect(screen.getByLabelText('Task 固定指示')).not.toBeVisible()
    await user.click(screen.getByText('高级配置'))
    expect(screen.queryByLabelText('Suite')).not.toBeInTheDocument()
    expect(screen.queryByLabelText('初始 Skill')).not.toBeInTheDocument()
    await user.selectOptions(screen.getByLabelText('model'), 'durable-model')
    await user.selectOptions(screen.getByLabelText('thinking'), 'high')
    await user.clear(screen.getByLabelText('Task 固定指示'))
    await user.type(screen.getByLabelText('Task 固定指示'), 'saved prompt')
    await user.type(screen.getByLabelText('初始输入'), 'first request')
    expect(save).not.toHaveBeenCalled()
    await user.click(button('保存规则'))
    await screen.findByText('规则已保存并生效。')
    expect(save).toHaveBeenCalledWith({ revision: 'empty', definition: { id, enabled: true, condition: startup,
      action: call('ordinary', { type: 'task', task_id: 'ordinary-task', dock_id: 'materials', input: 'first request', launch: {
        harness: 'pi-durable', model: 'durable-model', thinking: 'high', prompt: 'saved prompt',
      } }),
    } })
    expect(screen.getByText('first request')).toBeVisible()
    expect(screen.getByText('saved prompt')).not.toBeVisible()
    await user.click(screen.getByText('详细发起配置'))
    expect(screen.getByText('saved prompt')).toBeVisible()
  })

  it('creates an inline snapshot, retains validation failures and edits the saved rule instead of appending again', async () => {
    const existing = message('existing', 'keep')
    const saves: { revision: string; index?: number; definition: typeof existing }[] = []
    mockReads(() => json({ revision: 'original', items: [item(0, existing)] }), {}, {
      '/api/triggers/save': body => {
        const request = body as typeof saves[number]
        saves.push(request)
        if (saves.length === 1) return json({ message: '条件无效' }, 400)
        return json({ revision: 'saved', items: [item(0, existing), item(1, request.definition)] })
      },
    })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await screen.findByRole('button', { name: 'existing' })
    await user.click(button('新增 Trigger'))
    const id = screen.getByText(/^trigger-[0-9-]+$/).textContent!
    await user.click(button('Task'))
    const target = await screen.findByLabelText('Bot')
    expect(target).toHaveValue('')
    expect(button('保存规则')).toBeDisabled()
    await user.selectOptions(target, 'daily')
    await user.type(screen.getByLabelText('初始输入'), 'new snapshot')
    await user.click(button('定时触发'))
    await user.click(button('手动编辑'))
    const expression = screen.getByLabelText('Cron 表达式')
    await user.clear(expression)
    await user.type(expression, '*/7 * * * *')
    await user.click(button('保存规则'))
    expect(await screen.findByRole('alert')).toHaveTextContent('条件无效')
    expect(expression).toHaveValue('*/7 * * * *')
    expect(screen.getByLabelText('初始输入')).toHaveValue('new snapshot')
    await user.clear(expression)
    await user.type(expression, '0 9 * * 1')
    fireEvent.change(screen.getByLabelText('IANA 时区'), { target: { value: 'UTC' } })
    await user.click(button('保存规则'))
    await screen.findByText('规则已保存并生效。')
    expect(saves[1]).toEqual({ revision: 'original', definition: { id, enabled: false,
      condition: { type: 'cron', expression: '0 9 * * 1', time_zone: 'UTC' },
      action: call('daily', { ...daily, input: 'new snapshot' }),
    } })
    expect(saves[1]).not.toHaveProperty('index')
    expect(screen.getByRole('heading', { level: 2 })).toHaveTextContent(id)
    await user.click(button('编辑规则'))
    await user.click(screen.getByLabelText('启用规则'))
    await screen.findByLabelText('Bot')
    await user.click(button('保存规则'))
    await screen.findByText('规则已保存并生效。')
    expect(saves[2]).toEqual({ revision: 'saved', index: 1, definition: { ...saves[1].definition, enabled: true } })
  })

  it('groups rules by condition in source order while details resolve the snapshot rather than the current Bot binding', async () => {
    mockReads(() => json({ revision: 'original', items: [
      item(0, definition('startup-report', call('daily', daily))),
      item(1, definition('weekly-review', call('plan', plan), { enabled: false, condition: { type: 'cron', expression: '15 6 * * MON', time_zone: 'America/New_York' } })),
      item(2, definition('audit-script', call('audit', audit), { condition: once })),
      item(3, message('post-chief', 'hi')),
      item(4, definition('unknown-bot', call('deleted-bot', daily))),
      item(5, definition('unknown-task', call('lost-task', { ...daily, task_id: 'deleted-task' }))),
      item(6, definition('unknown-map', call('lost-map', { ...plan, map_file: 'deleted.json' }))),
      item(7, definition('invalid-cron', call('daily', daily), { condition: { type: 'cron', expression: false, time_zone: 'UTC' } }), 'invalid-condition-fields'),
      item(8, null, 'invalid-trigger-fields'),
      item(9, definition('rebound', call('daily', plan))),
    ] }))
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    expect(button('重新加载规则')).toBeVisible()
    const catalog = await screen.findByRole('region', { name: 'Trigger 列表' })
    const lists = within(catalog).getAllByRole('list')
    expect(lists.map(list => within(list).getAllByRole('button').map(button => button.textContent))).toEqual([
      ['startup-report', 'unknown-bot', 'unknown-task', 'unknown-map', 'rebound'],
      ['weekly-review每周一 06:15'], ['audit-script2099年10月4日 09:30', 'post-chief2099年10月4日 09:30'], ['invalid-cron配置无效', '配置项 9配置无效'],
    ])
    expect(screen.getByRole('switch', { name: 'startup-report' })).toBeChecked()
    expect(screen.getByRole('switch', { name: 'weekly-review' })).not.toBeChecked()
    expect(within(lists[3]).queryByRole('switch')).not.toBeInTheDocument()
    expect(catalog).not.toHaveTextContent(/Daily Bot|当前 chief|America\/New_York/)
    for (const [name, label, target] of [
      ['startup-report', 'Daily Bot', 'Write report'], ['weekly-review', 'Plan Bot', 'Submission flow'],
      ['audit-script', 'Audit Bot', 'tools/audit.ts'], ['post-chief', chief, 'hi'], ['rebound', 'Daily Bot', 'Submission flow'],
      ['unknown-bot', 'deleted-bot（不可用）', 'Write report'], ['unknown-task', 'Former Task Bot', 'deleted-task（不可用）'],
      ['unknown-map', 'Former Map Bot', 'deleted.json（不可用）'],
    ]) {
      await user.click(button(name))
      const action = within(screen.getByRole('region', { name: '动作' }))
      expect(await action.findByText(label)).toBeVisible()
      expect(await action.findByText(target)).toBeVisible()
      await user.click(button(back))
      expect(button(name)).toHaveFocus()
    }
    for (const name of ['invalid-cron', '配置项 9']) {
      await user.click(button(name))
      const detail = screen.getByRole('region', { name })
      expect(within(detail).getByRole('alert')).toHaveTextContent(/^配置无效$/)
      expect(detail).not.toHaveTextContent(/invalid-condition-fields|invalid-trigger-fields|expression|原始定义|调用 Bot/)
      expect(within(detail).queryByRole('switch')).not.toBeInTheDocument()
      expect(within(detail).queryByRole('button', { name: '编辑规则' })).not.toBeInTheDocument()
      await user.click(button(back))
    }
  })

  it('shows wall time and Map materials up front, disclosing the manager separately without its Task prompt', async () => {
    const input = '  review\r\n\tquestion  '
    mockReads(() => json({ revision: 'original', items: [item(0, definition('full-review', call('plan', {
      ...plan, dock_id: 'review-dock', input,
      file_inputs: [{ id: 'brief', dock_id: 'source-dock', path: 'docs/brief.md' }, { id: 'chart', dock_id: 'plot-dock', path: 'daily/chart.csv' }],
    }), { condition: { type: 'cron', expression: '5 8 1 * *', time_zone: 'Asia/Shanghai' } }))] }))
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await user.click(await screen.findByRole('button', { name: 'full-review' }))
    await screen.findByText('Submission flow')
    expect(screen.getByRole('heading', { name: 'full-review' })).toHaveFocus()
    const condition = screen.getByRole('region', { name: '触发条件' })
    expect(condition).toHaveTextContent('每月 1 日 08:05')
    expect(condition).toHaveTextContent('Asia/Shanghai')
    expect(condition).not.toHaveTextContent('5 8 1 * *')
    const action = screen.getByRole('region', { name: '动作' })
    expect(action).toHaveTextContent(/文件输入 brief.*source-dock.*docs\/brief.md.*文件输入 chart.*plot-dock.*daily\/chart.csv/)
    expect(within(action).getByText('review question').textContent).toBe(input)
    expect(screen.getByText('Lead review')).not.toBeVisible()
    await user.click(screen.getByText('详细发起配置'))
    expect(screen.getByText('Lead review')).toBeVisible()
    expect(screen.getByText('review-dock')).toBeVisible()
    expect(action).not.toHaveTextContent('TASK FIXED PROMPT')
  })

  it('AH19 asks before discarding a snapshot, initializes a fresh selection, and resets even the Bot type', async () => {
    const legacy = { id: 'legacy', dock_id: 'materials', path: 'legacy.txt' }
    const rule = definition('editable', call('daily', { ...daily, file_inputs: [legacy] }))
    const save = vi.fn(saved)
    const confirm = vi.fn(() => true)
    vi.stubGlobal('confirm', confirm)
    mockReads(() => json({ revision: 'original', items: [item(0, rule)] }), {}, { '/api/triggers/save': save })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await edit(user, 'editable')
    const target = await screen.findByLabelText('Bot')
    expect(screen.queryByLabelText(/快捷标题|Agent 名称|Herdr Workspace/)).not.toBeInTheDocument()
    expect(screen.getByText('legacy.txt')).toBeVisible()
    for (const name of ['Unbound Bot', 'Ambiguous Bot', 'Former Task Bot', 'Plan Bot', 'Manager Bot']) {
      expect(screen.queryByRole('option', { name })).not.toBeInTheDocument()
    }
    await user.click(screen.getByText('高级配置'))
    await user.clear(screen.getByLabelText('Task 固定指示'))
    await user.type(screen.getByLabelText('初始输入'), 'keep me')
    confirm.mockReturnValueOnce(false)
    await user.selectOptions(target, 'other')
    expect(target).toHaveValue('daily')
    expect(screen.getByLabelText('Task 固定指示')).toHaveValue('')
    expect(screen.getByLabelText('初始输入')).toHaveValue('keep me')
    await user.selectOptions(target, 'other')
    expect(screen.getByLabelText('Dock')).toHaveValue('')
    expect(screen.getByLabelText('初始输入')).toHaveValue('')
    expect(screen.queryByText('legacy.txt')).not.toBeInTheDocument()
    await user.click(screen.getByText('高级配置'))
    expect(screen.getByLabelText('Task 固定指示')).toHaveValue('OTHER TASK DEFAULT')
    await user.click(button('Map'))
    expect(screen.getByLabelText('Bot')).toHaveValue('')
    expect(screen.queryByLabelText('Task 固定指示')).not.toBeInTheDocument()
    expect(screen.queryByRole('option', { name: 'Former Map Bot' })).not.toBeInTheDocument()
    await user.selectOptions(screen.getByLabelText('Bot'), 'plan')
    expect(await screen.findByLabelText('本次要求')).toHaveValue('')
    expect(screen.queryByRole('button', { name: '仅启动' })).not.toBeInTheDocument()
    await user.click(button('Task'))
    await user.selectOptions(screen.getByLabelText('Bot'), 'daily')
    await user.type(screen.getByLabelText('初始输入'), 'discard')
    confirm.mockReturnValueOnce(false)
    await user.click(button('重置动作'))
    expect(screen.getByLabelText('初始输入')).toHaveValue('discard')
    await user.click(button('重置动作'))
    expect(screen.queryByLabelText('Bot')).not.toBeInTheDocument()
    expect(button('Task')).toHaveAttribute('aria-pressed', 'false')
    expect(button('保存规则')).toBeDisabled()
    await user.click(button('Task'))
    await user.selectOptions(screen.getByLabelText('Bot'), 'daily')
    expect(screen.getByLabelText('Dock')).toHaveValue('work')
    expect(screen.getByLabelText('初始输入')).toHaveValue('')
    await user.click(screen.getByText('高级配置'))
    expect(screen.getByLabelText('Task 固定指示')).toHaveValue('TASK FIXED PROMPT')
    expect(save).not.toHaveBeenCalled()
    await user.clear(screen.getByLabelText('Task 固定指示'))
    await user.type(screen.getByLabelText('初始输入'), 'snapshot input')
    await user.click(button('保存规则'))
    await screen.findByText('规则已保存并生效。')
    expect(save).toHaveBeenCalledWith({ revision: 'original', index: 0, definition: {
      ...rule, action: call('daily', { ...daily, input: 'snapshot input', launch: { ...dailyLaunch, prompt: '' } }),
    } })
    await user.click(button('编辑规则'))
    await user.click(await screen.findByText('高级配置'))
    expect(screen.getByLabelText('Task 固定指示')).toHaveValue('')
    expect(screen.getByLabelText('初始输入')).toHaveValue('snapshot input')
  })

  it('preserves the complete snapshot on a name-only edit even if the Bot now targets a script', async () => {
    const action = call('audit', { ...daily, launch: { ...dailyLaunch, prompt: 'saved prompt', sendInitialMessage: true },
      dock_id: 'materials', input: '  original\r\ninput ', file_inputs: [{ id: 'source', dock_id: 'work', path: 'source.md' }] })
    const rule = definition('rebound', action)
    const save = vi.fn(saved)
    mockReads(() => json({ revision: 'original', items: [item(0, rule)] }), {}, { '/api/triggers/save': save })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await edit(user, 'rebound')
    expect(await screen.findByLabelText('Bot')).toHaveValue('audit')
    expect(button('Task')).toHaveAttribute('aria-pressed', 'true')
    expect(screen.getByLabelText('Dock')).toHaveValue('materials')
    await user.click(screen.getByText('高级配置'))
    expect(screen.getByLabelText('Task 固定指示')).toHaveValue('saved prompt')
    await user.type(screen.getByLabelText('规则名称'), 'snapshot')
    await user.click(button('保存规则'))
    await screen.findByText('规则已保存并生效。')
    expect(save).toHaveBeenCalledWith({ revision: 'original', index: 0, definition: { ...rule, name: 'snapshot' } })
    expect(await screen.findByText('Write report')).toBeVisible()
    expect(screen.queryByText('tools/audit.ts')).not.toBeInTheDocument()
  })

  it('saves a Script snapshot with separate input and per-file Dock bindings', async () => {
    const save = vi.fn(saved)
    mockReads(() => json({ revision: 'original', items: [] }), {}, { '/api/triggers/save': save })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await screen.findByText('没有配置 Trigger。')
    await user.click(button('新增 Trigger'))
    await user.click(button('Script'))
    await user.selectOptions(await screen.findByLabelText('Bot'), 'audit')
    expect(screen.queryByRole('button', { name: '仅启动' })).not.toBeInTheDocument()
    await user.selectOptions(screen.getByLabelText('Dock'), 'work')
    await user.type(screen.getByLabelText('初始输入'), '  audit  ')
    await user.click(button('添加文件'))
    await user.type(screen.getByLabelText('名称'), 'brief')
    await user.selectOptions(screen.getByLabelText('文件 Dock'), 'materials')
    await user.type(screen.getByLabelText('相对路径'), 'docs/brief.md')
    await user.click(button('保存规则'))
    await screen.findByText('规则已保存并生效。')
    expect(save).toHaveBeenCalledWith({ revision: 'original', definition: { id: expect.any(String), enabled: false, condition: startup,
      action: call('audit', { ...audit, input: '  audit  ', file_inputs: [{ id: 'brief', dock_id: 'materials', path: 'docs/brief.md' }] }),
    } })
    expect(screen.getByText('tools/audit.ts')).toBeVisible()
    await user.click(screen.getByText('详细发起配置'))
    expect(screen.getByText('docs/brief.md')).toBeVisible()
  })

  it('keeps the saved Map despite rebinding, handles obsolete materials and retains the draft after save validation', async () => {
    const brief = { id: 'brief', dock_id: 'materials', path: 'reports/brief.txt' }
    const obsolete = { id: 'old', dock_id: 'materials', path: 'old.txt' }
    const rule = definition('uses-map', call('plan', { ...plan, input: 'original brief', file_inputs: [brief, obsolete], parameters: { new: 'old text' } }))
    const save = vi.fn(saved).mockImplementationOnce(() => json({ message: '文件输入 new 不可读' }, 422))
    mockReads(() => json({ revision: 'original', items: [item(0, rule)] }), {
      '/api/scheduler/bots': () => json({ bots: [bot('plan', 'Rebound Map', { map_file: 'next.json' })] }),
      '/api/scheduler/maps': () => json({ files: ['plan.json', 'next.json'] }),
      '/api/scheduler/maps/plan.json': () => json({ title: 'Original Map', description: '', nodes: {}, variables: [{ id: 'note' }, { id: 'document' }],
        default_dock: 'materials', default_manager_task_id: 'different', inputs: {
          brief: { variable: 'note', mode: 'file', required: true }, new: { variable: 'document', mode: 'file', required: true },
        } }),
    }, { '/api/triggers/save': save })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await edit(user, 'uses-map')
    const path = await screen.findByLabelText('文件输入 new（必需）')
    expect(path).toHaveValue('')
    await user.click(screen.getByText('高级配置'))
    expect(screen.getByLabelText('管理者 Task')).toHaveValue('manager')
    expect(screen.getByLabelText('管理者 Dock')).toHaveValue('work')
    expect(screen.getByLabelText('本次要求')).toHaveValue('original brief')
    expect(screen.getByLabelText('文件输入 brief（必需）')).toHaveValue('reports/brief.txt')
    expect(screen.getByLabelText('文件 brief 的 Dock')).toHaveValue('materials')
    expect(screen.getByText('old.txt')).toBeVisible()
    await user.click(button('移除 old'))
    expect(screen.getByText(/old text/)).toBeVisible()
    await user.click(button('移除文本 new'))
    await user.type(path, 'missing.txt')
    await user.click(button('保存规则'))
    expect(await screen.findByRole('alert')).toHaveTextContent('文件输入 new 不可读')
    expect(path).toHaveValue('missing.txt')
    await user.clear(path)
    await user.type(path, 'report.txt')
    await user.click(button('保存规则'))
    expect(await screen.findByText('original brief')).toBeVisible()
    expect(save).toHaveBeenLastCalledWith({ revision: 'original', index: 0, definition: { ...rule, action: call('plan', {
      ...plan, input: 'original brief', parameters: {}, file_inputs: [brief, { id: 'new', dock_id: 'work', path: 'report.txt' }],
    }) } })
  })

  it('prefills a newly selected Map from its defaults and saves the chosen manager Dock', async () => {
    const save = vi.fn(saved)
    mockReads(() => json({ revision: 'original', items: [] }), {
      '/api/scheduler/maps/plan.json': () => json({ title: 'Submission flow', description: '', nodes: {},
        variables: [], default_manager_task_id: 'manager', default_dock: 'materials' }),
    }, { '/api/triggers/save': save })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await screen.findByText('没有配置 Trigger。')
    await user.click(button('新增 Trigger'))
    await user.click(button('Map'))
    await user.selectOptions(await screen.findByLabelText('Bot'), 'plan')
    const dock = await screen.findByLabelText('管理者 Dock')
    expect(dock).not.toBeVisible()
    await user.click(screen.getByText('高级配置'))
    expect(screen.getByLabelText('管理者 Task')).toHaveValue('manager')
    expect(dock).toHaveValue('materials')
    await user.selectOptions(dock, 'work')
    await user.click(button('保存规则'))
    await screen.findByText('规则已保存并生效。')
    expect(save).toHaveBeenCalledWith({ revision: 'original', definition: {
      id: expect.any(String), enabled: false, condition: startup, action: call('plan', plan),
    } })
  })

  it('sends generic Map parameters separate from the saved Run requirements', async () => {
    const file = 'github-repository-exploration.json'
    const snapshot = { ...plan, map_file: file, input: 'Review the workflow', parameters: { notes: '' } }
    const rule = definition('repo-review', call('repo', snapshot))
    const save = vi.fn(saved)
    mockReads(() => json({ revision: 'original', items: [item(0, rule)] }), {
      '/api/scheduler/bots': () => json({ bots: [bot('repo', 'Repo Map', { map_file: file })] }),
      '/api/scheduler/maps': () => json({ files: [file] }),
      ['/api/scheduler/maps/' + file]: () => json({ title: 'Repo Map', description: '', nodes: {},
        variables: [{ id: 'repo', description: '仓库链接' }, { id: 'folder' }, { id: 'note' }], inputs: {
          github_url: { variable: 'repo', mode: 'text', required: true },
          parent_directory: { variable: 'folder', mode: 'text', required: true },
          notes: { variable: 'note', mode: 'text', required: false },
        } }),
    }, { '/api/triggers/save': save })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await edit(user, 'repo-review')
    await user.type(await screen.findByRole('textbox', { name: /github_url.*仓库链接/ }), 'https://github.com/example/repo')
    expect(button('不提供 notes')).toBeVisible()
    await user.type(screen.getByLabelText(/parent_directory/), 'D:/repos')
    await user.click(button('保存规则'))
    expect(await screen.findByText('https://github.com/example/repo')).toBeVisible()
    expect(save).toHaveBeenCalledWith({ revision: 'original', index: 0, definition: { ...rule, action: call('repo', {
      ...snapshot, parameters: { github_url: 'https://github.com/example/repo', parent_directory: 'D:/repos', notes: '' },
    }) } })
  })

  it.each([
    { input: '  新名称  ', title: '新名称', fields: { name: '新名称' } },
    { input: '   ', title: 'second', fields: {} },
  ])('copies the right ID and keeps the selected same-name rule after changing its name to "$input"', async ({ input, title, fields }) => {
    const first = item(0, definition('first', call('daily', daily), { name: '同名' }))
    const second = definition('second', call('audit', audit))
    const updated = { ...second, ...fields }
    const save = vi.fn(() => json({ revision: 'saved', items: [first, item(1, updated)] }))
    mockReads(() => json({ revision: 'original', items: [first, item(1, { ...second, name: ' 同名 ' })] }), {}, {
      '/api/triggers/save': save,
    })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await user.click((await screen.findAllByRole('button', { name: '同名' }))[1])
    expect(screen.getByText('second')).toBeVisible()
    await user.click(button('复制规则 ID'))
    expect(await navigator.clipboard.readText()).toBe('second')
    await user.click(button('编辑规则'))
    expect(screen.queryByRole('button', { name: '删除规则' })).not.toBeInTheDocument()
    const name = screen.getByRole('textbox', { name: '规则名称' })
    expect(name).toHaveValue('同名')
    await user.clear(name)
    await user.type(name, input)
    await user.click(button('保存规则'))
    expect(await screen.findByRole('heading', { name: title })).toHaveFocus()
    expect(save).toHaveBeenCalledWith({ revision: 'original', index: 1, definition: updated })
    await user.click(button(back))
    expect(button(title)).toHaveFocus()
    await user.click(button('同名'))
    expect(await screen.findByText('Daily Bot')).toBeVisible()
  })

  it('keeps an invalid rule selected on delete failure and focuses the remaining row after retry', async () => {
    const keep = item(0, definition('keep', call('daily', daily)))
    const broken = item(1, { id: 'broken', name: '故障规则' }, '缺少动作')
    const remove = vi.fn(() => json({ revision: 'deleted', items: [keep] }))
      .mockImplementationOnce(() => json({ message: '配置已变更' }, 409))
    const confirm = vi.fn(() => true).mockReturnValueOnce(false)
    vi.stubGlobal('confirm', confirm)
    mockReads(() => json({ revision: 'original', items: [keep, broken] }), {}, { '/api/triggers/delete': remove })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await user.click(await screen.findByRole('button', { name: '故障规则' }))
    await user.click(button('删除规则'))
    expect(confirm).toHaveBeenCalledWith(expect.stringMatching(/故障规则.*broken/))
    expect(remove).not.toHaveBeenCalled()
    await user.click(button('删除规则'))
    expect(await screen.findByText('配置已变更')).toBeVisible()
    expect(screen.getByRole('heading', { name: '故障规则' })).toBeVisible()
    expect(screen.getByText('配置无效')).toBeVisible()
    expect(screen.queryByText('缺少动作')).not.toBeInTheDocument()
    expect(remove).toHaveBeenCalledWith({ revision: 'original', index: 1 })
    await user.click(button('删除规则'))
    expect(await screen.findByRole('button', { name: 'keep' })).toHaveFocus()
    expect(screen.queryByRole('button', { name: '故障规则' })).not.toBeInTheDocument()
  })

  it('saves only enabled at the source index, blocks pending writes and keeps the last confirmed state on conflict', async () => {
    const user = userEvent.setup()
    const scheduled = item(0, definition('weekly', call('daily', daily), { condition: { type: 'cron', expression: '0 9 * * 1', time_zone: 'UTC' } }))
    const rule = definition('startup', call('daily', { ...daily, input: '  keep this  ', launch: { ...dailyLaunch, sendInitialMessage: false } }), { name: '启动助手' })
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
    await user.click(button('启动助手'))
    await user.click(screen.getByRole('switch', { name: '启用规则' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('配置已变更')
    expect(save).toHaveBeenLastCalledWith({ revision: 'two', index: 1, definition: rule })
    expect(screen.getByRole('switch', { name: '启用规则' })).not.toBeChecked()
  })

  it('shows configured wall time but expires at the actual instant without changing enabled', async () => {
    vi.useFakeTimers({ now: Date.parse('2030-01-01T01:29:59Z') })
    try {
      const condition = { type: 'once', at: '2030-01-01T09:30:00+08:00' }
      mockReads(() => json({ revision: 'one', items: [item(0, definition('reminder', call('daily', daily), { condition }))] }))
      await act(async () => { render(<TriggerPanel active />) })
      expect(button('reminder')).toHaveTextContent('2030年1月1日 09:30')
      expect(screen.queryByText('已过期')).not.toBeInTheDocument()
      await act(async () => { await vi.advanceTimersByTimeAsync(1000) })
      expect(button('reminder')).toHaveTextContent('已过期')
      expect(screen.getByRole('switch', { name: 'reminder' })).toBeChecked()
    } finally { vi.useRealTimers() }
  })

  it('changes the displayed document only after a list reload succeeds', async () => {
    const rule = message('message', 'Original note')
    let attempt = 0
    mockReads(() => json({ revision: 'original', items: [item(0, rule)] }), {}, {
      '/api/triggers/reload': () => ++attempt === 1 ? json({ code: 'invalid', message: '加载失败' }, 422)
        : json({ revision: 'next', items: [item(0, message('message', 'New note'))] }),
    })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await edit(user, 'message')
    expect(screen.getByRole('checkbox', { name: '启用规则' })).toBeChecked()
    expect(screen.queryByRole('button', { name: '重新加载规则' })).not.toBeInTheDocument()
    expect(screen.getByRole('textbox', { name: '消息正文' })).toHaveValue('Original note')
    await user.click(button('取消编辑'))
    await user.click(button(back))
    await user.click(button('重新加载规则'))
    expect(await screen.findByText('加载失败')).toBeVisible()
    await user.click(button('message'))
    expect(screen.getByText('Original note')).toBeVisible()
    await user.click(button(back))
    await user.click(button('重新加载规则'))
    expect(await screen.findByText('规则已重新加载。')).toBeVisible()
    await user.click(button('message'))
    expect(screen.getByText('New note')).toBeVisible()
  })

  it('saves only current-chief message text, preserving whitespace and the draft after a conflict', async () => {
    const original = '  Original\r\n\tnote  '
    const rule = message('message-edit', original)
    const save = vi.fn(saved).mockImplementationOnce(() => json({ code: 'conflict', message: '配置已变更' }, 409))
    vi.stubGlobal('confirm', vi.fn(() => true))
    mockReads(() => json({ revision: 'original', items: [item(0, rule)] }), {}, { '/api/triggers/save': save })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await edit(user, 'message-edit')
    expect(button(chief)).toHaveAttribute('aria-pressed', 'true')
    expect(screen.queryByLabelText(/消息目标|Agent ID/)).not.toBeInTheDocument()
    await user.clear(screen.getByLabelText('消息正文'))
    await user.type(screen.getByLabelText('消息正文'), 'discard')
    await user.click(button('取消编辑'))
    expect(save).not.toHaveBeenCalled()
    expect(screen.getByText('Original note').textContent).toBe(original)
    await user.click(button('编辑规则'))
    await user.type(screen.getByLabelText('规则名称'), 'reminder')
    await user.click(button('保存规则'))
    expect(await screen.findByRole('alert')).toHaveTextContent('配置已变更')
    expect(save).toHaveBeenCalledWith({ revision: 'original', index: 0, definition: { ...rule, name: 'reminder' } })
    expect(screen.getByLabelText('规则名称')).toHaveValue('reminder')
    expect(screen.getByLabelText('消息正文')).toHaveValue('  Original\n\tnote  ')
    const updated = '  修改后的正文\n\n保留空行与尾部空格  '
    await user.clear(screen.getByLabelText('消息正文'))
    await user.type(screen.getByLabelText('消息正文'), updated)
    await user.click(button('保存规则'))
    await screen.findByText('规则已保存并生效。')
    expect(save).toHaveBeenLastCalledWith({ revision: 'original', index: 0, definition: { ...message('message-edit', updated), name: 'reminder' } })
    expect(screen.getByText('修改后的正文 保留空行与尾部空格').textContent).toBe(updated)
    await user.click(button('编辑规则'))
    expect(screen.getByLabelText('消息正文')).toHaveValue(updated)
    save.mockImplementationOnce(() => json({ message: '消息正文不能为空' }, 422))
    await user.clear(screen.getByLabelText('消息正文'))
    await user.click(button('保存规则'))
    expect(await screen.findByRole('alert')).toHaveTextContent('消息正文不能为空')
    expect(save).toHaveBeenLastCalledWith({ revision: 'saved', index: 0, definition: { ...message('message-edit', ''), name: 'reminder' } })
    expect(screen.getByLabelText('消息正文')).toHaveValue('')
  })

  it('allows startup only with a Bot and confirms loss of a scheduled message', async () => {
    const rule = message('change-action', 'old message')
    const save = vi.fn(saved)
    const confirm = vi.fn(() => true).mockReturnValueOnce(false)
    vi.stubGlobal('confirm', confirm)
    mockReads(() => json({ revision: 'original', items: [item(0, rule)] }), {}, { '/api/triggers/save': save })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await edit(user, 'change-action')
    await user.type(screen.getByLabelText('消息正文'), ' must not be sent')
    await user.click(button('服务启动'))
    expect(button('单次触发')).toHaveAttribute('aria-pressed', 'true')
    expect(screen.getByLabelText('消息正文')).toHaveValue('old message must not be sent')
    await user.click(button('服务启动'))
    expect(button(chief)).toBeDisabled()
    expect(button('调用 Bot')).toHaveAttribute('aria-pressed', 'true')
    expect(button('保存规则')).toBeDisabled()
    await user.click(button('Task'))
    await user.selectOptions(await screen.findByLabelText('Bot'), 'chief')
    await user.selectOptions(screen.getByLabelText('Dock'), 'work')
    await user.click(screen.getByText('高级配置'))
    expect(screen.getByLabelText('Task 固定指示')).toHaveValue('TASK FIXED PROMPT')
    for (const label of ['Suite', '初始 Skill', 'Herdr Workspace']) expect(screen.queryByLabelText(label)).not.toBeInTheDocument()
    await user.type(screen.getByLabelText('初始输入'), 'Chief Bot input')
    await user.click(button('保存规则'))
    await screen.findByText('规则已保存并生效。')
    expect(save).toHaveBeenCalledWith({ revision: 'original', index: 0, definition: definition('change-action', call('chief', {
      type: 'task', task_id: 'chief-task', input: 'Chief Bot input', launch: {
        harness: 'pi-durable', model: 'default', thinking: 'default', prompt: 'TASK FIXED PROMPT',
      },
    })) })
    expect(screen.getByText('Chief Bot input')).toBeVisible()
  })

  it.each([
    { botId: 'daily', taskId: 'write', launch: { harness: 'omp', suite: null, skill: 'configured-skill', model: 'default' } },
    { botId: 'ordinary', taskId: 'ordinary-task', launch: { harness: 'pi-durable', model: 'configured-model' } },
    { botId: 'chief', taskId: 'chief-task', launch: { harness: 'pi-durable', model: 'configured-model' } },
  ])('AH19 roundtrips launch-only mode for $botId without losing configured message fields', async ({ botId, taskId, launch }) => {
    const file = { id: 'brief', dock_id: 'materials', path: 'brief.txt' }
    const options = { ...launch, thinking: 'default', prompt: '固定指示' }
    const snapshot = { type: 'task', task_id: taskId, input: '已配置输入', file_inputs: [file], launch: options }
    const rule = definition('launch-only', call(botId, snapshot))
    const save = vi.fn(saved)
    mockReads(() => json({ revision: 'original', items: [item(0, rule)] }), {}, { '/api/triggers/save': save })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await edit(user, 'launch-only')
    const field = await screen.findByLabelText('初始输入')
    expect(button('启动并发送')).toHaveAttribute('aria-pressed', 'true')
    expect(field).toHaveValue(snapshot.input)
    await user.type(field, ' / 草稿')
    const input = '已配置输入 / 草稿'
    await user.click(button('仅启动'))
    expect(screen.queryByLabelText('初始 Skill')).not.toBeInTheDocument()
    expect(screen.queryByLabelText('Task 固定指示')).not.toBeInTheDocument()
    expect(screen.queryByLabelText('初始输入')).not.toBeInTheDocument()
    expect(screen.queryByText(file.path)).not.toBeInTheDocument()
    expect(screen.getByLabelText('Dock')).toHaveValue('work')
    await user.click(button('启动并发送'))
    expect(screen.getByLabelText('初始输入')).toHaveValue(input)
    expect(screen.getByText(file.path)).toBeVisible()
    await user.click(button('仅启动'))
    await user.click(button('保存规则'))
    await screen.findByText('规则已保存并生效。')
    const configured = call(botId, { ...snapshot, input, launch: { ...options, sendInitialMessage: false } })
    expect(save).toHaveBeenCalledWith({ revision: 'original', index: 0, definition: { ...rule, action: configured } })
    expect(screen.getByText('仅启动，不发送初始指示')).toBeVisible()
    expect(screen.getByRole('region', { name: '动作' })).not.toHaveTextContent(/已配置输入|固定指示|brief.txt/)
    await user.click(button('编辑规则'))
    await screen.findByLabelText('Bot')
    expect(button('仅启动')).toHaveAttribute('aria-pressed', 'true')
    await user.click(button('启动并发送'))
    await user.click(screen.getByText('高级配置'))
    expect(screen.getByLabelText('Task 固定指示')).toHaveValue('固定指示')
    expect(screen.getByLabelText('初始输入')).toHaveValue(input)
    expect(screen.getByText(file.path)).toBeVisible()
    if (launch.harness === 'omp') expect(screen.getByLabelText('初始 Skill')).toHaveValue('configured-skill')
    await user.click(button('保存规则'))
    await screen.findByText('规则已保存并生效。')
    expect(save).toHaveBeenLastCalledWith({ revision: 'saved', index: 0, definition: { ...rule, action: call(botId, { ...snapshot, input }) } })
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
  ] as const)('shows %s instead of an empty list', async (_, response, error) => {
    mockReads(response)
    render(<TriggerPanel active />)
    expect(await screen.findByRole('alert')).toHaveTextContent(error)
    expect(screen.queryByText('没有配置 Trigger。')).not.toBeInTheDocument()
  })

  it('keeps Trigger definitions available when independent catalog reads fail', async () => {
    mockReads(() => json({ revision: 'original', items: [
      item(0, definition('still-readable', call('daily', { ...daily, input: 'copy this' }))), item(1, definition('map-readable', call('plan', plan))),
    ] }), { '/api/tasks': () => json({ code: 'task-read', message: '读取 Task 失败。' }, 500) })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await user.click(await screen.findByRole('button', { name: 'map-readable' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('读取 Task 失败。')
    expect(screen.getByText('Submission flow')).toBeVisible()
    await user.click(button(back))
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
    await user.click(button('still-readable'))
    expect(await screen.findByText('write（不可用）')).toBeVisible()
    expect(screen.getByText('copy this')).toBeVisible()
  })

  it('shows the configured Bot ID and snapshot target when the Bot catalog is unreadable', async () => {
    mockReads(() => json({ revision: 'original', items: [item(0, definition('no-catalog', call('daily', daily)))] }), {
      '/api/scheduler/bots': () => json({ message: '读取 Bot 失败。' }, 500),
    })
    const user = userEvent.setup()
    render(<TriggerPanel active />)
    await user.click(await screen.findByRole('button', { name: 'no-catalog' }))
    expect(await screen.findByText('读取 Bot 失败。')).toBeVisible()
    expect(screen.getByText('daily（不可用）')).toBeVisible()
    expect(screen.getByText('Write report')).toBeVisible()
  })
})
