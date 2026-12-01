import { useEffect, useState } from 'react'
import { RunFileFields, RunLaunchFields, runLaunchDefaults } from './RunLaunchFields'
import { useGroupRefresh } from '../../app/entityGroups'
import { fetchTasks, type Task } from '../../controllers/taskController'
import { fetchZones, type ZoneRegistration } from '../../controllers/zoneController'
import type { MapFileInput } from '../../controllers/schedulerController'
import { preflightRun, startRun, type PreflightIssue, type RunPreflightInput, type RunPreflightResult } from '../../controllers/workflowController'

type Props = {
  file: string
  declarations?: MapFileInput[]
  requirements?: string
  active: boolean
  onClose: () => void
  onNode: (id: string) => void
  onBot: (id: string) => void
  onTask: (id?: string) => void
  onZones: () => void
}

/** Preflight and launch share the backend's whole-Map admission check. */
export function RunLaunchForm({ file, declarations = [], requirements = '', active, onClose, onNode, onBot, onTask, onZones }: Props) {
  const groupRevision = useGroupRefresh()
  const [tasks, setTasks] = useState<Task[]>([])
  const [zones, setZones] = useState<ZoneRegistration[]>([])
  const [input, setInput] = useState<RunPreflightInput>(() => ({
    managerTaskId: '', zone: '', userInput: '',
    githubExploration: runLaunchDefaults(file),
  }))
  const [loading, setLoading] = useState(true)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [result, setResult] = useState<RunPreflightResult | null>(null)
  const [revision, setRevision] = useState(0)

  useEffect(() => {
    if (!active) return
    let cancelled = false
    setLoading(true)
    setError(null)
    void Promise.all([fetchTasks(), fetchZones()]).then(([taskResult, zoneResult]) => {
      if (cancelled) return
      setLoading(false)
      if (taskResult.kind !== 'ok' || zoneResult.kind !== 'ok') {
        setError([taskResult, zoneResult].filter(value => value.kind !== 'ok').map(value => value.kind === 'rejected' ? value.message : '配置读取未取得有效响应，请手动刷新选项。').join('；'))
        return
      }
      setTasks(taskResult.tasks.filter(task => task.taskType === 'manager'))
      setZones(zoneResult.zones)
      setResult(null)
    })
    return () => { cancelled = true }
  }, [active, revision, groupRevision])

  function change(patch: Partial<RunPreflightInput>) {
    setInput(value => ({ ...value, ...patch }))
    setResult(null)
    setError(null)
  }

  function githubFieldsValid() {
    const fields = input.githubExploration
    if (!fields) return true
    const missing = !fields.githubUrl.trim() ? 'github_url' : !fields.parentDirectory.trim() ? 'parent_directory' : null
    if (!missing) return true
    setError(missing === 'github_url' ? '请填写 GitHub 仓库链接。' : '请填写克隆父目录。')
    document.getElementById(`run-file-input-${missing}`)?.focus()
    return false
  }

  async function check() {
    if (busy || loading || !githubFieldsValid()) return
    setBusy(true)
    setError(null)
    setResult(null)
    try { setResult(await preflightRun(file, input)) }
    catch (failure) { setError(failure instanceof Error ? failure.message : '启动预检未取得有效响应；不会自动重试。') }
    finally { setBusy(false) }
  }

  async function launch() {
    if (busy || loading || !githubFieldsValid()) return
    setBusy(true)
    setError(null)
    setResult(null)
    try {
      const result = await startRun(file, input)
      if ('id' in result) window.location.hash = `workflow/${encodeURIComponent(result.id)}`
      else setResult(result)
    } catch (failure) { setError(failure instanceof Error ? failure.message : '启动未取得有效响应；不会自动重试，请先核实现场。') }
    finally { setBusy(false) }
  }

  function correction(issue: PreflightIssue) {
    if (issue.code === 'github-clone-pair-required') return <button type="button" onClick={() => document.getElementById(`run-file-input-${issue.inputId}`)?.focus()}>{issue.inputId === 'github_url' ? '补填 GitHub 仓库链接' : '补填克隆父目录'}</button>
    if (issue.target === 'run-input') return <button type="button" onClick={() => document.getElementById(`run-file-input-${issue.inputId}`)?.focus()}>修正文件输入 {issue.inputId}</button>
    if (issue.taskId) return <>
      <button type="button" onClick={() => onTask(issue.taskId)}>修正 Task {issue.taskId}</button>
      {issue.botId && <button type="button" onClick={() => onBot(issue.botId!)}>修正 Bot {issue.botId}</button>}
    </>
    if (issue.code.startsWith('zone-')) return <>
      <button type="button" onClick={onZones}>管理 zone 登记</button>
      {issue.nodeId && <button type="button" onClick={() => onNode(issue.nodeId!)}>修正 node {issue.nodeId}</button>}
    </>
    if (issue.botId) return <button type="button" onClick={() => onBot(issue.botId!)}>修正 Bot {issue.botId}</button>
    if (issue.nodeId) return <button type="button" onClick={() => onNode(issue.nodeId!)}>修正 node {issue.nodeId}</button>
    if (issue.target === 'task') return <button type="button" onClick={() => onTask()}>管理 Task</button>
    if (issue.target === 'zone') return <button type="button" onClick={onZones}>管理 zone 登记</button>
    return <button type="button" onClick={onClose}>返回 Map 修正</button>
  }

  return <form className="scheduler-run-form" aria-label="发起 Run" noValidate={input.githubExploration !== undefined} onSubmit={event => { event.preventDefault(); void check() }}>
    <h3>发起 Run · {file}</h3>
    <p>选择管理者配置并检查整张 Map。校验不创建 Run 或 Chat；启动 Run 会再次预检，保存本次要求并启动真实管理者，取得标识后进入只读详情。</p>
    <RunLaunchFields input={input} onChange={change} tasks={tasks} zones={zones} loading={loading} busy={busy}
      requirements={requirements} prefix="run" manageTasks={() => onTask()} manageZones={onZones} />
    {!input.githubExploration && <RunFileFields declarations={declarations} disabled={busy} prefix="run"
      pathFor={id => input.fileInputs?.find(binding => binding.id === id)?.path ?? ''}
      onPath={(id, path) => change({ fileInputs: [
        ...(input.fileInputs ?? []).filter(binding => binding.id !== id),
        ...(path === '' ? [] : [{ id, path }]),
      ] })} />}
    {loading && <p role="status">正在读取启动选项……</p>}
    {error && <p role="alert">{error}</p>}
    {result?.kind === 'rejected' && <div role="alert"><p>{result.message}</p><ul>{result.issues.map((issue, index) => <li key={index}>
      <p>{issue.nodeId && `node ${issue.nodeId}：`}{issue.message}</p><div className="scheduler-actions">{correction(issue)}</div>
    </li>)}</ul></div>}
    {result?.kind === 'valid' && <p role="status">配置校验通过，Workspace：{result.workspaceName}。尚未启动，未创建 Run 或 Chat。</p>}
    <div className="scheduler-execution-row">
      <button type="button" className="scheduler-execution-button" disabled={loading || busy} onClick={() => void launch()}><span aria-hidden="true">▶</span> 发起流程</button>
    </div>
    <div className="scheduler-actions">
      <button type="submit" disabled={loading || busy}>{busy ? '正在处理……' : '校验启动配置'}</button>
      <button type="button" disabled={loading || busy} onClick={() => setRevision(value => value + 1)}>刷新启动选项</button>
      <button type="button" disabled={busy} onClick={onClose}>返回 Map</button>
    </div>
  </form>
}
