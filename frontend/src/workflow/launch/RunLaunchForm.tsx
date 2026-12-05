import { useState } from 'react'
import { RunFileFields, RunLaunchFields, runLaunchDefaults, useRunLaunchCatalog } from './RunLaunchFields'
import type { MapFileInput } from '../../controllers/schedulerController'
import { preflightRun, prepareRun, previewMapLaunch, type MapLaunchPreview, type PreflightIssue, type RunPreflightInput, type RunPreflightResult } from '../../controllers/workflowController'
import type { DurableChat } from '../../controllers/chatController'
import { MapLaunchConfirmation } from './MapLaunchConfirmation'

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
  onDurableLaunched: (chat: DurableChat) => void
}

/** Preflight and launch share the backend's whole-Map admission check. */
export function RunLaunchForm({ file, declarations = [], requirements = '', active, onClose, onNode, onBot, onTask, onZones, onDurableLaunched }: Props) {
  const githubDefaults = runLaunchDefaults(file)
  const [input, setInput] = useState<RunPreflightInput>({ managerTaskId: '', zone: '', userInput: '', githubExploration: githubDefaults })
  const [working, setBusy] = useState(false)
  const [preview, setPreview] = useState<MapLaunchPreview | null>(null)
  const busy = working || preview !== null
  const [error, setError] = useState<string | null>(null)
  const [result, setResult] = useState<RunPreflightResult | null>(null)
  const [revision, setRevision] = useState(0)
  const { tasks, zones, loading, error: catalogError } = useRunLaunchCatalog(active, revision)
  const fileDeclarations = input.githubExploration ? declarations.filter(declaration => declaration.id !== 'clone_request') : declarations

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
    document.getElementById(`run-github-field-${missing}`)?.focus()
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

  async function submit(mode: 'prepare' | 'launch') {
    if (busy || (mode === 'launch' && (loading || !githubFieldsValid()))) return
    setBusy(true)
    setError(null)
    setResult(null)
    try {
      if (mode === 'prepare') {
        const prepared = await prepareRun(file, input)
        window.location.hash = `workflow/${encodeURIComponent(prepared.id)}`
      } else {
        const response = await previewMapLaunch(file, input)
        if ('previewId' in response) setPreview(response)
        else setResult(response)
      }
    } catch (failure) { setError(failure instanceof Error ? failure.message : '请求未取得有效响应；不会自动重试，请先核实现场。') }
    finally { setBusy(false) }
  }

  function correction(issue: PreflightIssue) {
    if (issue.code === 'github-clone-pair-required') return <button type="button" onClick={() => document.getElementById(`run-github-field-${issue.inputId}`)?.focus()}>{issue.inputId === 'github_url' ? '补填 GitHub 仓库链接' : '补填克隆父目录'}</button>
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
    {preview && <MapLaunchConfirmation active={active} key={preview.previewId} preview={preview} onClose={() => setPreview(null)} onStarted={result => {
      setPreview(null)
      if (result.kind === 'durable') onDurableLaunched(result.chat)
      else window.location.hash = `workflow/${encodeURIComponent(result.runId)}`
    }} />}
    <h3>发起 Map · {file}</h3>
    <p>预启动只复制 Map 并保存当前选项，可留空。发起流程先显示确认预览，批准后自动预启动并执行；管理者按所选 Task 的 agent 启动。</p>
    {githubDefaults && <label className="scheduler-rule-toggle"><input type="checkbox" checked={input.githubExploration !== undefined} disabled={busy} onChange={event => change({ githubExploration: event.target.checked ? githubDefaults : undefined })} /> 使用 GitHub 探索表单生成材料</label>}
    <RunLaunchFields input={input} onChange={change} tasks={tasks} zones={zones} loading={loading} busy={busy}
      requirements={requirements} prefix="run" manageTasks={() => onTask()} manageZones={onZones} />
    {(!input.githubExploration || fileDeclarations.length > 0) && <RunFileFields declarations={fileDeclarations} disabled={busy} prefix="run"
      pathFor={id => input.fileInputs?.find(binding => binding.id === id)?.path ?? ''}
      onPath={(id, path) => change({ fileInputs: [
        ...(input.fileInputs ?? []).filter(binding => binding.id !== id),
        ...(path === '' ? [] : [{ id, path }]),
      ] })} />}
    {loading && <p role="status">正在读取启动选项……</p>}
    {catalogError && <p role="alert">{catalogError}</p>}
    {error && <p role="alert">{error}</p>}
    {result?.kind === 'rejected' && <div role="alert"><p>{result.message}</p>
      {result.runId && <p><a href={`#workflow/${result.runId}`}>打开已预启动的 Run</a></p>}
      <ul>{result.issues.map((issue, index) => <li key={index}>
      <p>{issue.nodeId && `node ${issue.nodeId}：`}{issue.message}</p><div className="scheduler-actions">{correction(issue)}</div>
    </li>)}</ul></div>}
    {result?.kind === 'valid' && <p role="status">配置校验通过，Workspace：{result.workspaceName}。尚未启动，未创建 Run 或 Chat。</p>}
    <div className="scheduler-execution-row">
      <button type="button" disabled={busy} onClick={() => void submit('prepare')}>预启动</button>
      <button type="button" className="scheduler-execution-button" disabled={loading || busy} onClick={() => void submit('launch')}><span aria-hidden="true">▶</span> 发起流程</button>
    </div>
    <div className="scheduler-actions">
      <button type="submit" disabled={loading || busy}>{busy ? '正在处理……' : '校验启动配置'}</button>
      <button type="button" disabled={loading || busy} onClick={() => setRevision(value => value + 1)}>刷新启动选项</button>
      <button type="button" disabled={busy} onClick={onClose}>返回 Map</button>
    </div>
  </form>
}
