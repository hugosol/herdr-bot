import { useId, useLayoutEffect, useRef, useState } from 'react'
import Markdown from 'react-markdown'
import { DelegationActions, type DelegationReview } from '../../agents/DelegationReview'
import type { ConsoleAgent } from '../../controllers/agentController'
import type { WorkflowMap } from '../../controllers/schedulerController'
import { commitMapLaunch, previewMapLaunch, queryMapLaunch, type PreflightIssue, type RunPreflightInput } from '../../controllers/workflowController'
import { GrowingText, LaunchParameter, launchOverrides, useLaunchFields, type LaunchField } from './LaunchParameters'
import { LaunchEnvironment, useRunLaunchCatalog } from './RunLaunchFields'
import { useLaunchDefinition } from './useLaunchDefinition'
import './map-launch.css'

type Props = {
  file: string
  map?: WorkflowMap
  initialParameters?: RunPreflightInput['parameters']
  active?: boolean
  onClose: () => void
  onNode?: (id: string) => void
  onBot?: (id: string) => void
  onTask?: (id?: string) => void
  onDocks?: () => void
} & ({ review: DelegationReview<'map'> } | { review?: never; onConsoleLaunched: (agent: ConsoleAgent) => void })

type Problem = { control?: string; message: string; issue?: PreflightIssue }

function problem(issue: PreflightIssue, fields: LaunchField[]): Problem {
  const field = (issue.target === 'run-input' || issue.target === 'file') && fields.find(item =>
    issue.inputId ? item.id === issue.inputId : item.variable === issue.variableId)
  const control = field ? field.control : issue.target === 'manager' ? (issue.code.startsWith('dock-') ? 'run-dock' : 'run-manager') : undefined
  return { control, issue, message: issue.nodeId ? `node ${issue.nodeId}：${issue.message}` : issue.message }
}

function Description({ content }: { content: string }) {
  const description = <div className="scheduler-input-markdown"><Markdown skipHtml>{content}</Markdown></div>
  return content.length > 120 || content.split('\n').length > 5
    ? <details><summary>Map 说明</summary>{description}</details> : description
}

function pendingIdentity(key: string) {
  try { return localStorage.getItem(key) } catch { return null }
}

