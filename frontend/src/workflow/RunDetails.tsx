import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { renameRun, type RunDetail } from '../controllers/workflowController'
import { RunList } from './RunList'
import { NierTitleText } from '../app/NierTitleText'
import { RunCurrentView } from './RunCurrentView'
import { useWorkflowRefresh } from './useWorkflowRefresh'
import { RunChatReference } from './RunChatReference'
import { WorkflowStatus } from './WorkflowStatus'
import { WorkflowLaunchEffects } from './WorkflowLaunchEffects'
import { PreparedRunView } from './PreparedRunView'
import type { DurableChat } from '../controllers/chatController'

export function selectedRunId(): string | null {
  // The explicit list route must clear selection, including on browser Back.
  if (window.location.hash === '#workflow') return null
  const match = /^#workflow\/([a-zA-Z0-9-]+)$/.exec(window.location.hash)
  return match?.[1] ?? null
}

function RunTitle({ id, title, onSaved }: { id: string; title: string; onSaved: (detail: RunDetail) => void }) {
  const [editing, setEditing] = useState(false)
  const [draft, setDraft] = useState('')
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const valid = useRef(true)
  useLayoutEffect(() => { valid.current = true; return () => { valid.current = false } }, [])
  const save = async () => {
    const name = draft.trim()
    if (!name) { setError('名称不能为空。'); return }
    setSaving(true)
    setError(null)
    try {
      const detail = await renameRun(id, name)
      if (!valid.current) return
      onSaved(detail)
      setEditing(false)
    } catch (failure) {
      if (valid.current) setError(failure instanceof Error ? failure.message : '重命名失败。')
    } finally {
      if (valid.current) setSaving(false)
    }
  }
  return <>
    <div className="workflow-run-title"><h2>{title}</h2>{!editing && <button type="button" onClick={() => { setDraft(title); setError(null); setEditing(true) }}>重命名</button>}</div>
    {editing && <form className="workflow-run-rename" onSubmit={event => { event.preventDefault(); if (!saving) void save() }}>
      <label>name<input autoFocus value={draft} disabled={saving} onChange={event => setDraft(event.target.value)} /></label>
      <button type="submit" disabled={saving}>{saving ? '保存中…' : '保存'}</button>
      <button type="button" disabled={saving} onClick={() => { setEditing(false); setError(null) }}>取消</button>
      {error && <p className="workflow-alert" role="alert">{error}</p>}
    </form>}
  </>
}

