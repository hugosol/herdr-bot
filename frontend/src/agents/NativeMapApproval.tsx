import { useState } from 'react'
import type { MapApprovalForm, MapApprovalInput, MapApprovalProperty } from '../controllers/agentController'
import { OperationConfirmation } from './OperationConfirmation'

type Values = Record<string, Record<string, unknown>>

type Props = {
  title: string
  message: string
  form: MapApprovalForm
  initial?: Values
  busy: boolean
  error: string | null
  onDraft: (values: Values) => void
  onApprove: (parameters: Record<string, unknown>) => void
  onReject: (feedback: string) => void
  onDismiss: () => void
}

function initialValues(form: MapApprovalForm, initial?: Values): Values {
  if (initial) return structuredClone(initial)
  const values: Values = {}
  for (const input of form.inputs ?? []) {
    const current = form.parameters?.[input.id]
    values[input.id] = current !== null && typeof current === 'object' && !Array.isArray(current)
      ? { ...(current as Record<string, unknown>) } : {}
  }
  return values
}

function initialRaw(form: MapApprovalForm): Record<string, string> {
  const raw: Record<string, string> = {}
  for (const input of form.inputs ?? []) {
    if (input.schema !== undefined) continue
    const current = form.parameters?.[input.id]
    raw[input.id] = current === undefined ? '' : JSON.stringify(current, null, 2)
  }
  return raw
}

function fieldValue(property: MapApprovalProperty, value: unknown): string | number {
  if (property.type === 'number' || property.type === 'integer') return typeof value === 'number' ? value : ''
  return typeof value === 'string' ? value : ''
}

export function NativeMapApproval({ title, message, form, initial, busy, error, onDraft, onApprove, onReject, onDismiss }: Props) {
  const [values, setValues] = useState(() => initialValues(form, initial))
  const [raw, setRaw] = useState(() => initialRaw(form))
  const [rejecting, setRejecting] = useState(false)
  const [feedback, setFeedback] = useState('')
  const [parseError, setParseError] = useState<string>()

  function update(input: MapApprovalInput, name: string, value: unknown) {
    const next = { ...values, [input.id]: { ...(values[input.id] ?? {}), [name]: value } }
    setValues(next)
    onDraft(next)
  }

  function approve() {
    const parameters: Record<string, unknown> = { ...(form.parameters ?? {}) }
    for (const input of form.inputs ?? []) {
      if (input.schema !== undefined) { parameters[input.id] = values[input.id] ?? {}; continue; }
      const text = raw[input.id] ?? ''
      if (text.trim() === '') { if (input.required) { setParseError(`${input.id} 是必填参数。`); return } delete parameters[input.id]; continue }
      try { parameters[input.id] = JSON.parse(text) }
      catch { setParseError(`${input.id} 不是合法 JSON。`); return }
    }
    setParseError(undefined)
    onApprove(parameters)
  }

  const fields = (form.inputs ?? []).map(input => <fieldset key={input.id}>
    <legend>{input.id}</legend>
    {input.schema === undefined
      ? <label>{input.id} JSON
        <textarea className="zone-form__input" rows={3} aria-label={`${input.id} JSON`} value={raw[input.id] ?? ''} disabled={busy}
          onChange={event => setRaw(current => ({ ...current, [input.id]: event.target.value }))} />
      </label>
      : Object.entries(input.schema.properties ?? {}).map(([name, property]) => <label key={name}>
        {input.id} {name}
        {property.type === 'boolean'
          ? <input type="checkbox" aria-label={`${input.id} ${name}`} checked={values[input.id]?.[name] === true} disabled={busy}
            onChange={event => update(input, name, event.target.checked)} />
          : <input className="zone-form__input" aria-label={`${input.id} ${name}`} disabled={busy}
            type={property.type === 'string' ? 'text' : 'number'} step={property.type === 'integer' ? 1 : property.type === 'number' ? 'any' : undefined}
            required={input.schema?.required?.includes(name) === true} value={fieldValue(property, values[input.id]?.[name])}
            onChange={event => update(input, name, property.type === 'string' ? event.target.value
              : event.target.value === '' ? undefined : Number(event.target.value))} />}
        {property.description && <small>{property.description}</small>}
      </label>)}
  </fieldset>)

  const rejectingActions = <>
    <button type="button" disabled={busy} onClick={() => { setRejecting(false); setFeedback('') }}>返回</button>
    <button type="button" disabled={busy} onClick={() => onReject(feedback)}>确认拒绝</button>
  </>
  const decidingActions = <>
    <button type="button" disabled={busy} onClick={onDismiss}>关闭</button>
    <button type="button" disabled={busy} onClick={() => setRejecting(true)}>拒绝本次操作</button>
    <button type="button" disabled={busy} onClick={approve}>批准本次操作</button>
  </>

  return <OperationConfirmation dismissOnEscape={false} title={title} message={message} expiresAt={null} busy={busy} error={error}
    actions={rejecting ? rejectingActions : decidingActions} onApprove={approve} onReject={() => setRejecting(true)} onDismiss={onDismiss}>
    {fields}
    {rejecting && <label>拒绝反馈<textarea className="zone-form__input" rows={3} value={feedback} disabled={busy}
      onChange={event => setFeedback(event.target.value)} /></label>}
    {parseError && <p role="alert">{parseError}</p>}
  </OperationConfirmation>
}
