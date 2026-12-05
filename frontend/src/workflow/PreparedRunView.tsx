import { useLayoutEffect, useRef, useState } from 'react'
import type { WorkflowMap } from '../controllers/schedulerController'
import { loadRun, savePreparedLaunchOptions, previewPreparedMapLaunch, validatePreparedRun, type MapLaunchPreview, type Preparation, type RunDetail, type RunPreflightInput, type RunPreflightResult } from '../controllers/workflowController'
import type { DurableChat } from '../controllers/chatController'
import { MapLaunchConfirmation } from './launch/MapLaunchConfirmation'
import { MapGraph } from '../scheduler/maps/MapGraph'
import { MapNodeDetails } from '../scheduler/maps/MapNodeDetails'
import { MapRulesSummary } from '../scheduler/maps/MapRulesEditor'
import { RunFileFields, RunLaunchFields, runLaunchDefaults, useRunLaunchCatalog } from './launch/RunLaunchFields'

function MapPreview({ map, error }: { map: WorkflowMap | null; error?: string | null }) {
  const [selected, setSelected] = useState<string | null>(null)
  const node = map && selected !== null && Object.hasOwn(map.nodes, selected) ? selected : null
  return <section className="workflow-prepared-map scheduler" aria-label="Run Map 只读预览">
    <h3>Run Map 只读预览</h3>
    {error ? <p className="workflow-alert" role="alert">Run Map 不可用：{error}</p> : map && <>
      <h4>{map.title}</h4>
      {map.description && <p>{map.description}</p>}
      <MapRulesSummary input={map.map_input_rule} output={map.map_output_rule} />
      <MapGraph map={map} selectedId={node} onSelect={setSelected} />
      {node !== null && <MapNodeDetails map={map} nodeId={node} onSelect={setSelected} />}
    </>}
  </section>
}

function AutomaticOptions({ preparation }: { preparation: Preparation }) {
  const { origin, launchOptions } = preparation
  return <section aria-label="Run 发起配置">
    <h3>Run 发起配置</h3>
    <p>此 Run 由自动入口预启动，只能在原入口发起，不能在 Workflow 修改或正式启动。</p>
    {origin.kind === 'trigger' && <p>Trigger：<code>{origin.triggerId}</code></p>}
    {origin.kind === 'chief' && <p>chief 委派：<code>{origin.delegationId}</code></p>}
    {origin.kind === 'child' && <p>父 Run：<a href={`#workflow/${origin.parent.runId}`}><code>{origin.parent.runId}</code></a> · 节点 <code>{origin.parent.nodeId}</code></p>}
    <dl><dt>管理者 Task</dt><dd>{launchOptions.managerTaskId || '未填写'}</dd><dt>管理者 zone</dt><dd>{launchOptions.zone || '未填写'}</dd></dl>
    <h4>本次要求</h4><pre className="workflow-prose">{launchOptions.userInput}</pre>
    {launchOptions.fileInputs?.length ? <dl>{launchOptions.fileInputs.map((file, index) => <div key={index}><dt>{file.id}</dt><dd><code>{file.path}</code></dd></div>)}</dl> : null}
    {launchOptions.githubExploration && <dl><dt>GitHub 仓库链接</dt><dd>{launchOptions.githubExploration.githubUrl}</dd><dt>克隆父目录</dt><dd>{launchOptions.githubExploration.parentDirectory}</dd></dl>}
  </section>
}

