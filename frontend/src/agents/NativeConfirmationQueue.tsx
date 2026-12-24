import { useEffect, useRef, useState } from 'react'
import {
  confirmConsoleOperation, delegationDecision, type ConsoleAgent, type ConsoleConfirmation, type DelegationSelection,
} from '../controllers/agentController'
import { RunLaunchForm } from '../workflow/launch/RunLaunchForm'
import { AgentLaunchDialog } from './AgentLaunchDialog'

import { OperationConfirmation } from './OperationConfirmation'

type Confirmation = Extract<ConsoleConfirmation, { replaySafe: true }>
type Intent = Pick<Confirmation, 'confirmationId' | 'title'> & { approved: boolean; requestId?: string }
type Decision = { selection: DelegationSelection } | { feedback: string }

// Only the receipt key survives refresh. The edited launch configuration belongs to the open form.
function readIntents(key: string): Intent[] {
  const list: unknown = JSON.parse(localStorage.getItem(key) ?? '[]')
  if (!Array.isArray(list) || !list.every(item => item && typeof item.confirmationId === 'string' &&
    typeof item.title === 'string' && typeof item.approved === 'boolean' &&
    (item.requestId === undefined || /^[a-f0-9]{32}$/.test(item.requestId)))) throw new Error('Invalid saved approval decisions')
  return list
}

export function NativeConfirmationQueue({ agent, confirmations, active }: {
  agent: ConsoleAgent; confirmations?: Confirmation[]; active: boolean
}) {
  const key = `console:approval-intents:${agent.agentId}`
  const [intents, setIntents] = useState(() => {
    try { return readIntents(key) } catch { return [] }
  })
  const [dismissed, setDismissed] = useState(new Set<string>())
  const [settled, setSettled] = useState(new Set<string>())
  const [submitting, setSubmitting] = useState<{ id: string; retry: boolean }>()
  const sending = submitting?.id
  const inFlight = useRef(false)
  const [feedback, setFeedback] = useState<{ id: string; message: string; error?: boolean }>()

  useEffect(() => {
    function refresh(event: StorageEvent) {
      if (event.key !== key) return
      try { setIntents(readIntents(key)) } catch { /* Keep the last readable decisions. */ }
    }
    window.addEventListener('storage', refresh)
    return () => window.removeEventListener('storage', refresh)
  }, [key])

  function save(list: Intent[]) {
    if (list.length) localStorage.setItem(key, JSON.stringify(list))
    else localStorage.removeItem(key)
    setIntents(list)
  }

  async function answer(intent: Intent, retry: boolean, decision?: Decision) {
    const { confirmationId: id, approved, requestId } = intent
    if (!active || inFlight.current || settled.has(id)) return
    try {
      const stored = readIntents(key)
      const previous = stored.find(item => item.confirmationId === id)
      if (retry ? !previous || previous.approved !== approved || previous.requestId !== requestId : previous) {
        setIntents(stored)
        return
      }
      if (!retry) save([...stored, intent])
    } catch {
      setFeedback({ id, error: true, message: '无法保存本次审核决定；未提交审核。' })
      return
    }
    inFlight.current = true
    setSubmitting({ id, retry })
    setFeedback(undefined)
    const receipt = requestId
      ? await delegationDecision(agent, id, requestId, approved, decision)
      : await confirmConsoleOperation(agent, id, approved)
    inFlight.current = false
    setSubmitting(undefined)
    if (receipt.kind === 'unreachable') return
    const rejected = receipt.kind === 'rejected'
    if (rejected) {
      const message = receipt.code === 'launch-preview-stale' && !receipt.message.includes('变化')
        ? '委派状态或发起配置已变化，请核对后重新确认。' : receipt.message
      setFeedback({ id, error: true, message })
      if (receipt.code !== 'console-approval-unavailable' && (!requestId || retry)) return
    }
    if (!rejected || receipt.code === 'console-approval-unavailable') setSettled(current => new Set(current).add(id))
    try {
      save(readIntents(key).filter(item => item.confirmationId !== id || item.requestId !== requestId))
    } catch { /* The original receipt remains available for recovery. */ }
    if (!rejected) setFeedback({ id, message: approved ? '批准已提交，不代表业务已完成。' : '已拒绝本次操作。' })
  }

  function submit({ confirmationId, title }: Confirmation, decision: Decision) {
    const requestId = Array.from(crypto.getRandomValues(new Uint8Array(16)), byte => byte.toString(16).padStart(2, '0')).join('')
    void answer({ confirmationId, title, approved: 'selection' in decision, requestId }, false, decision)
  }

  function toggle(id: string, hide: boolean) {
    setDismissed(current => {
      const next = new Set(current)
      if (hide) next.add(id)
      else next.delete(id)
      return next
    })
  }

  const pending = confirmations?.filter(({ confirmationId: id }) => !settled.has(id) &&
    ((sending === id && !submitting?.retry) || !intents.some(intent => intent.confirmationId === id))) ?? []
  const current = pending.find(item => !dismissed.has(item.confirmationId))
  return <>
    {pending.map(item => {
      const { confirmationId: id, delegation, title } = item
      const visible = active && current === item && (!sending || sending === id)
      const error = feedback?.id === id && feedback.error ? feedback.message : null
      const onDismiss = () => toggle(id, true)
      if (!delegation) return visible && !sending && <OperationConfirmation key={id} title={title} message={item.message}
        error={error} onDismiss={onDismiss}
        onApprove={() => void answer({ confirmationId: id, title, approved: true }, false)}
        onReject={() => void answer({ confirmationId: id, title, approved: false }, false)} />
      if (!visible && !dismissed.has(id) && current !== item) return null
      const review = { busy: sending !== undefined, error, onDismiss,
        onApprove: (selection: DelegationSelection) => submit(item, { selection }),
        onReject: (feedback: string) => submit(item, { feedback }) }
      return delegation.kind === 'map'
        ? <RunLaunchForm key={id} active={visible} file={delegation.mapFile} onClose={onDismiss} review={{ ...review, delegation }} />
        : <AgentLaunchDialog key={id} active={visible} initialTaskId={delegation.taskId} dock={delegation.dockId}
          onClose={onDismiss} review={{ ...review, delegation }} />
    })}
    {active && pending.map(item => dismissed.has(item.confirmationId) && <button key={item.confirmationId} type="button"
      className="dock-dialog__cancel" disabled={sending !== undefined} onClick={() => toggle(item.confirmationId, false)}>
      查看待审核操作：{item.title}</button>)}
    {active && intents.map(intent => !settled.has(intent.confirmationId) && <section key={intent.confirmationId} aria-label={intent.title}>
      <p>{intent.title} · {intent.approved ? '批准' : '拒绝'}</p>
      {sending === intent.confirmationId
        ? <p role="status">{intent.requestId && submitting?.retry ? '正在核实委派结果…' : '正在提交审核…'}</p>
        : <p role="alert">未确认审核结果；不自动重发。</p>}
      <button type="button" disabled={sending !== undefined} onClick={() => void answer(intent, true)}>
        {intent.requestId ? '核实委派结果' : `按原决定重试${intent.approved ? '批准' : '拒绝'}`}</button>
    </section>)}
    {active && feedback && feedback.id !== current?.confirmationId && <p role={feedback.error ? 'alert' : 'status'}>{feedback.message}</p>}
  </>
}
