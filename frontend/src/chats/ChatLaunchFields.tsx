import { useLayoutEffect, useRef } from 'react'
import type { ZoneRegistration } from '../controllers/zoneController'
import type { Task, TaskSelection } from '../controllers/taskController'

export type ChatLaunchOptions = Required<TaskSelection> & { prompt: string; chatNameRule: string; sendInitialMessage?: boolean }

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

export function ChatZoneField({ id, value, zones, disabled = false, prefilled, onChange }: {
  id: string; value: string; zones: ZoneRegistration[] | null; disabled?: boolean; prefilled?: boolean; onChange: (value: string) => void
}) {
  const unavailable = zones !== null && value !== '' && !zones.some(zone => zone.id === value)
  return <>
    <label className="zone-form__label" htmlFor={id}>zone</label>
    <select id={id} className="zone-form__input zone-form__select" data-testid={id} value={value} data-prefilled={prefilled || undefined}
      onChange={event => onChange(event.target.value)} disabled={zones === null || disabled} aria-invalid={unavailable}>
      <option value="">请选择已登记 zone</option>
      {value !== '' && (zones === null || unavailable) && <option value={value} disabled>{value}</option>}
      {zones?.map(zone => <option key={zone.id} value={zone.id}>{zone.id}</option>)}
    </select>
  </>
}

type TextField = { id: string; value: string; disabled: boolean; onChange: (value: string) => void }

export function ChatInputField({ id, value, disabled, onChange, label = '初始 input（可为空）', autoGrow = false }: TextField & { label?: string; autoGrow?: boolean }) {
  const input = useRef<HTMLTextAreaElement>(null)
  useLayoutEffect(() => {
    if (!autoGrow || typeof ResizeObserver === 'undefined') return
    const field = input.current!
    const nativeSizing = CSS.supports('field-sizing', 'content')
    let width = 0
    function fit() {
      field.style.height = 'auto'
      field.style.height = (field.scrollHeight + field.offsetHeight - field.clientHeight) + 'px'
    }
    const observer = new ResizeObserver(() => {
      if (!nativeSizing && width !== field.offsetWidth) {
        width = field.offsetWidth
        fit()
      }
      if (document.activeElement === field) field.scrollIntoView({ block: 'nearest' })
    })
    observer.observe(field)
    if (!nativeSizing) field.addEventListener('input', fit)
    return () => {
      observer.disconnect()
      field.removeEventListener('input', fit)
    }
  }, [autoGrow])
  return <>
    <label className="zone-form__label" htmlFor={id}>{label}</label>
    <textarea ref={input} id={id} className="zone-form__input chat-input" data-testid={id} rows={autoGrow ? 3 : 4} value={value}
      onChange={event => onChange(event.target.value)} disabled={disabled} spellCheck={false} />
  </>
}

export function ChatNameRuleField({ id, value, disabled, onChange, label = '本次 Chat 名称（可编辑规则）', hint }: TextField & { label?: string; hint?: string }) {
  return <>
    <label className="zone-form__label" htmlFor={id}>{label}</label>
    <input id={id} className="zone-form__input" value={value} onChange={event => onChange(event.target.value)}
      disabled={disabled} spellCheck={false} aria-describedby={hint ? `${id}-hint` : undefined} />
    {hint && <p id={`${id}-hint`} className="zone-dialog__hint">{hint}</p>}
  </>
}

export function ChatPrompt({ value, id, disabled, onChange }: { value: string } & (
  | { id?: never; disabled?: never; onChange?: never }
  | { id: string; disabled: boolean; onChange: (value: string) => void }
)) {
  if (!onChange) return <details><summary>Task prompt</summary><pre>{value}</pre></details>
  return <>
    <label className="zone-form__label" htmlFor={id}>Task prompt</label>
    <textarea id={id} className="zone-form__input chat-input" rows={4} value={value}
      onChange={event => onChange(event.target.value)} disabled={disabled} spellCheck={false} />
  </>
}
