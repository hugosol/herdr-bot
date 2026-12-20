import { useEffect, useId, useState } from 'react'
import { InspectorHeading } from '../app/InspectorHeading'
import { NierButton } from '../app/NierButton'
import { loadConfig, type ConfigDiagnostic, type ConfigSnapshot } from '../controllers/configController'
import { configLabel, type ConfigNodes } from './configTree'
import { EnvironmentPanel } from './EnvironmentPanel'
import './configPanel.css'

function ConfigTree({ nodes, nested = false }: { nodes: ConfigNodes; nested?: boolean }) {
  return <div className={nested ? 'config-panel__tree inspector-branch' : 'config-panel__tree'}>
    {Array.from(nodes, ([key, node]) => {
      const label = configLabel(key)
      const identity = `${typeof key}:${key}`
      return node.kind === 'group'
        ? <details key={identity} className="config-panel__group" open>
          <summary>{label}</summary>
          <ConfigTree nodes={node.children} nested />
        </details>
        : <dl key={identity} className="config-panel__value">
          <dt>{label}</dt>
          <dd>{typeof node.value === 'string' ? node.value : JSON.stringify(node.value)}</dd>
        </dl>
    })}
  </div>
}

const diagnosticLabels = new Map([
  ['required', '阻止正常启动'],
  ['error', '配置错误'],
  ['conflict', '配置声明冲突'],
  ['unset', '待填项'],
  ['dependency', '引用依赖'],
  ['override', '本机覆盖'],
  ['added', '本次新增'],
  ['filled', '本次填充'],
  ['source', '声明来源'],
])

const unavailableLabels = {
  unset: '未填写',
  dependency: '引用失败',
  invalid: '配置无效',
  inactive: '未生效（仅配置模式）',
  missing: '缺少配置',
}

function DiagnosticItem({ item }: { item: ConfigDiagnostic }) {
  const { key, message, sources, comparison } = item
  return <li>
    {key && <code>{key}</code>}
    {comparison?.overridden && <span className="config-badge config-badge--info">本机覆盖</span>}
    {comparison?.conflict && <span className="config-badge">声明冲突</span>}
    {!comparison && message && <p>{message}</p>}
    {(sources.length > 0 || comparison) && <dl>
      {sources.map(([source, value], i) => <div key={i}>
        <dt>{source}</dt><dd>{value}</dd>
      </div>)}
      {comparison && <>
        <div className="config-source__local">
          <dt title={comparison.localFile}>本机值 · {comparison.localFile.split(/[\\/]/).at(-1)}</dt>
          <dd>{comparison.local ?? '无本机值'}</dd>
        </div>
        <div className="config-source__effective">
          <dt>当前生效值</dt>
          <dd>{comparison.state === 'effective' ? comparison.effective
            : <span className="config-badge">{unavailableLabels[comparison.state]}</span>}</dd>
        </div>
      </>}
    </dl>}
  </li>
}

function ConfigDiagnostics({ diagnostics }: { diagnostics: ConfigDiagnostic[] }) {
  const groups = new Map<string, ConfigDiagnostic[]>()
  for (const kind of diagnosticLabels.keys()) groups.set(kind, [])
  for (const diagnostic of diagnostics) {
    const items = groups.get(diagnostic.kind)
    if (items) items.push(diagnostic)
    else groups.set(diagnostic.kind, [diagnostic])
  }
  return <section className="inspector-sheet config-diagnostics" aria-label="配置诊断">
    <h2 className="inspector-bar">配置诊断</h2>
    {Array.from(groups, ([kind, items]) => {
      if (!items.length) return null
      const label = diagnosticLabels.get(kind) ?? kind
      return <details key={kind} aria-label={label} data-kind={kind}
        open={kind !== 'source' && kind !== 'added' && kind !== 'filled'}>
        <summary>{label} <span>{items.length}</span></summary>
        <ul>{items.map((item, index) => <DiagnosticItem key={index} item={item} />)}</ul>
      </details>
    })}
  </section>
}

