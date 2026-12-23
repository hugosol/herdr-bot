import { useState } from 'react'
import type { MapApprovalForm } from '../controllers/agentController'
import type { MapTextInputs } from '../controllers/workflowController'
import { MapTextFields } from '../workflow/launch/MapTextFields'
import { OperationConfirmation } from './OperationConfirmation'

type Props = {
  title: string
  message: string
  form: MapApprovalForm
  initial?: MapTextInputs
  busy: boolean
  error: string | null
  onDraft: (values: MapTextInputs) => void
  onApprove: (parameters: MapTextInputs) => void
  onReject: (feedback: string) => void
  onDismiss: () => void
}

export function NativeMapApproval({ title, message, form, initial, busy, error, onDraft, onApprove, onReject, onDismiss }: Props) {
  const [values, setValues] = useState(initial ?? form.parameters ?? {})
  const [rejecting, setRejecting] = useState(false)
  const [feedback, setFeedback] = useState('')

  const rejectingActions = <>
    <button type="button" disabled={busy} onClick={() => { setRejecting(false); setFeedback('') }}>返回</button>
    <button type="button" disabled={busy} onClick={() => onReject(feedback)}>确认拒绝</button>
  </>
  const decidingActions = <>
    <button type="button" disabled={busy} onClick={onDismiss}>关闭</button>
    <button type="button" disabled={busy} onClick={() => setRejecting(true)}>拒绝本次操作</button>
    <button type="button" disabled={busy} onClick={() => onApprove(values)}>批准本次操作</button>
  </>

  return <OperationConfirmation dismissOnEscape={false} title={title} message={message} expiresAt={null} busy={busy} error={error}
    actions={rejecting ? rejectingActions : decidingActions} onApprove={() => onApprove(values)} onReject={() => setRejecting(true)} onDismiss={onDismiss}>
    {!!form.inputs?.length && <p>批准时以下方文本输入为准。未提供的输入使用默认值；缺少必需输入时由管理者补交。</p>}
    <MapTextFields inputs={form.inputs ?? []} values={values} disabled={busy || rejecting} prefix="approval"
      onChange={next => { setValues(next); onDraft(next) }} />
    {rejecting && <label>拒绝反馈<textarea className="dock-form__input" rows={3} value={feedback} disabled={busy}
      onChange={event => setFeedback(event.target.value)} /></label>}
  </OperationConfirmation>
}
