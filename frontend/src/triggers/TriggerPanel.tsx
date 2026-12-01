import { useEffect, useId, useLayoutEffect, useRef, useState } from 'react'
import { NierTitleText } from '../app/NierTitleText'
import { listTriggers } from '../controllers/triggerController'
import { actionLabels, readTrigger, readTriggerMetadata, taskName, type Trigger, type TriggerAction, type TriggerMetadata } from './triggerModel'
import './triggers.css'

const STATUS = { enabled: '已启用', disabled: '已停用', invalid: '无效' } as const

type LoadState =
  | { kind: 'loading' }
  | { kind: 'error'; message: string }
  | { kind: 'ready'; triggers: Trigger[] }

export function TriggerPanel({ active }: { active: boolean }) {
  const [state, setState] = useState<LoadState>({ kind: 'loading' })
  const [metadata, setMetadata] = useState<TriggerMetadata | null>(null)
  const [selection, setSelection] = useState<{ index: number; title: string } | null>(null)
  const heading = useRef<HTMLHeadingElement>(null)
  const previousButtonId = useRef<string | null>(null)
  const id = useId()

  useEffect(() => {
    if (!active) return
    const abort = new AbortController()
    setState({ kind: 'loading' })
    setMetadata(null)
    void listTriggers(abort.signal).then(items => {
      if (abort.signal.aborted) return
      const triggers = items.map(readTrigger)
      setState({ kind: 'ready', triggers })
      void readTriggerMetadata(triggers, abort.signal).then(value => {
        if (value && !abort.signal.aborted) setMetadata(value)
      })
    }, (error: Error) => {
      if (!abort.signal.aborted) setState({ kind: 'error', message: error.message })
    })
    return () => abort.abort()
  }, [active])

  useLayoutEffect(() => {
    if (selection) heading.current?.focus()
    else if (previousButtonId.current) document.getElementById(previousButtonId.current)?.focus()
  }, [selection])

  const selected = selection && state.kind === 'ready'
    ? state.triggers.find(trigger => trigger.index === selection.index && trigger.title === selection.title)
    : undefined

  return <div className="triggers">
    <h1 className="nier-page-title"><NierTitleText>Trigger</NierTitleText></h1>
    <p className="scope-note">当前为只读页面。直接修改配置文件后，需要重启服务才能生效。</p>
    {state.kind === 'loading' && <p className="trigger-notice" role="status">正在读取 Trigger 配置……</p>}
    {state.kind === 'error' && <p className="zone-error" role="alert">{state.message}</p>}
    {metadata && metadata.errors.length > 0 && <div className="trigger-metadata-error" role="alert">
      <p>部分目标名称不可用。Trigger 配置仍可查看。</p>
      <ul>{metadata.errors.map((message, index) => <li key={index}>{message}</li>)}</ul>
    </div>}
    {state.kind === 'ready' && (state.triggers.length === 0 ? <p className="trigger-notice">没有配置 Trigger。</p> :
      <ul className="trigger-list" aria-label="Trigger 列表" hidden={!!selected}>
        {state.triggers.map(trigger => {
          const key = `${id}-${trigger.index}`
          return <li key={trigger.index}>
            <button type="button" id={key} className="trigger-row" aria-labelledby={`${key}-id`} aria-describedby={`${key}-summary`}
              onClick={() => { previousButtonId.current = key; setSelection({ index: trigger.index, title: trigger.title }) }}>
              <strong id={`${key}-id`}>{trigger.title}</strong>
              <span id={`${key}-summary`} className="trigger-summary">
                <TriggerStatus status={trigger.status} />
                {actionLabels(trigger.action, metadata).map(label => <span key={label}>{label}</span>)}
                <span className="trigger-condition-summary">{trigger.condition.name}{trigger.condition.fields.map(([, value]) => ` · ${value}`).join('')}</span>
              </span>
            </button>
          </li>
        })}
      </ul>)}
    {selected && <section className="trigger-detail" aria-labelledby={`${id}-detail`}>
      <button type="button" className="trigger-back" onClick={() => setSelection(null)}>← 返回 Trigger 列表</button>
      <div className="trigger-detail-heading">
        <h2 id={`${id}-detail`} tabIndex={-1} ref={heading}>{selected.title}</h2>
        <TriggerStatus status={selected.status} />
      </div>
      {selected.invalid && <p className="zone-error" role="alert">配置无效：{selected.invalid.message}</p>}
      <section className="trigger-section" aria-labelledby={`${id}-condition`}>
        <h3 id={`${id}-condition`}>触发条件</h3>
        <p>{selected.condition.name}</p>
        {selected.condition.fields.length > 0 && <dl className="trigger-fields">
          {selected.condition.fields.map(([label, value]) => <div key={label}><dt>{label}</dt><dd>{value}</dd></div>)}
        </dl>}
      </section>
      <section className="trigger-section" aria-labelledby={`${id}-primary`}>
        <h3 id={`${id}-primary`}>主动作</h3>
        <ActionDetails action={selected.action} metadata={metadata} />
      </section>
      <section className="trigger-section" aria-labelledby={`${id}-fallbacks`}>
        <h3 id={`${id}-fallbacks`}>有序降级</h3>
        {selected.fallbacks.length === 0 ? <p>未配置降级动作。</p> : <ol className="trigger-fallbacks" aria-labelledby={`${id}-fallbacks`}>
          {selected.fallbacks.map(({ on, action }, index) => <li key={index}>
            <h4>{on}</h4>
            <ActionDetails action={action} metadata={metadata} />
          </li>)}
        </ol>}
      </section>
      {selected.invalid && <section className="trigger-section">
        <h3 id={`${id}-raw`}>原始定义</h3>
        <pre aria-labelledby={`${id}-raw`}>{JSON.stringify(selected.invalid.raw, null, 2)}</pre>
      </section>}
    </section>}
  </div>
}

function TriggerStatus({ status }: { status: Trigger['status'] }) {
  return <span className="trigger-status" data-status={status}>{STATUS[status]}</span>
}

function ActionDetails({ action, metadata }: { action: TriggerAction | null; metadata: TriggerMetadata | null }) {
  const id = useId()
  const [label, target] = actionLabels(action, metadata)
  if (!action) return <p>{label}</p>
  return <div className="trigger-action">
    <p><strong>{label}</strong>{target && <span>{target}</span>}</p>
    {action.kind === 'bot' && <dl className="trigger-fields">
      <div><dt>Zone</dt><dd>{action.zone ?? '未指定'}</dd></div>
      {action.managerId !== undefined && <div><dt>管理者 Task</dt><dd>{taskName(action.managerId, metadata)}</dd></div>}
    </dl>}
    <p id={`${id}-input`}>{action.kind === 'bot' ? '初始输入' : '消息正文'}</p>
    {action.input === undefined ? <p>未指定</p> : <pre aria-labelledby={`${id}-input`}>{action.input}</pre>}
    {action.kind === 'bot' && <div>
      <p id={`${id}-files`}>文件输入</p>
      {action.files.length === 0 ? <p>无文件输入。</p> : <ul className="trigger-files" aria-labelledby={`${id}-files`}>
        {action.files.map((file, index) => <li key={index}>
          <strong>{file.id}</strong> · Zone：{file.zone} · 路径：<code>{file.path}</code>
        </li>)}
      </ul>}
    </div>}
  </div>
}
