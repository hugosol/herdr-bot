import { useId, useState } from 'react'
import type { ConsoleDelegation, DelegationSelection } from '../controllers/agentController'
import './delegation-review.css'

export type DelegationReview<K extends ConsoleDelegation['kind']> = {
  delegation: Extract<ConsoleDelegation, { kind: K }>
  busy: boolean
  error: string | null
  onApprove: (selection: Extract<DelegationSelection, { kind: K }>) => void
  onReject: (feedback: string) => void
  onDismiss: () => void
}

function OriginalDelegation({ original }: { original: ConsoleDelegation }) {
  return <details className="delegation-original">
    <summary>查看原始委派</summary>
    <dl>
      <dt>Bot</dt><dd>{original.botName} · {original.botId}</dd>
      {original.kind === 'task' ? <><dt>Task</dt><dd>{original.taskName} · {original.taskId}</dd></> : <>
        <dt>Map</dt><dd>{original.mapName} · {original.mapFile}</dd>
        <dt>管理者 Task</dt><dd>{original.managerTaskName}{original.managerSource === 'default' && '（默认）'}</dd>
        <dt>文本参数</dt><dd>{Object.entries(original.parameters).map(([name, text]) =>
          <div key={name}>{name}：{text === '' ? '空文本' : text}</div>)}</dd>
      </>}
      <dt>Dock</dt><dd>{original.dockId}{original.dockSource === 'default' && '（默认）'} · {original.cwd}</dd>
      <dt>本次要求</dt><dd>{original.userInput}</dd>
      {original.files.length > 0 && <><dt>材料</dt><dd>{original.files.map(file =>
        <div key={file.id}>{file.id}：{file.path}</div>)}</dd></>}
      {original.outputRule.length > 0 && <><dt>预期交付</dt><dd>{original.outputRule.map(rule => rule.id).join('、')}</dd></>}
    </dl>
  </details>
}

export function DelegationActions({ review, disabled }: {
  review: DelegationReview<'map'> | DelegationReview<'task'>
  disabled?: boolean
}) {
  const [reason, setReason] = useState<string | null>(null)
  const task = review.delegation.kind === 'task'
  const policyId = useId()
  const submitDisabled = disabled || review.busy
  return <footer className="delegation-actions">
    {review.error && <p role="alert">{review.error}</p>}
    {reason === null ? <>
      {task && <p id={policyId} className="dock-dialog__hint">
        确认发起需人工批准成果，完成后保留实例。自动完成仅限本次，交付时自动批准成果，成功后关闭执行 Agent 的全部在线受管实例。
      </p>}
      <OriginalDelegation original={review.delegation} />
      <button type="button" className="nier-button" data-variant="danger" disabled={review.busy}
        onClick={() => setReason('')}>拒绝委派</button>
      <button type="submit" className="nier-button" data-variant="primary" disabled={submitDisabled}
        aria-describedby={task ? policyId : undefined}>确认发起</button>
      {task && <button type="submit" name="autoComplete" className="nier-button" disabled={submitDisabled}
        aria-describedby={policyId}>派发并自动完成</button>}
    </> : <>
      <label>拒绝原因（可选）<textarea autoFocus className="dock-form__input" rows={2}
        value={reason} disabled={review.busy} onChange={event => setReason(event.target.value)} /></label>
      <button type="button" className="nier-button" disabled={review.busy} onClick={() => setReason(null)}>返回</button>
      <button type="button" className="nier-button" data-variant="danger-confirm" disabled={review.busy}
        onClick={() => review.onReject(reason)}>确认拒绝</button>
      <button hidden type="submit" disabled />
    </>}
  </footer>
}