export function PreparedRunView({ preparation, map, mapError, active, refreshRevision, onSaved, onDurableLaunched }: {
  preparation: Preparation; map: WorkflowMap | null; mapError?: string | null; active: boolean;
  refreshRevision: number; onSaved: (detail: RunDetail) => void; onDurableLaunched: (chat: DurableChat) => void;
}) {
  const { id, mapPath, launchOptions } = preparation
  const manual = preparation.mode === 'manual'
  const [draft, setDraft] = useState<RunPreflightInput | null>(null)
  const [working, setBusy] = useState(false)
  const [preview, setPreview] = useState<MapLaunchPreview | null>(null)
  const busy = working || preview !== null
  const [error, setError] = useState<string | null>(null)
  const [result, setResult] = useState<RunPreflightResult | null>(null)
  const valid = useRef(true)
  useLayoutEffect(() => { valid.current = true; return () => { valid.current = false } }, [])
  const { tasks, zones, loading, error: catalogError } = useRunLaunchCatalog(active && manual, refreshRevision)
  const input = draft ?? launchOptions
  const declarations = map?.map_input_rule?.files ?? []
  const githubDefaults = runLaunchDefaults(preparation.map)
  const named = input.githubExploration ? declarations.filter(item => item.id !== 'clone_request') : declarations
  const files = input.fileInputs ?? []
  const namedIndices = new Map(named.map(item => [item.id, files.findIndex(file => file.id === item.id)]))

  function change(patch: Partial<RunPreflightInput>) {
    setDraft(previous => ({ ...(previous ?? launchOptions), ...patch }))
    setError(null)
    setResult(null)
  }

  async function command(action: 'save' | 'validate' | 'start') {
    if (busy || (action !== 'save' && draft !== null)) return
    setBusy(true)
    setError(null)
    setResult(null)
    try {
      switch (action) {
        case 'save': {
          const saved = await savePreparedLaunchOptions(id, input)
          if (!valid.current) return
          onSaved(saved)
          setDraft(null)
          break
        }
        case 'validate': {
          const validated = await validatePreparedRun(id)
          if (valid.current) setResult(validated)
          break
        }
        case 'start': {
          const prepared = await previewPreparedMapLaunch(id)
          if (!valid.current) return
          if ('previewId' in prepared) setPreview(prepared)
          else setResult(prepared)
          break
        }
      }
    } catch (failure) {
      if (valid.current) setError(failure instanceof Error ? failure.message : '请求失败，未自动重试。')
    } finally {
      if (valid.current) setBusy(false)
    }
  }

  const check = <button type="button" disabled={busy || draft !== null} onClick={() => void command('validate')}>校验</button>
  return <div className="workflow-prepared">
    {preview && <MapLaunchConfirmation active={active} key={preview.previewId} preview={preview} onClose={() => setPreview(null)} onStarted={result => {
      setPreview(null)
      if (result.kind === 'durable') onDurableLaunched(result.chat)
      else void loadRun(result.runId).then(detail => { if (valid.current) onSaved(detail) }).catch(failure => {
        if (valid.current) setError(`已取得启动回执，但读取运行结果失败：${String(failure)}。请刷新 Run，不要重复启动。`)
      })
    }} />}
    <section aria-label="Run Map 文件">
      <h3>可编辑的 Run Map</h3><p><code>{mapPath}</code></p>
      <p>在服务器上编辑此 Run 的 map.json，然后刷新 Run。不会修改共享 Map、Bot、Task 或 Suite。</p>
    </section>
    <MapPreview map={map} error={mapError} />
    {manual ? <form aria-label="Run 发起配置" className="workflow-prepared-form" noValidate onSubmit={event => { event.preventDefault(); void command('save') }}>
      <h3>Run 发起配置</h3>
      {(githubDefaults || input.githubExploration || declarations.some(item => item.id === 'clone_request')) && <label className="workflow-prepared-checkbox"><input type="checkbox" checked={input.githubExploration !== undefined} disabled={busy}
        onChange={event => change({ githubExploration: event.target.checked ? { githubUrl: '', parentDirectory: '' } : undefined })} />使用 GitHub 探索表单生成材料</label>}
      <RunLaunchFields input={input} onChange={change} tasks={tasks} zones={zones} loading={loading} busy={busy} requirements={map?.map_input_rule?.description ?? ''} prefix="prepared" />
      {catalogError && <p className="workflow-alert" role="alert">{catalogError}</p>}
      {named.length > 0 && <RunFileFields declarations={named} disabled={busy} prefix="prepared"
        pathFor={fileId => files[namedIndices.get(fileId) ?? -1]?.path ?? ''}
        onPath={(fileId, path) => {
          const index = namedIndices.get(fileId) ?? -1
          if (index < 0) {
            if (path !== '') change({ fileInputs: [...files, { id: fileId, path }] })
          } else {
            change({ fileInputs: path === '' ? files.filter((_, i) => i !== index) : files.map((file, i) => i === index ? { ...file, path } : file) })
          }
        }} />}
      <fieldset disabled={busy} aria-label="其他文件输入绑定"><legend>{map ? '其他文件输入' : '文件输入'}</legend>
        {files.map((file, index) => namedIndices.get(file.id) === index ? null : <div className="workflow-prepared-file" key={index}>
          <label>输入 ID<input value={file.id} onChange={event => change({ fileInputs: files.map((binding, i) => i === index ? { ...binding, id: event.target.value } : binding) })} /></label>
          <label>文件绝对路径<input value={file.path} onChange={event => change({ fileInputs: files.map((binding, i) => i === index ? { ...binding, path: event.target.value } : binding) })} /></label>
          <button type="button" onClick={() => change({ fileInputs: files.filter((_, i) => i !== index) })}>移除</button>
        </div>)}
        <button type="button" onClick={() => change({ fileInputs: [...files, { id: '', path: '' }] })}>添加文件输入</button>
      </fieldset>
      <p className="workflow-muted">{draft !== null ? '发起配置有未保存的修改。请先保存，再校验或正式启动。' : '可保存未填写完整的选项。校验和正式启动都读取服务器上已保存的发起配置与当前 Map。'}</p>
      <div className="workflow-prepared-actions"><button type="submit" disabled={busy || draft === null}>保存发起配置</button>{check}<button type="button" disabled={busy || draft !== null} onClick={() => void command('start')}>正式启动</button></div>
    </form> : <><AutomaticOptions preparation={preparation} />{check}</>}
    {busy && <p role="status">正在处理 Run…</p>}
    {error && <p className="workflow-alert" role="alert">{error}</p>}
    {result?.kind === 'valid' && <p role="status">校验通过，Workspace：{result.workspaceName}。正式启动时仍会重新校验。</p>}
    {result?.kind === 'rejected' && <div className="workflow-alert" role="alert"><p>{result.message}</p><ul>{result.issues.map((issue, index) => <li key={index}>{issue.nodeId && <>节点 <code>{issue.nodeId}</code>： </>}{issue.message}</li>)}</ul></div>}
  </div>
}
