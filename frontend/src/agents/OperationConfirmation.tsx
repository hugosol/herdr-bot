import { useEffect, useId, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import './orchestrate-agent.css'

type Props = {
  title: string
  message: string
  expiresAt: number | string | null
  busy: boolean
  error: string | null
  approveDisabled?: boolean
  dismissOnEscape?: boolean
  children?: ReactNode
  actions?: ReactNode
  onApprove: () => void
  onReject: () => void
  onDismiss?: () => void
}

export function OperationConfirmation({ title, message, expiresAt, busy, error, approveDisabled, dismissOnEscape = true, children, actions, onApprove, onReject, onDismiss = onReject }: Props) {
  const dialog = useRef<HTMLDialogElement>(null)
  const titleId = useId()
  const deadline = typeof expiresAt === 'string' ? Date.parse(expiresAt) : expiresAt
  const [expiredDeadline, setExpiredDeadline] = useState<number>()
  const expired = deadline !== null && (!Number.isFinite(deadline) || deadline <= Date.now() || expiredDeadline === deadline)

  useLayoutEffect(() => {
    const element = dialog.current!
    element.showModal()
    return () => element.close()
  }, [])

  useEffect(() => {
    if (deadline === null || expired) return
    const timer = window.setTimeout(() => setExpiredDeadline(deadline), deadline - Date.now())
    return () => window.clearTimeout(timer)
  }, [deadline, expired])

  return <dialog className="operation-confirmation" ref={dialog} aria-labelledby={titleId} aria-busy={busy}
    closedby={dismissOnEscape ? undefined : 'none'}
    onCancel={event => {
      event.preventDefault()
      if (dismissOnEscape && !busy) onDismiss()
    }}>
    <h2 id={titleId}>{title}</h2>
    <pre tabIndex={0} aria-label="完整操作预览">{message}</pre>
    <p>仅批准此次预览中的操作。聊天回复不能代替批准。</p>
    {expired && <p role="status">本次审核已过期。</p>}
    {busy && <p role="status">正在提交审核…</p>}
    {error && <p role="alert">{error}</p>}
    <div className="operation-confirmation-actions">
      {actions ?? <>
        <button type="button" disabled={busy} onClick={onDismiss}>关闭</button>
        {!expired && !approveDisabled && <button type="button" disabled={busy} onClick={onReject}>拒绝本次操作</button>}
        <button type="button" disabled={busy || expired || approveDisabled} onClick={() => {
          if (deadline === null || Date.now() < deadline) onApprove()
        }}>批准本次操作</button>
      </>}
    </div>
    {children && <div inert={busy}>{children}</div>}
  </dialog>
}
