import { useLayoutEffect, useRef, useState } from 'react'
import type { ZoneRegistration } from '../controllers/zoneController'
import type { Task, TaskSelection } from '../controllers/taskController'

export type AgentLaunchOptions = Required<TaskSelection> & { prompt: string; sendInitialMessage?: boolean }

export function AgentInitialMessageField({ value, disabled, onChange }: {
  value: boolean; disabled: boolean; onChange: (value: boolean) => void
}) {
  return <>
    <label className="zone-form__label">
      <input type="checkbox" checked={value} disabled={disabled} onChange={event => onChange(event.target.checked)} /> 发送初始指示
    </label>
    {!value && <p className="zone-dialog__hint">仅启动会话并加载环境，等待用户输入。</p>}
  </>
}

export function agentTaskSelection(task: Task, override?: Partial<TaskSelection>) {
  const value = { ...task, ...override }
  return { harness: value.harness, suite: value.suite ?? null, model: value.model, thinking: value.thinking, skill: value.skill }
}

export function AgentZoneField({ id, value, zones, disabled = false, prefilled, onChange }: {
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

export function AgentInputField({ id, value, disabled, onChange, label = '初始 input（可为空）' }: TextField & { label?: string }) {
  return <>
    <label className="zone-form__label" htmlFor={id}>{label}</label>
    <textarea id={id} className="zone-form__input agent-input" data-testid={id} rows={4} value={value}
      onChange={event => onChange(event.target.value)} disabled={disabled} spellCheck={false} />
  </>
}

/** Keep the same textarea (and its undo stack) in both writing layouts. */
export function AgentComposer({ id, value, disabled, onChange, label }: TextField & { label: string }) {
  const input = useRef<HTMLTextAreaElement>(null)
  const [focused, setFocused] = useState(false)
  const scroll = useRef<{ editor: number; panel: number; expanded?: number } | null>(null)
  function toggle() {
    const field = input.current!
    if (!focused) {
      scroll.current = { editor: field.scrollTop, panel: field.closest('.agent-dialog__scroll')!.scrollTop }
    } else if (scroll.current && field.scrollTop !== scroll.current.expanded) {
      // The taller viewport may clamp scrollTop. Only replace the saved position if the writer moved.
      const atEnd = field.scrollTop + field.clientHeight >= field.scrollHeight - 1
      scroll.current.editor = atEnd ? field.scrollHeight : field.scrollTop
    }
    setFocused(!focused)
  }
  useLayoutEffect(() => {
    const field = input.current!
    const saved = scroll.current
    if (!saved) return
    field.focus({ preventScroll: true })
    field.scrollTop = saved.editor
    if (focused) saved.expanded = field.scrollTop
    else field.closest('.agent-dialog__scroll')!.scrollTop = saved.panel
  }, [focused])
  useLayoutEffect(() => {
    if (typeof ResizeObserver === 'undefined') return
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
  }, [])
  return <div className="agent-composer" data-focused={focused || undefined} onKeyDown={event => {
    if (focused && event.key === 'Escape' && !event.nativeEvent.isComposing) {
      event.preventDefault()
      toggle()
    }
  }}>
    <label className="zone-form__label" htmlFor={id}>{label}</label>
    <button type="button" disabled={disabled} aria-pressed={focused} onClick={toggle}>
      <svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" aria-hidden="true">
        <path d={focused ? 'M1 5h4V1m6 0v4h4M1 11h4v4m6 0v-4h4' : 'M2 6V2h4m4 0h4v4M2 10v4h4m4 0h4v-4'} />
      </svg>
      {focused ? '退出专注编辑' : '专注编辑'}
    </button>
    <textarea ref={input} id={id} className="zone-form__input agent-input" data-testid={id} rows={5} value={value}
      placeholder="输入本次 Agent 的补充说明…" onChange={event => onChange(event.target.value)} disabled={disabled} spellCheck={false} />
  </div>
}

export function AgentPrompt({ value, id, disabled, onChange }: { value: string } & (
  | { id?: never; disabled?: never; onChange?: never }
  | { id: string; disabled: boolean; onChange: (value: string) => void }
)) {
  if (!onChange) return <details><summary>Task prompt</summary><pre>{value}</pre></details>
  return <>
    <label className="zone-form__label" htmlFor={id}>Task prompt</label>
    <textarea id={id} className="zone-form__input agent-input" rows={4} value={value}
      onChange={event => onChange(event.target.value)} disabled={disabled} spellCheck={false} />
  </>
}