export function RunLaunchForm(props: Props) {
  const { file, initialParameters, active = true, review, onClose, onNode, onBot, onTask, onDocks } = props
  const delegation = review?.delegation
  const prefix = useId()
  const dialog = useRef<HTMLDialogElement>(null)
  const heading = useRef<HTMLHeadingElement>(null)
  const feedback = useRef<HTMLDivElement>(null)
  const inFlight = useRef(false)
  const storageKey = `workflow.map-launch.${file}`
  const [pending, setPending] = useState(() => review ? null : pendingIdentity(storageKey))
  const [phase, setPhase] = useState<'idle' | 'working' | 'started'>('idle')
  const [problems, setProblems] = useState<Problem[]>([])
  const [revision, setRevision] = useState(0)
  const [titleDraft, setTitleDraft] = useState('')
  const quickTitle = titleDraft.trim()
  const [selection, setSelection] = useState<Partial<RunPreflightInput>>({})
  const [original] = useState(() => {
    const entries = new Map<string, string>()
    for (const [id, value] of Object.entries(delegation?.parameters ?? initialParameters ?? {})) entries.set(`text:${id}`, value)
    for (const { id, path } of delegation?.files ?? []) entries.set(`file:${id}`, path)
    return entries
  })
  const [values, setValues] = useState(original)
  const stale = review?.error?.includes('变化')
  useLayoutEffect(() => { if (stale) setRevision(value => value + 1) }, [stale])
  const { definition, loading: reading, error } = useLaunchDefinition(file, active, revision)
  const { tasks, docks, loading, error: catalogError } = useRunLaunchCatalog(active, revision)
  const map = definition?.map ?? props.map
  const title = map?.title?.trim() || delegation?.mapName || file
  const input = {
    managerTaskId: delegation?.managerTaskId ?? map?.default_manager_task_id ?? '',
    dock: delegation?.dockId ?? map?.default_dock ?? '', userInput: delegation?.userInput ?? '', ...selection,
  }
  const manager = tasks.find(task => task.id === input.managerTaskId)
  const fields = useLaunchFields(definition?.map, docks, input.dock)
  const removed = [...values].filter(([key]) => {
    const separator = key.indexOf(':')
    return map?.inputs?.[key.slice(separator + 1)]?.mode !== key.slice(0, separator)
  })
  const invalid = new Set(problems.flatMap(item => item.control ? [item.control] : []))
  const busy = phase !== 'idle' || !!review?.busy
  const disabled = busy || !definition || reading || loading || !!error || !!catalogError

  useLayoutEffect(() => {
    if (!active) return
    const element = dialog.current!
    element.showModal()
    heading.current?.focus()
    return () => element.close()
  }, [active])
  useLayoutEffect(() => {
    if (active && problems.length) (document.getElementById(prefix + problems[0].control) ?? feedback.current)?.focus()
  }, [active, problems, prefix])

  function change(patch: Partial<RunPreflightInput>) {
    setProblems([])
    setSelection(previous => ({ ...previous, ...patch }))
  }

  function edit(control: string, value?: string) {
    setProblems([])
    setValues(previous => {
      const next = new Map(previous)
      if (value === undefined) next.delete(control)
      else next.set(control, value)
      return next
    })
  }

  function reject({ code, message, issues }: { code: string; message: string; issues?: PreflightIssue[] }) {
    if (code === 'launch-preview-stale' || message.includes('变化')) setRevision(value => value + 1)
    setProblems(issues?.length ? [...issues.map(issue => problem(issue, fields)), { message }] : [{ message }])
  }

  async function submit() {
    if (!active || busy || inFlight.current || (!pending && disabled)) return
    inFlight.current = true
    setPhase('working')
    setProblems([])
    try {
      let id = pending
      if (!id) {
        if (!definition) return
        const missing: Problem[] = []
        if (!manager) missing.push({ control: 'run-manager', message: '请选择可用的管理者 Task。' })
        if (!docks.some(dock => dock.id === input.dock)) missing.push({ control: 'run-dock', message: '请选择已登记的管理者 Dock。' })
        for (const field of fields) {
          if (field.mode !== 'file') continue
          const path = values.get(field.control) || field.fallback
          if ((!path && field.fileDefault) || (path && !/^(?:[a-z]:[\\/]|\\\\|\/)/i.test(path))) {
            missing.push({ control: field.control, message: `${field.id}：请提供服务端文件的绝对路径。` })
          }
        }
        if (!manager || missing.length) { setProblems(missing); return }
        const payload = { ...input, ...launchOverrides(fields, values), expectedMapSource: definition.source, expectedManagerTask: manager }
        if (review) {
          review.onApprove({ kind: 'map', mapFile: file, ...payload })
          return
        }
        const preview = await previewMapLaunch(file, quickTitle ? { ...payload, quickTitle } : payload)
        if (!('previewId' in preview)) { reject(preview); return }
        const existing = pendingIdentity(storageKey)
        if (existing) { setPending(existing); return }
        id = preview.previewId
        try { localStorage.setItem(storageKey, id) } catch {
          setProblems([{ message: '无法保存发起身份，尚未提交。请允许浏览器使用本地存储。' }])
          return
        }
      }
      const receipt = await (pending ? queryMapLaunch(id) : commitMapLaunch(id))
      if (receipt.kind === 'uncertain') {
        setPending(id)
        setProblems([{ message: receipt.message }])
        return
      }
      if (pendingIdentity(storageKey) === id) localStorage.removeItem(storageKey)
      setPending(null)
      if (receipt.kind === 'rejected') { reject(receipt); return }
      setPhase('started')
      onClose()
      if (receipt.result.kind === 'native') window.location.hash = `workflow/${encodeURIComponent(receipt.result.runId)}`
      else if (!props.review) props.onConsoleLaunched(receipt.result.agent)
    } catch (failure) {
      setProblems([{ message: failure instanceof Error ? failure.message : '请求未取得有效响应；不会自动重试。' }])
    } finally {
      inFlight.current = false
      setPhase(current => current === 'working' ? 'idle' : current)
    }
  }

  function correction(issue: PreflightIssue) {
    if (issue.taskId) return <>
      <button type="button" onClick={() => onTask?.(issue.taskId)}>修正 Task {issue.taskId}</button>
      {issue.botId && <button type="button" onClick={() => onBot?.(issue.botId!)}>修正 Bot {issue.botId}</button>}
    </>
    if (issue.code.startsWith('dock-')) return <>
      <button type="button" onClick={onDocks}>管理 Dock 登记</button>
      {issue.nodeId && <button type="button" onClick={() => onNode?.(issue.nodeId!)}>修正 node {issue.nodeId}</button>}
    </>
    if (issue.botId) return <button type="button" onClick={() => onBot?.(issue.botId!)}>修正 Bot {issue.botId}</button>
    if (issue.nodeId) return <button type="button" onClick={() => onNode?.(issue.nodeId!)}>修正 node {issue.nodeId}</button>
    if (issue.target === 'task') return <button type="button" onClick={() => onTask?.()}>管理 Task</button>
    if (issue.target === 'dock') return <button type="button" onClick={onDocks}>管理 Dock 登记</button>
    return <button type="button" onClick={onClose}>返回 Map 修正</button>
  }

  return <dialog className="map-launch" ref={dialog} aria-label={`发起 Map · ${title}`} aria-busy={busy}
    onCancel={event => { event.preventDefault(); if (!busy) onClose() }}>
    <header>
      <div><h2 ref={heading} tabIndex={-1}>发起 Map · {title}</h2>
        {delegation && <small>chief 委派 · {delegation.botName}</small>}</div>
      <button type="button" className="launch-quiet" aria-label="关闭" disabled={busy} onClick={onClose}>×</button>
    </header>
    <form aria-label="发起 Map" noValidate onSubmit={event => { event.preventDefault(); void submit() }}>
      <div className="launch-body">
        {pending ? <section aria-label="待核实的 Map 发起">
          <p>发起身份：<code>{pending}</code></p>
          <p>关闭后可重新打开发起窗口核实同一次请求。</p>
        </section> : (
          <fieldset disabled={busy}>
            {!review && <section>
              <h3><label htmlFor={`${prefix}quick-title`}>快捷标题</label> <small>可选</small></h3>
              <input id={`${prefix}quick-title`} type="text" aria-describedby={`${prefix}launch-name`} value={titleDraft}
                onChange={event => setTitleDraft(event.target.value)} onBlur={() => setTitleDraft(quickTitle)}
                onKeyDown={event => {
                  if (event.key === 'Enter' && !event.nativeEvent.isComposing) {
                    event.preventDefault()
                    event.currentTarget.blur()
                  }
                }} />
              <p id={`${prefix}launch-name`} className="launch-name">发起名称：<span aria-live="polite">{map?.title ?? title} · {quickTitle || '自动分配短编号'}</span></p>
            </section>}
            <section>
              {map?.description.trim() && <Description content={map.description} />}
              {definition?.previous && <details className="launch-changed">
                <summary>Map 定义已变化，请核对后重新确认</summary>
                <h3>当前定义</h3><pre>{definition.source}</pre>
                <h3>先前定义</h3><pre>{definition.previous}</pre>
              </details>}
              <div className="launch-row"><h3>执行环境</h3>
                <button className="launch-quiet" type="button" disabled={loading || reading} onClick={() => { setProblems([]); setRevision(value => value + 1) }}>刷新选项</button>
              </div>
              <div className="launch-environment">
                <LaunchEnvironment input={input} onChange={change} tasks={tasks} docks={docks} loading={loading || reading} busy={busy}
                  invalid={invalid} idPrefix={prefix} manageTasks={onTask && (() => onTask())} manageDocks={onDocks} />
              </div>
              {manager && <details><summary>管理者 Task · {manager.id} · {manager.model} · {manager.thinking}</summary><pre>{manager.prompt}</pre></details>}
              {(loading || reading) && <p role="status">正在读取启动选项……</p>}
              {error && <p role="alert">{error}</p>}
              {catalogError && <p role="alert">{catalogError}</p>}
            </section>
            {fields.length > 0 && <section aria-label="流程参数">
              <h3>流程参数 <small>{fields.length} 项</small></h3>
              {fields.map(field => <LaunchParameter key={field.control} prefix={prefix} field={field} edit={values.get(field.control)}
                original={original.get(field.control)} source={delegation ? 'chief 委派' : '入口带入'} docks={docks}
                invalid={invalid.has(field.control)} onChange={value => edit(field.control, value)} />)}
            </section>}
            {definition && removed.length > 0 && <section role="alert">以下输入已移除或更改类型，本次不会提交：
              {removed.map(([key, value]) => <pre key={key}>{key}：{value}</pre>)}
            </section>}
            <section>
              <h3><label htmlFor={`${prefix}launch-requirements`}>本次要求</label> <small>可选</small></h3>
              <GrowingText id={`${prefix}launch-requirements`} rows={2} value={input.userInput} placeholder="补充本次目标、关注范围或操作限制，支持 Markdown…"
                onChange={event => change({ userInput: event.target.value })} />
            </section>
          </fieldset>
        )}
        {phase === 'working' && <p role="status">{pending ? '正在核实启动结果…' : '正在核实并提交发起配置…'}</p>}
        {problems.length > 0 && <div ref={feedback} tabIndex={-1} role="alert">
          <ul>{problems.map(({ message, control, issue }, index) => <li key={index}>
            {control ? <button type="button" className="launch-quiet" onClick={() => document.getElementById(prefix + control)?.focus()}>{message}</button> : message}
            {issue && (!control || issue.taskId || issue.code.startsWith('dock-')) && correction(issue)}
          </li>)}</ul>
        </div>}
      </div>
      {review ? <DelegationActions review={{ ...review, busy }} disabled={disabled} /> : <footer>
        <button type="button" className="launch-quiet" disabled={busy} onClick={onClose}>{pending ? '稍后核实' : '取消'}</button>
        <button type="submit" className="launch-primary" disabled={pending ? busy : disabled}>{pending ? '核实启动结果' : '确认发起'}</button>
      </footer>}
    </form>
  </dialog>
}
