import type { ZoneRegistration } from '../controllers/zoneController'
import type { Task, TaskSelection } from '../controllers/taskController'

export type WorkspaceTarget = 'default' | 'current'
export type ChatLaunchOptions = Required<TaskSelection> & { prompt: string; chatNameRule: string; workspaceTarget: WorkspaceTarget; sendInitialMessage?: boolean }

export function ChatInitialMessageField({ value, disabled, onChange }: {
  value: boolean; disabled: boolean; onChange: (value: boolean) => void
}) {
  return <>
    <label className="zone-form__label">
      <input type="checkbox" checked={value} disabled={disabled} onChange={event => onChange(event.target.checked)} /> 发送初始指示
    </label>
    {!value && <p className="zone-dialog__hint">仅启动会话并加载环境，等待用户输入。</p>}
  </>
}

export function chatTaskSelection(task: Task, override?: Partial<TaskSelection>) {
  const value = { ...task, ...override }
  return { agent: value.agent, suite: value.suite ?? null, model: value.model, thinking: value.thinking, skill: value.skill }
}

export function ChatZoneField({ id, value, zones, disabled = false, onChange }: {
  id: string; value: string; zones: ZoneRegistration[] | null; disabled?: boolean; onChange: (value: string) => void
}) {
  const unavailable = zones !== null && value !== '' && !zones.some(zone => zone.id === value)
  return <>
    <label className="zone-form__label" htmlFor={id}>zone</label>
    <select id={id} className="zone-form__input zone-form__select" data-testid={id} value={value}
      onChange={event => onChange(event.target.value)} disabled={zones === null || disabled} aria-invalid={unavailable}>
      <option value="">请选择已登记 zone</option>
      {value !== '' && (zones === null || unavailable) && <option value={value} disabled>{value}</option>}
      {zones?.map(zone => <option key={zone.id} value={zone.id}>{zone.id}</option>)}
    </select>
  </>
}

type TextField = { id: string; value: string; disabled: boolean; onChange: (value: string) => void }

export function ChatWorkspaceField({ id, value, disabled, onChange }: Omit<TextField, 'value' | 'onChange'> & {
  value: WorkspaceTarget; onChange: (value: WorkspaceTarget) => void
}) {
  return <>
    <label className="zone-form__label" htmlFor={id}>Herdr Workspace</label>
    <select id={id} className="zone-form__input zone-form__select" value={value} disabled={disabled}
      onChange={event => onChange(event.target.value === 'current' ? 'current' : 'default')} aria-describedby={`${id}-hint`}>
      <option value="default">默认</option>
      <option value="current">当前</option>
    </select>
    <p id={`${id}-hint`} className="zone-dialog__hint">
      当前按 zone 目录名匹配（区分大小写），不是 Herdr 当前聚焦的 Workspace，也不是浏览器所在子目录。
      在 Herdr App 中，普通 Chat 仅在查询确认没有同名 Space 时改选配置的唯一默认 Space；重名或查询异常时不会改选。
    </p>
  </>
}

export function ChatInputField({ id, value, disabled, onChange, retro = false }: TextField & { retro?: boolean }) {
  return <>
    <label className="zone-form__label" htmlFor={id}>{retro ? '补充复盘要求（可为空）' : '初始 input（可为空）'}</label>
    <textarea id={id} className="zone-form__input chat-input" data-testid={id} rows={4} value={value}
      onChange={event => onChange(event.target.value)} disabled={disabled} spellCheck={false} />
  </>
}

export function ChatNameRuleField({ id, value, disabled, onChange, hint }: TextField & { hint: string }) {
  return <>
    <label className="zone-form__label" htmlFor={id}>本次 Chat 名称（可编辑规则）</label>
    <input id={id} className="zone-form__input" value={value} onChange={event => onChange(event.target.value)}
      disabled={disabled} spellCheck={false} aria-describedby={`${id}-hint`} />
    <p id={`${id}-hint`} className="zone-dialog__hint">{hint}</p>
  </>
}

export function ChatPrompt({ value, id, disabled, onChange }: { value: string } & (
  | { id?: never; disabled?: never; onChange?: never }
  | { id: string; disabled: boolean; onChange: (value: string) => void }
)) {
  if (!onChange) return <details><summary>Task prompt</summary><pre style={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{value}</pre></details>
  return <>
    <label className="zone-form__label" htmlFor={id}>Task prompt</label>
    <textarea id={id} className="zone-form__input chat-input" rows={4} value={value}
      onChange={event => onChange(event.target.value)} disabled={disabled} spellCheck={false} />
  </>
}
