import { useEffect, useRef, useState } from 'react'
import { RunFileFields, RunLaunchFields, useRunLaunchCatalog } from './RunLaunchFields'
import type { MapFileInput } from '../../controllers/schedulerController'
import { preflightRun, previewMapLaunch, type MapLaunchPreview, type PreflightIssue, type RunPreflightInput, type RunPreflightResult } from '../../controllers/workflowController'
import type { ConsoleAgent } from '../../controllers/agentController'
import { MapLaunchConfirmation } from './MapLaunchConfirmation'

type Props = {
  file: string
  declarations?: MapFileInput[]
  requirements?: string
  defaultManagerTaskId?: string
  defaultDock?: string
  active: boolean
  onClose: () => void
  onNode: (id: string) => void
  onBot: (id: string) => void
  onTask: (id?: string) => void
  onDocks: () => void
  onConsoleLaunched: (agent: ConsoleAgent) => void
}

/** Preflight and launch share the backend's whole-Map admission check. */
export function RunLaunchForm({ file, declarations = [], requirements = '', defaultManagerTaskId, defaultDock, active, onClose, onNode, onBot, onTask, onDocks, onConsoleLaunched }: Props) {
  const [input, setInput] = useState<RunPreflightInput>({ managerTaskId: '', dock: '', userInput: '' })
  const appliedDefaults = useRef({ file, applied: false })
  useEffect(() => {
    if (appliedDefaults.current.file !== file) appliedDefaults.current = { file, applied: false }
    if (appliedDefaults.current.applied) return
    const managerTaskId = defaultManagerTaskId?.trim() ?? ''
    const dock = defaultDock?.trim() ?? ''
    if (!managerTaskId && !dock) return
    appliedDefaults.current.applied = true
    setInput(value => {
      const manager = value.managerTaskId || managerTaskId
      const selectedDock = value.dock || dock
      return manager === value.managerTaskId && selectedDock === value.dock ? value : { ...value, managerTaskId: manager, dock: selectedDock }
    })
  }, [file, defaultManagerTaskId, defaultDock])
  const [working, setBusy] = useState(false)
  const [preview, setPreview] = useState<MapLaunchPreview | null>(null)
  const busy = working || preview !== null
  const [error, setError] = useState<string | null>(null)
  const [result, setResult] = useState<RunPreflightResult | null>(null)
  const [revision, setRevision] = useState(0)
  const { tasks, docks, loading, error: catalogError } = useRunLaunchCatalog(active, revision)
  function change(patch: Partial<RunPreflightInput>) {
    setInput(value => ({ ...value, ...patch }))
    setResult(null)
    setError(null)
  }

  async function check() {
    if (busy || loading) return
    setBusy(true)
    setError(null)
    setResult(null)
    try { setResult(await preflightRun(file, input)) }
    catch (failure) { setError(failure instanceof Error ? failure.message : '启动预检未取得有效响应；不会自动重试。') }
    finally { setBusy(false) }
  }

  async function submit() {
    if (busy || loading) return
    setBusy(true)
    setError(null)
    setResult(null)
    try {
      const response = await previewMapLaunch(file, input)
      if ('previewId' in response) setPreview(response)
      else setResult(response)
    } catch (failure) { setError(failure instanceof Error ? failure.message : '请求未取得有效响应；不会自动重试，请先核实现场。') }
    finally { setBusy(false) }
  }

  function correction(issue: PreflightIssue) {
    const input = issue.target === 'run-input' && declarations.find(item => item.id === issue.inputId)
    if (input) return <button type="button" onClick={() => document.getElementById(`run-${input.mode}-input-${input.id}`)?.focus()}>修正{input.mode === 'file' ? '文件' : '文本'}输入 {input.id}</button>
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

  return <form className="scheduler-run-form" aria-label="发起 Run" onSubmit={event => { event.preventDefault(); void check() }}>
    {preview && <MapLaunchConfirmation active={active} key={preview.previewId} preview={preview} onClose={() => setPreview(null)} onStarted={result => {
      setPreview(null)
      if (result.kind === 'console') onConsoleLaunched(result.agent)
      else window.location.hash = `workflow/${encodeURIComponent(result.runId)}`
    }} />}
    <h3>发起 Map · {file}</h3>
    <p>校验和预览不会创建材料。未提供的输入使用默认值；缺少必需输入时，管理者须在派发相关节点前补交。</p>
    <RunLaunchFields input={input} onChange={change} declarations={declarations} tasks={tasks} docks={docks} loading={loading} busy={busy}
      requirements={requirements} prefix="run" manageTasks={() => onTask()} manageDocks={onDocks} />
    <RunFileFields declarations={declarations} disabled={busy} prefix="run" docks={docks} dockFor={() => input.dock}
      pathFor={id => input.fileInputs?.find(binding => binding.id === id)?.path ?? ''}
      onPath={(id, path) => change({ fileInputs: [
        ...(input.fileInputs ?? []).filter(binding => binding.id !== id),
        ...(path === '' ? [] : [{ id, path }]),
      ] })} />
    {loading && <p role="status">正在读取启动选项……</p>}
    {catalogError && <p role="alert">{catalogError}</p>}
    {error && <p role="alert">{error}</p>}
    {result?.kind === 'rejected' && <div role="alert"><p>{result.message}</p>
      {result.runId && <p><a href={`#workflow/${result.runId}`}>打开已预启动的 Run</a></p>}
      <ul>{result.issues.map((issue, index) => <li key={index}>
      <p>{issue.nodeId && `node ${issue.nodeId}：`}{issue.message}</p><div className="scheduler-actions">{correction(issue)}</div>
    </li>)}</ul></div>}
    {result?.kind === 'valid' && <p role="status">配置校验通过。尚未启动，未创建 Run 或发起 Agent。</p>}
    <div className="scheduler-execution-row">
      <button type="button" className="scheduler-execution-button" disabled={loading || busy} onClick={() => void submit()}><span aria-hidden="true">▶</span> 发起流程</button>
    </div>
    <div className="scheduler-actions">
      <button type="submit" disabled={loading || busy}>{busy ? '正在处理……' : '校验启动配置'}</button>
      <button type="button" disabled={loading || busy} onClick={() => setRevision(value => value + 1)}>刷新启动选项</button>
      <button type="button" disabled={busy} onClick={onClose}>返回 Map</button>
    </div>
  </form>
}
