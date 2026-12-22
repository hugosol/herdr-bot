import { suiteOption } from '../controllers/suiteController'
import type { TaskOptions, TaskSelection } from '../controllers/taskController'
import { TaskModelControls, changeTaskModel } from './TaskModelControls'

function changeTaskHarness(harness: TaskSelection['harness'], options: TaskOptions): Pick<TaskSelection, 'harness' | 'model' | 'thinking'> {
  const model = harness === 'pi-durable'
    ? options.models.find(model => model !== 'default' && model in (options.thinking[harness] ?? {})) ?? 'default'
    : 'default'
  return { harness, model, thinking: 'default' }
}

export function suiteCompatibility(value: Pick<TaskSelection, 'suite' | 'harness'>, options: TaskOptions) {
  const suite = options.suites?.find(suite => suite.id === value.suite)
  const harnessMismatch = suite !== undefined && suite.harness !== value.harness
  let issue: string | null = null
  if (value.suite != null) {
    if (value.harness === 'pi-durable') issue = `pi-durable 不支持 Suite「${value.suite}」；请显式移除该选择。`
    else if (!suite) issue = `Suite「${value.suite}」不存在或配置有误；请修复 Suite 或显式修正引用。`
    else if (harnessMismatch) issue = `Suite「${value.suite}」不适用于 ${value.harness}；请选择匹配的 Suite 或不选 Suite。`
  }
  return { suite, harnessMismatch, issue }
}

export function skillUnavailable(value: Pick<TaskSelection, 'harness' | 'skill'>, options: TaskOptions): boolean {
  return value.skill !== null && (value.harness === 'pi-durable' || !options.skills.includes(value.skill))
}

type ControlProps = { options: TaskOptions; disabled: boolean; prefix: 'task' | 'agent' | 'trigger' }

export function TaskSelectionControls({ value, options, disabled, prefix, notice, onNotice, onChange, showSkill = true }: ControlProps & {
  value: TaskSelection
  showSkill?: boolean
  notice: string | null
  onNotice: (notice: string | null) => void
  onChange: (patch: Partial<TaskSelection>) => void
}) {
  const durable = value.harness === 'pi-durable'
  return <>
    <label className="dock-form__label" htmlFor={`${prefix}-harness`}>harness</label>
    <select id={`${prefix}-harness`} className="dock-form__input dock-form__select" data-testid={`${prefix}-harness`}
      value={value.harness} disabled={disabled} onChange={event => {
        onChange(changeTaskHarness(event.target.value as TaskSelection['harness'], options))
        onNotice(null)
      }}>
      {!options.harnesses.includes(value.harness) && <option value={value.harness} disabled>{value.harness}（不可用）</option>}
      {options.harnesses.map(harness => (
        <option key={harness} value={harness}>{options.labels?.harnesses?.[harness] ?? harness}</option>
      ))}
    </select>

    <TaskModelControls value={value} options={options} disabled={disabled} prefix={prefix}
      onModel={model => {
        const { notice, ...patch } = changeTaskModel(value, model, options)
        onChange(patch)
        onNotice(notice)
      }} onThinking={thinking => onChange({ thinking })} />

    {notice !== null && <p className="dock-feedback" data-testid="thinking-notice" role="status">{notice}</p>}

    {showSkill && <>
      <label className="dock-form__label" htmlFor={`${prefix}-skill`}>{prefix === 'task' ? 'Skill' : '初始 Skill'}</label>
      <select id={`${prefix}-skill`} className="dock-form__input dock-form__select" data-testid={`${prefix}-skill`}
        value={value.skill ?? ''} disabled={disabled || durable} onChange={event => onChange({ skill: event.target.value || null })}>
        <option value="">无</option>
        {skillUnavailable(value, options) && <option value={value.skill ?? ''} disabled>/{value.skill}（不可用）</option>}
        {!durable && options.skills.map(skill => (
          <option key={skill} value={skill}>{options.labels?.skills?.[skill] ?? `/${skill}`}</option>
        ))}
      </select>
      {durable && <p className="dock-dialog__hint">pi-durable 不支持初始 Skill。</p>}
      {durable && value.skill !== null && prefix === 'task' && <button type="button" className="dock-dialog__cancel"
        disabled={disabled} onClick={() => onChange({ skill: null })}>移除已选 Skill</button>}
    </>}
  </>
}

export function TaskSuiteControl({ value, options, disabled, prefix, prefilled, onChange }: ControlProps & {
  value: Pick<TaskSelection, 'suite' | 'harness'>
  prefilled?: boolean
  onChange: (suite: string | null) => void
}) {
  const { suite, harnessMismatch, issue } = suiteCompatibility(value, options)
  const durable = value.harness === 'pi-durable'
  const id = `${prefix}-suite`
  const issueId = `${id}-issue`
  return <>
    <label className="dock-form__label" htmlFor={id}>{prefix === 'agent' ? 'Suite' : 'Suite（至多一个）'}</label>
    <select id={id} data-testid={id} className="dock-form__input dock-form__select" data-prefilled={prefilled || undefined}
      value={value.suite ?? ''} disabled={disabled || durable} aria-invalid={issue !== null} aria-describedby={issue ? issueId : undefined}
      onChange={event => onChange(event.target.value || null)}>
      <option value="">不选 Suite</option>
      {value.suite != null && (!suite || harnessMismatch || durable) && <option value={value.suite} disabled>{suite ? suiteOption(suite) : value.suite}（不可用，保留引用）</option>}
      {!durable && options.suites?.filter(suite => suite.harness === value.harness).map(suite => (
        <option key={suite.id} value={suite.id}>{suiteOption(suite)}</option>
      ))}
    </select>
    {durable && value.suite != null && prefix === 'task' && <button type="button" className="dock-dialog__cancel"
      disabled={disabled} onClick={() => onChange(null)}>移除已选 Suite</button>}
    {issue && <p className="dock-error" id={issueId} data-testid={issueId} role="alert">{issue}</p>}
  </>
}