function TaskIssues({ issues }: { issues: ConfigSnapshot['taskIssues'] }) {
  return <ul>{issues.map(issue => issue.code === 'task-id-conflict'
    ? <li key={`conflict:${issue.id}`}>
      <strong>Task ID 冲突</strong> <code>{issue.id}</code>
      <dl>{issue.sources.map(({ path, name, index }) => <div key={`${path}:${index}`}>
        <dt>{name}</dt><dd><span>{path}</span> · 第 {index + 1} 项</dd>
      </div>)}</dl>
    </li>
    : <li key={issue.path}>
      <strong>{issue.code === 'tasks-corrupt' ? '文件损坏' : '无法读取'}</strong> <code>{issue.path}</code>
      <p>{issue.message}</p>
    </li>)}</ul>
}

type ConfigState =
  | { kind: 'loading'; snapshot?: ConfigSnapshot }
  | { kind: 'error'; message: string; snapshot?: ConfigSnapshot }
  | { kind: 'ready'; snapshot: ConfigSnapshot }

export function ConfigPanel({ configOnly = false }: { configOnly?: boolean }) {
  const [state, setState] = useState<ConfigState>({ kind: 'loading' })
  const { snapshot } = state
  const fileId = useId()

  useEffect(() => {
    if (state.kind !== 'loading') return
    const abort = new AbortController()
    void loadConfig(abort.signal).then(snapshot => {
      if (!abort.signal.aborted) setState({ kind: 'ready', snapshot })
    }, (error: Error) => {
      if (!abort.signal.aborted) setState({ kind: 'error', message: error.message, snapshot: state.snapshot })
    })
    return () => abort.abort()
  }, [state])

  function jumpToFile(id: string) {
    const heading = document.getElementById(id)
    heading?.focus({ preventScroll: true })
    heading?.scrollIntoView({ block: 'start' })
  }

  return <div className="inspector config-panel">
    <InspectorHeading title="Config" meta="只读配置">
      {snapshot && snapshot.files.length > 1 && <nav className="config-index" aria-label="定位配置文件">
        {snapshot.files.map((file, index) => <NierButton key={index} title={file.path}
          onClick={() => jumpToFile(`${fileId}-${index}`)}>
          {file.path.split(/[\\/]/).at(-1)}
        </NierButton>)}
      </nav>}
    </InspectorHeading>
    <p className="config-panel__snapshot">
      {configOnly && <strong>仅配置模式</strong>}
      配置诊断、主配置和本机配置为本次启动快照。修改配置后，请重启 herdr-bot。
    </p>
    {snapshot ? <section className="inspector-sheet config-diagnostics config-tasks" aria-label="Task 定义">
      <div className="inspector-bar">
        <h2>Task 定义</h2>
        <span role="status">
          {state.kind === 'loading' && '正在重新读取……'}
          {state.kind === 'error' && '仍显示上次读取结果'}
          {state.kind === 'ready' && <>最近一次读取：{snapshot.taskIssues.length ? `${snapshot.taskIssues.length} 个问题` : '未发现问题'}</>}
        </span>
        <span>修复后重新读取即可，无需重启。</span>
        <NierButton disabled={state.kind === 'loading'} onClick={() => setState({ kind: 'loading', snapshot })}>
          重新读取 Task 定义
        </NierButton>
      </div>
      {state.kind === 'error' && <p className="inspector-note" role="alert">{state.message}</p>}
      {snapshot.taskIssues.length > 0 && <TaskIssues issues={snapshot.taskIssues} />}
    </section> : state.kind === 'error' ? <div className="inspector-note" role="alert">
      {state.message} <NierButton onClick={() => setState({ kind: 'loading' })}>重试读取配置</NierButton>
    </div> : <p className="inspector-note" role="status">正在读取配置……</p>}
    <EnvironmentPanel />
    {snapshot && snapshot.diagnostics.length > 0 && <ConfigDiagnostics diagnostics={snapshot.diagnostics} />}
    {snapshot && (snapshot.files.length === 0
      ? <p className="inspector-note">尚无配置文件。</p>
      : snapshot.files.map((file, index) => {
        const heading = `${fileId}-${index}`
        return <section key={index} className="inspector-sheet config-panel__file" aria-labelledby={heading}>
          <h2 id={heading} className="inspector-bar config-panel__path" tabIndex={-1}>{file.path}</h2>
          {file.error !== null && <p className="inspector-note" role="alert">{file.error}</p>}
          {file.nodes.size > 0 ? <ConfigTree nodes={file.nodes} />
            : file.error === null && <p className="inspector-note">此文件没有配置项。</p>}
        </section>
      }))}
  </div>
}
