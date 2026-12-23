import { useState } from 'react'
import type { ConsoleDelegation, MapApprovalForm } from '../controllers/agentController'
import type { MapTextInputs } from '../controllers/workflowController'
import { GrowingText } from '../workflow/launch/LaunchParameters'
import { ApprovalInputs, suppliedText } from './ApprovalInputs'
import { OperationConfirmation } from './OperationConfirmation'

type Props = {
  title: string
  message: string
  delegation?: ConsoleDelegation
  form: MapApprovalForm
  initial?: MapTextInputs
  busy: boolean
  error: string | null
  onDraft: (values: MapTextInputs) => void
  onApprove: (parameters: MapTextInputs) => void
  onReject: (feedback: string) => void
  onDismiss: () => void
}

export function NativeMapApproval({ title, message, delegation, form, initial, busy, error, onDraft, onApprove, onReject, onDismiss }: Props) {
  const original = form.parameters ?? (delegation?.kind === 'map' ? delegation.parameters : undefined)
  const [values, setValues] = useState<MapTextInputs>(initial ?? original ?? {})
  const [rejecting, setRejecting] = useState(false)
  const [feedback, setFeedback] = useState('')
  const changes = form.inputs?.reduce((count, { id }) =>
    suppliedText(values, id) === suppliedText(original, id) ? count : count + 1, 0)

  function change(id: string, text?: string) {
    const next = text === undefined ? { ...values } : { ...values, [id]: text }
    if (text === undefined) delete next[id]
    setValues(next)
    onDraft(next)
  }

  const rejectingActions = rejecting ? <>
    <button className="nier-button" type="button" disabled={busy} onClick={() => { setRejecting(false); setFeedback('') }}>返回</button>
    <button className="nier-button" data-variant="danger-confirm" type="button" disabled={busy} onClick={() => onReject(feedback)}>确认拒绝</button>
  </> : undefined

  return <OperationConfirmation dismissOnEscape={false} title={title} message={message} delegation={delegation}
    expiresAt={null} busy={busy} error={error} changes={changes} actions={rejectingActions}
    onApprove={() => onApprove(values)} onReject={() => setRejecting(true)} onDismiss={onDismiss}>
    {rejecting && <label className="approval-feedback">拒绝反馈<GrowingText autoFocus rows={3} value={feedback} disabled={busy}
      onChange={event => setFeedback(event.target.value)} /></label>}
    <ApprovalInputs delegation={delegation} editor={{ form, original, values, change, disabled: busy || rejecting }} />
  </OperationConfirmation>
}
