import { useLayoutEffect, useMemo, useRef, useState } from 'react'
import Markdown from 'react-markdown'
import { LaunchEnvironment, useRunLaunchCatalog } from './RunLaunchFields'
import type { WorkflowMap } from '../../controllers/schedulerController'
import { preflightRun, previewMapLaunch, type MapLaunchPreview, type PreflightIssue, type RunPreflightInput, type RunPreflightResult } from '../../controllers/workflowController'
import type { ConsoleAgent } from '../../controllers/agentController'
import { MapLaunchConfirmation } from './MapLaunchConfirmation'
import { GrowingText, LaunchParameter, launchControl, launchFields, launchOverrides, type LaunchField } from './LaunchParameters'

type Props = {
  file: string
  map?: WorkflowMap
  initialParameters?: RunPreflightInput['parameters']
  active: boolean
  onClose: () => void
  onNode: (id: string) => void
  onBot: (id: string) => void
  onTask: (id?: string) => void
  onDocks: () => void
  onConsoleLaunched: (agent: ConsoleAgent) => void
}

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

export function RunLaunchForm({ file, map, initialParameters, active, onClose, onNode, onBot, onTask, onDocks, onConsoleLaunched }: Props) {
  const [selection, setSelection] = useState<Partial<RunPreflightInput>>({})
  const [edits, setEdits] = useState(() => {
    const values = new Map<string, string>()
    if (initialParameters) {
      for (const [id, value] of Object.entries(initialParameters)) values.set(launchControl('text', id), value)
    }
    return values
  })
  const [busy, setBusy] = useState(false)
  const [preview, setPreview] = useState<(MapLaunchPreview & { fields: LaunchField[] }) | null>(null)
  const [result, setResult] = useState<RunPreflightResult | null>(null)
  const [problems, setProblems] = useState<Problem[]>([])
  const [revision, setRevision] = useState(0)
  const { tasks, docks, loading, error: catalogError } = useRunLaunchCatalog(active, revision)
  const input = { managerTaskId: map?.default_manager_task_id ?? '', dock: map?.default_dock ?? '', userInput: '', ...selection }
  const fields = useMemo(() => map ? launchFields(map, docks, input.dock) : [], [map, docks, input.dock])
  const invalid = new Set(problems.flatMap(item => item.control ? [item.control] : []))
  const feedback = useRef<HTMLDivElement>(null)
  useLayoutEffect(() => {
    if (problems.length) (document.getElementById(problems[0].control ?? '') ?? feedback.current)?.focus()
    else if (result) feedback.current?.focus()
  }, [problems, result])

  function reset() {
    setResult(null)
    if (problems.length) setProblems([])
  }

  function edit(field: LaunchField, value?: string) {
    reset()
    setEdits(previous => {
      const next = new Map(previous)
      if (value === undefined) next.delete(field.control)
      else next.set(field.control, value)
      return next
    })
  }

  async function check(review: boolean) {
    if (busy || loading || !map || preview) return
    reset()
    const missing: Problem[] = []
    if (!input.managerTaskId.trim()) missing.push({ control: 'run-manager', message: '请选择管理者 Task。' })
    if (!input.dock.trim()) missing.push({ control: 'run-dock', message: '请选择管理者 Dock。' })
    for (const field of fields) {
      if (field.required && !(edits.get(field.control) ?? field.fallback)?.trim()) {
        missing.push({ control: field.control, message: `${field.id}：请填写${field.mode === 'text' ? '文本' : '文件路径'}。` })
      }
    }
    if (missing.length) { setProblems(missing); return }
    setBusy(true)
    try {
      const payload = { ...input, ...launchOverrides(fields, edits) }
      const response = await (review ? previewMapLaunch(file, payload) : preflightRun(file, payload))
      if ('previewId' in response) setPreview({ ...response, fields })
      else {
        setResult(response)
        if (response.kind === 'rejected') setProblems(response.issues.map(issue => problem(issue, fields)))
      }
    } catch (failure) {
      setProblems([{ message: failure instanceof Error ? failure.message : '请求未取得有效响应；不会自动重试。' }])
    } finally { setBusy(false) }
  }

  function correction(issue: PreflightIssue) {
    if (issue.taskId) return <>
      <button type="button" onClick={() => onTask(issue.taskId)}>修正 Task {issue.taskId}</button>
      {issue.botId && <button type="button" onClick={() => onBot(issue.botId!)}>修正 Bot {issue.botId}</button>}
    </>
    if (issue.code.startsWith('dock-')) return <>
      <button type="button" onClick={onDocks}>管理 Dock 登记</button>
      {issue.nodeId && <button type="button" onClick={() => onNode(issue.nodeId!)}>修正 node {issue.nodeId}</button>}
    </>
    if (issue.botId) return <button type="button" onClick={() => onBot(issue.botId!)}>修正 Bot {issue.botId}</button>
    if (issue.nodeId) return <button type="button" onClick={() => onNode(issue.nodeId!)}>修正 node {issue.nodeId}</button>
    if (issue.target === 'task') return <button type="button" onClick={() => onTask()}>管理 Task</button>
    if (issue.target === 'dock') return <button type="button" onClick={onDocks}>管理 Dock 登记</button>
    return <button type="button" onClick={onClose}>返回 Map 修正</button>
  }

  return <MapLaunchConfirmation active={active} title={map?.title.trim() || file} working={busy} preview={preview}
    onClose={onClose} onBack={() => setPreview(null)} onStarted={launch => {
      onClose()
      if (launch.kind === 'console') onConsoleLaunched(launch.agent)
      else window.location.hash = `workflow/${encodeURIComponent(launch.runId)}`
    }}>
    <form aria-label="发起 Map" noValidate onSubmit={event => { event.preventDefault(); void check(true) }}>
      <div className="launch-body">
        {map?.description.trim() && <Description content={map.description} />}
        <fieldset disabled={busy}>
          <section>
            <div className="launch-row"><h3>执行环境</h3>
              <button className="launch-quiet" type="button" disabled={loading} onClick={() => { reset(); setRevision(value => value + 1) }}>刷新选项</button>
            </div>
            <div className="launch-environment">
              <LaunchEnvironment input={input} onChange={patch => { reset(); setSelection(previous => ({ ...previous, ...patch })) }}
                tasks={tasks} docks={docks} loading={loading} busy={busy} invalid={invalid} manageTasks={() => onTask()} manageDocks={onDocks} />
            </div>
            {loading && <p role="status">正在读取启动选项……</p>}
            {catalogError && <p role="alert">{catalogError}</p>}
          </section>
          {fields.length > 0 && <section aria-label="流程参数">
            <h3>流程参数 <small>{fields.length} 项</small></h3>
            {fields.map(field => <LaunchParameter key={field.control} field={field} edit={edits.get(field.control)} docks={docks}
              invalid={invalid.has(field.control)} onChange={value => edit(field, value)} />)}
          </section>}
          <section>
            <h3><label htmlFor="launch-requirements">本次要求</label> <small>可选</small></h3>
            <GrowingText id="launch-requirements" rows={2} value={input.userInput} placeholder="补充本次目标、关注范围或操作限制，支持 Markdown…"
              onChange={event => { reset(); setSelection({ ...selection, userInput: event.target.value }) }} />
          </section>
        </fieldset>
        {result?.kind === 'valid' && <div ref={feedback} tabIndex={-1} role="status">配置校验通过。尚未启动，未创建 Run 或发起 Agent。</div>}
        {(problems.length > 0 || result?.kind === 'rejected') && <div ref={feedback} tabIndex={-1} role="alert">
          {result?.kind === 'rejected' && <><p>{result.message}</p>
            {result.runId && <a href={`#workflow/${result.runId}`}>打开已预启动的 Run</a>}</>}
          <ul>{problems.map(({ message, control, issue }, index) => <li key={index}>
            {control ? <button type="button" className="launch-quiet" onClick={() => document.getElementById(control)?.focus()}>{message}</button> : message}
            {issue && (!control || issue.taskId || issue.code.startsWith('dock-')) && correction(issue)}
          </li>)}</ul>
        </div>}
      </div>
      <footer>
        <button type="button" className="launch-quiet" disabled={busy} onClick={onClose}>取消</button>
        <button type="button" disabled={!map || loading || busy} onClick={() => void check(false)}>仅校验</button>
        <button type="submit" className="launch-primary" disabled={!map || loading || busy}>下一步 <span aria-hidden="true">→</span></button>
      </footer>
    </form>
  </MapLaunchConfirmation>
}
