import { useId, useLayoutEffect, useRef } from 'react'
import './operation-confirmation.css'

type Props = {
  title: string
  message: string
  error: string | null
  onApprove: () => void
  onReject: () => void
  onDismiss: () => void
}

export function OperationConfirmation({ title, message, error, onApprove, onReject, onDismiss }: Props) {
  const dialog = useRef<HTMLDialogElement>(null)
  const titleId = useId()
  useLayoutEffect(() => {
    const element = dialog.current!
    element.showModal()
    return () => element.close()
  }, [])

  return <dialog className="operation-confirmation" ref={dialog} aria-labelledby={titleId}
    onCancel={event => { event.preventDefault(); onDismiss() }}>
    <header>
      <h2 id={titleId} tabIndex={-1}>{title}</h2>
      <button type="button" className="nier-button" data-variant="quiet" aria-label="关闭" onClick={onDismiss}>×</button>
    </header>
    <div className="approval-scroll">
      {error && <p role="alert">{error}</p>}
      <pre tabIndex={0} aria-label="完整操作预览">{message}</pre>
      <p>仅批准此次预览中的操作。聊天回复不能代替批准。</p>
    </div>
    <footer>
      <button className="nier-button" data-variant="danger" type="button" onClick={onReject}>拒绝本次操作</button>
      <button className="nier-button" data-variant="primary" type="button" onClick={onApprove}>批准本次操作</button>
    </footer>
  </dialog>
}