export function RunDetails({ id, active, onDurableLaunched }: { id: string | null; active: boolean; onDurableLaunched: (chat: DurableChat) => void }) {
  const { snapshot, error, refresh, updateRun } = useWorkflowRefresh(id, active)
  const detail = snapshot?.id === id ? snapshot.detail : null
  const execution = detail?.kind === 'execution' ? detail : null
  const preparation = detail?.kind === 'prepared' ? detail.preparation : null
  const run = execution?.run
  const [refreshRevision, setRefreshRevision] = useState(0)
  const listScroll = useRef(0)
  const previousId = useRef(id)
  useEffect(() => {
    if (id || !active) return
    const remember = () => { listScroll.current = window.scrollY }
    window.addEventListener('scroll', remember, { passive: true })
    return () => window.removeEventListener('scroll', remember)
  }, [id, active])
  useLayoutEffect(() => {
    if (previousId.current !== id) {
      window.scrollTo(0, id ? 0 : listScroll.current)
      previousId.current = id
    }
  }, [id])
  return <section aria-label="workflow" className="workflow">
    <h1 className="nier-page-title"><NierTitleText>Workflow</NierTitleText></h1>
    {id && <header className="workflow-run-heading">
      <div><a className="workflow-back" href="#workflow"><span aria-hidden="true">← </span>返回全部 Run</a><h2 className="workflow-eyebrow workflow-run-detail-label">Run 详情</h2>{run ? <RunTitle key={id} id={id} title={run.name || snapshot?.current?.map?.title || run.map} onSaved={updated => { updateRun(updated); refresh() }} /> : <h2>{preparation?.map ?? '运行记录'}</h2>}<code>{run ? `${run.map} / ${id}` : id}</code></div>
      {preparation && <div><WorkflowStatus status="prepared" /></div>}
      {run && <div><WorkflowStatus status={run.status} saved={!execution?.managed} /><p className="workflow-muted">{Number.isFinite(run.createdAt) && !Number.isNaN(new Date(run.createdAt).getTime()) && <><time dateTime={new Date(run.createdAt).toISOString()}>{new Date(run.createdAt).toLocaleString()}</time> · </>}{Object.values(run.nodes).filter(node => node.status === 'completed').length} / {Object.keys(run.nodes).length} 已交接</p></div>}
    </header>}
    <div className="workflow-refresh-info"><p role="status" aria-label="workflow 更新">最后成功时间：{snapshot && snapshot.id === id && snapshot.at !== null ? <time dateTime={new Date(snapshot.at).toISOString()}>{new Date(snapshot.at).toLocaleString()}</time> : '尚无成功查询。'}</p><button type="button" onClick={() => { if (preparation) setRefreshRevision(value => value + 1); refresh() }}>刷新 Run</button></div>
    {snapshot?.definitionsPending && <p role="status">{preparation ? '正在读取 Run Map…' : '运行事实已读回；冻结 Map 和名称目录仍在读取，暂沿用上次读取结果（若有）。'}</p>}
    {error && <p className="workflow-alert" role="alert">更新失败：{error} 保留上次成功现场；{preparation ? '可手动刷新。' : '可见时继续按配置查询，也可手动刷新。'}查询不改写 Run，不重试任何运行操作。</p>}
    <div hidden={id !== null}><RunList active={active && id === null} entries={snapshot?.entries ?? null} error={error} onOpen={() => { listScroll.current = window.scrollY }} /></div>
    {id && <>
      {!detail && !error && <p>正在加载 Run 详情…</p>}
      {preparation && <PreparedRunView onDurableLaunched={onDurableLaunched} key={preparation.id} preparation={preparation} map={snapshot?.current?.map ?? null} mapError={snapshot?.current?.mapError} active={active} refreshRevision={refreshRevision} onSaved={updated => { updateRun(updated); refresh() }} />}
      {execution && !execution.managed && <p className="workflow-alert">历史现场 / 未接管：执行现场只读取已保存事实，Run 名称仍可重命名。重启前的 Run 不能修改状态、report 或 collect；不提供自动或手动接管。普通 Chat Resume 不恢复 Run 管理。</p>}
      {execution?.startupError && <section className="workflow-alert" role="alert" aria-label="管理者启动错误">
        <h3>管理者启动失败 · stage: {execution.startupError.stage}</h3><p>message: {execution.startupError.message}</p>
        <p>已发生的外部效果未回滚；不会自动重试。请先核实下列真实引用，再决定如何处理。</p>
        {execution.startupError.effects && <WorkflowLaunchEffects effects={execution.startupError.effects} />}
      </section>}
      {execution?.readError && <p className="workflow-alert" role="alert">运行记录读取失败：{execution.readError}</p>}
      {run && execution && <>
        <section aria-label="输入准备状态"><h3>输入准备</h3><p>{run.inputsReady === true ? '管理者已确认输入就绪。' : run.inputsReady === false ? '输入尚未确认就绪；管理者需澄清材料并确认绑定后才能派发业务节点。' : '此历史记录未保存输入准备状态，不能据此判断输入已就绪。'}</p></section>
        {run.status === 'completed' && <section aria-label="Run 公开文件成果"><h3>公开文件成果</h3>
          {run.mapOutput.files.length ? <dl>{run.mapOutput.files.map(file => <div key={file.id}><dt><code>{file.id}</code></dt><dd><code className="workflow-path">{file.path}</code></dd></div>)}</dl> : <p>本次 Run 未登记公开文件成果。</p>}
        </section>}
        {snapshot?.current && <RunCurrentView key={run.id} run={run} managed={execution.managed} reports={execution.reports} current={snapshot.current} />}
        <details className="workflow-run-background">
          <summary>运行背景 · 本次要求与管理者</summary>
          <dl><dt>managerTaskId</dt><dd>{run.managerTaskId}</dd><dt>zone</dt><dd>{run.zone}</dd><dt>workspaceName</dt><dd>{run.workspaceName}</dd></dl>
          <h3>runInput</h3><pre className="workflow-prose" data-testid="run-user-input">{run.mapInput.runInput}</pre>
          <section aria-label="Run 文件输入"><h3>files</h3>
            {run.mapInput.files.length ? <dl>{run.mapInput.files.map(file => <div key={file.id}><dt><code>{file.id}</code></dt><dd><code className="workflow-path">{file.path}</code></dd></div>)}</dl> : <p>未保存文件输入绑定；是否就绪请查看输入准备状态。没有默认地址或自动发现。</p>}
          </section>
          <h3>manager</h3>{run.manager ? <RunChatReference label="管理者 Chat" chat={run.manager} runId={run.id} /> : <p>尚无已保存管理者 Chat 关联。</p>}
        </details>
      </>}
    </>}
  </section>
}
