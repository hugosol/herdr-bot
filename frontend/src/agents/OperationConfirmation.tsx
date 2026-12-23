import { useEffect, useId, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import type { ConsoleDelegation } from '../controllers/agentController'
import { ApprovalInputs } from './ApprovalInputs'
import './operation-confirmation.css'

type Props = {
  title: string
  message: string
  delegation?: ConsoleDelegation
  expiresAt: number | string | null
  busy: boolean
  error: string | null
  approveDisabled?: boolean
  dismissOnEscape?: boolean
  children?: ReactNode
  changes?: number
  actions?: ReactNode
  onApprove: () => void
  onReject: () => void
  onDismiss?: () => void
}

function ExecutionDetails({ delegation }: { delegation: ConsoleDelegation }) {
  return <details className="approval-more">
    <summary>执行信息</summary>
    <dl>
      <dt>Bot</dt><dd>{delegation.botName} <small>{delegation.botId}</small></dd>
      {delegation.kind === 'task' ? <>
        <dt>Task</dt><dd>{delegation.taskName} <small>{delegation.taskId}</small></dd>
      </> : <>
        <dt>Map</dt><dd>{delegation.mapName} <small>{delegation.mapFile}</small></dd>
        <dt>管理者 Task</dt><dd>{delegation.managerTaskName}{delegation.managerSource === 'default' && '（默认）'} <small>{delegation.managerTaskId}</small></dd>
      </>}
      <dt>执行位置</dt><dd>{delegation.dockId}{delegation.dockSource === 'default' && '（默认）'} <small>{delegation.cwd}</small></dd>
      {delegation.outputRule.length > 0 && <><dt>预期成果</dt><dd>{delegation.outputRule.map(output => output.id).join('、')}</dd></>}
    </dl>
  </details>
}

export function OperationConfirmation({ title, message, delegation, expiresAt, busy, error, approveDisabled, dismissOnEscape = true, children, changes = 0, actions, onApprove, onReject, onDismiss = onReject }: Props) {
  const dialog = useRef<HTMLDialogElement>(null)
  const titleId = useId()
  const deadline = typeof expiresAt === 'string' ? Date.parse(expiresAt) : expiresAt
  const [expiredDeadline, setExpiredDeadline] = useState<number>()
  const expired = deadline !== null && (!Number.isFinite(deadline) || deadline <= Date.now() || expiredDeadline === deadline)

  useLayoutEffect(() => {
    const element = dialog.current!
    // Keep the mobile keyboard closed even when a required input starts in edit mode.
    element.querySelector('h2')!.setAttribute('autofocus', '')
    element.showModal()
    return () => element.close()
  }, [])

  useEffect(() => {
    const viewport = window.visualViewport
    if (!viewport) return
    const element = dialog.current!
    const resize = () => {
      if (viewport.scale !== 1) return
      element.style.setProperty('--approval-height', `${viewport.height}px`)
      element.style.setProperty('--approval-top', `${viewport.offsetTop}px`)
      const field = document.activeElement
      if (field instanceof HTMLTextAreaElement && element.contains(field)) field.scrollIntoView({ block: 'nearest' })
    }
    resize()
    viewport.addEventListener('resize', resize)
    viewport.addEventListener('scroll', resize)
    return () => {
      viewport.removeEventListener('resize', resize)
      viewport.removeEventListener('scroll', resize)
    }
  }, [])

  useLayoutEffect(() => {
    if (error) dialog.current?.querySelector('[role="alert"]')?.scrollIntoView?.({ block: 'nearest' })
  }, [error])

  useEffect(() => {
    if (deadline === null || expired) return
    const timer = window.setTimeout(() => setExpiredDeadline(deadline), deadline - Date.now())
    return () => window.clearTimeout(timer)
  }, [deadline, expired])

  const preview = <pre tabIndex={0} aria-label="完整操作预览">{message}</pre>
  return <dialog className="operation-confirmation" ref={dialog} aria-labelledby={titleId} aria-busy={busy}
    data-large={delegation?.kind === 'map' || !!children || undefined}
    closedby={dismissOnEscape ? undefined : 'none'}
    onCancel={event => {
      event.preventDefault()
      if (dismissOnEscape && !busy) onDismiss()
    }}>
    <header>
      <h2 id={titleId} tabIndex={-1}>{title}</h2>
      {delegation && <div className="approval-bot">
        <strong title={delegation.botName}>{delegation.botName}</strong>
        <span>{delegation.kind === 'map' ? 'Map' : 'Task'}</span>
      </div>}
      {!actions && <button type="button" className="nier-button" data-variant="quiet" aria-label="关闭" disabled={busy} onClick={onDismiss}>×</button>}
    </header>
    <div className="approval-scroll">
      {error && <p role="alert">{error}</p>}
      {!delegation && <>
        {preview}
        <p>{children ? '批准时以下方文本输入为准。' : '仅批准此次预览中的操作。聊天回复不能代替批准。'}</p>
      </>}
      {children ?? (delegation && <ApprovalInputs delegation={delegation} />)}
      {delegation && <>
        <ExecutionDetails delegation={delegation} />
        <details className="approval-more">
          <summary>原始请求{changes > 0 && '（不含本次修改）'}</summary>
          {preview}
        </details>
      </>}
    </div>
    <footer>
      {busy ? <span role="status">正在提交审核…</span> : expired ? <span role="status">本次审核已过期。</span>
        : changes > 0 && !actions && <span role="status" className="approval-changed">已修改 {changes} 项</span>}
      {actions ?? <>
        {!expired && !approveDisabled && <button className="nier-button" data-variant="danger" type="button" disabled={busy} onClick={onReject}>拒绝本次操作</button>}
        <button className="nier-button" data-variant="primary" type="button" disabled={busy || expired || approveDisabled} onClick={() => {
          if (deadline === null || Date.now() < deadline) onApprove()
        }}>批准本次操作</button>
      </>}
    </footer>
  </dialog>
}
