import type { TaskOptions, TaskSelection } from '../controllers/taskController'
import { TaskModelControls, changeTaskModel } from './TaskModelControls'

function changeTaskAgent(agent: TaskSelection['agent'], options: TaskOptions): Pick<TaskSelection, 'agent' | 'model' | 'thinking'> {
  const model = agent === 'pi-durable'
    ? options.models.find(model => model !== 'default' && model in (options.thinking[agent] ?? {})) ?? 'default'
    : 'default'
  return { agent, model, thinking: 'default' }
}

export function suiteCompatibility(value: Pick<TaskSelection, 'suite' | 'agent'>, options: TaskOptions) {
  const suite = options.suites?.find(suite => suite.id === value.suite)
  const agentMismatch = suite !== undefined && suite.harness !== value.agent
  let issue: string | null = null
  if (value.suite != null) {
    if (value.agent === 'pi-durable') issue = `pi-durable 不支持 Suite「${value.suite}」；请显式移除该选择。`
    else if (!suite) issue = `Suite「${value.suite}」不存在；请显式修正引用。`
    else if (agentMismatch) issue = `Suite「${value.suite}」不适用于 ${value.agent}；请选择匹配的 Suite 或不选 Suite。`
    else {
      const missing = suite.mcp.filter(id => !options.mcp?.includes(id))
      if (missing.length) issue = `Suite「${value.suite}」的集中 MCP 引用失效：${missing.join('、')}；请显式修正引用。`
    }
  }
  return { suite, agentMismatch, issue }
}

export function skillUnavailable(value: Pick<TaskSelection, 'agent' | 'skill'>, options: TaskOptions): boolean {
  return value.skill !== null && (value.agent === 'pi-durable' || !options.skills.includes(value.skill))
}

type ControlProps = { options: TaskOptions; disabled: boolean; prefix: 'task' | 'chat' | 'trigger' }

export function TaskSelectionControls({ value, options, disabled, prefix, notice, onNotice, onChange, showSkill = true }: ControlProps & {
  value: TaskSelection
  showSkill?: boolean
  notice: string | null
  onNotice: (notice: string | null) => void
  onChange: (patch: Partial<TaskSelection>) => void
}) {
  const durable = value.agent === 'pi-durable'
  return <>
    <label className="zone-form__label" htmlFor={`${prefix}-agent`}>agent</label>
    <select id={`${prefix}-agent`} className="zone-form__input zone-form__select" data-testid={`${prefix}-agent`}
      value={value.agent} disabled={disabled} onChange={event => {
        onChange(changeTaskAgent(event.target.value as TaskSelection['agent'], options))
        onNotice(null)
      }}>
      {!options.agents.includes(value.agent) && <option value={value.agent} disabled>{value.agent}（不可用）</option>}
      {options.agents.map(agent => (
        <option key={agent} value={agent}>{options.labels?.agents?.[agent] ?? agent}</option>
      ))}
    </select>

    <TaskModelControls value={value} options={options} disabled={disabled} prefix={prefix}
      onModel={model => {
        const { notice, ...patch } = changeTaskModel(value, model, options)
        onChange(patch)
        onNotice(notice)
      }} onThinking={thinking => onChange({ thinking })} />

    {notice !== null && <p className="zone-feedback" data-testid="thinking-notice" role="status">{notice}</p>}

    {showSkill && <>
      <label className="zone-form__label" htmlFor={`${prefix}-skill`}>{prefix === 'task' ? 'Skill' : '初始 Skill'}</label>
      <select id={`${prefix}-skill`} className="zone-form__input zone-form__select" data-testid={`${prefix}-skill`}
        value={value.skill ?? ''} disabled={disabled || durable} onChange={event => onChange({ skill: event.target.value || null })}>
        <option value="">无</option>
        {skillUnavailable(value, options) && <option value={value.skill ?? ''} disabled>/{value.skill}（不可用）</option>}
        {!durable && options.skills.map(skill => (
          <option key={skill} value={skill}>{options.labels?.skills?.[skill] ?? `/${skill}`}</option>
        ))}
      </select>
      {durable && <p className="zone-dialog__hint">pi-durable 不支持初始 Skill。</p>}
      {durable && value.skill !== null && prefix === 'task' && <button type="button" className="zone-dialog__cancel"
        disabled={disabled} onClick={() => onChange({ skill: null })}>移除已选 Skill</button>}
    </>}
  </>
}

export function TaskSuiteControl({ value, options, disabled, prefix, onChange }: ControlProps & {
  value: Pick<TaskSelection, 'suite' | 'agent'>
  onChange: (suite: string | null) => void
}) {
  const { suite, agentMismatch, issue } = suiteCompatibility(value, options)
  const durable = value.agent === 'pi-durable'
  const id = `${prefix}-suite`
  const issueId = `${id}-issue`
  return <>
    <label className="zone-form__label" htmlFor={id}>Suite（至多一个）</label>
    <select id={id} data-testid={id} className="zone-form__input zone-form__select"
      value={value.suite ?? ''} disabled={disabled || durable} aria-invalid={issue !== null} aria-describedby={issue ? issueId : undefined}
      onChange={event => onChange(event.target.value || null)}>
      <option value="">不选 Suite</option>
      {value.suite != null && (!suite || agentMismatch || durable) && <option value={value.suite} disabled>{suite ? `${suite.name} · ${suite.id}` : value.suite}（不可用，保留引用）</option>}
      {!durable && options.suites?.filter(suite => suite.harness === value.agent).map(suite => (
        <option key={suite.id} value={suite.id}>{suite.name} · {suite.id}</option>
      ))}
    </select>
    {durable && value.suite != null && prefix === 'task' && <button type="button" className="zone-dialog__cancel"
      disabled={disabled} onClick={() => onChange(null)}>移除已选 Suite</button>}
    {issue && <p className="zone-error" id={issueId} data-testid={issueId} role="alert">{issue}</p>}
  </>
}
