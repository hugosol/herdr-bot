import { useEffect, useMemo, useState, type ReactNode } from 'react'
import { ConfigSession, createConfigSession, DetailList, DetailName, Disclosure, FilterView, Icon, IssueFilter, type ConfigNavigation } from './DetailList'
import { InspectorHeading } from '../app/InspectorHeading'
import { NierButton } from '../app/NierButton'
import { loadConfig, type ConfigDiagnostic, type ConfigSnapshot, type SourceTree } from '../controllers/configController'
import { ConfigBrowser } from './ConfigBrowser'
import { EnvironmentPanel } from './EnvironmentPanel'
import './configPanel.css'

const diagnosticLabels = new Map([
  ['error', '配置错误'],
  ['conflict', '配置声明冲突'],
  ['unset', '待填项'],
  ['dependency', '引用依赖'],
  ['override', '本机覆盖'],
  ['added', '本次新增'],
  ['filled', '本次填充'],
])

const unavailableLabels = {
  unset: '未填写',
  dependency: '引用失败',
  invalid: '配置无效',
  inactive: '未生效（仅配置模式）',
  missing: '缺少配置',
}

function severity(kind: string) {
  switch (kind) {
    case 'error': case 'required': case 'invalid': case 'conflict': return 'error'
    case 'unset': case 'dependency': case 'missing': return 'warning'
  }
}

function DiagnosticInfo({ item }: { item: ConfigDiagnostic }) {
  const { key, message, sources, comparison } = item
  return <>
    {key && <code>{key}</code>}
    {comparison?.overridden && <span className="config-badge config-badge--info">本机覆盖</span>}
    {comparison?.conflict && <span className="config-badge config-badge--error">声明冲突</span>}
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
      </>}
    </dl>}
  </>
}

// A conflicting key can be both a leaf and a branch. Filter the two independently.
function declarations(tree: SourceTree, onlyIssues: boolean, prefix = ''): { rows: ReactNode[]; count: number } {
  const rows: ReactNode[] = []
  let count = 0
  for (const [label, { item, children }] of tree) {
    const level = item?.comparison.conflict ? 'error' : item && severity(item.comparison.state)
    if (item && (!onlyIssues || level)) {
      count++
      rows.push(<Disclosure key={item.key} identity={`source:${item.key}`} className="config-detail" aria-label={item.key} data-severity={level}>
        <summary>
          <DetailName label={label} required={item.comparison.required}>{level && <Icon name={level} />}</DetailName>
          <span className="config-effective">
            {item.comparison.state === 'effective' ? item.comparison.effective
              : <span className="config-badge">{unavailableLabels[item.comparison.state]}</span>}
          </span>
        </summary>
        <div className="config-comparison"><DiagnosticInfo item={item} /></div>
      </Disclosure>)
    }
    if (children) {
      const path = `${prefix}.${label}`
      const branch = declarations(children, onlyIssues, path)
      if (!branch.count) continue
      count += branch.count
      rows.push(<Disclosure key={path} identity={`branch:${path}`} open className="config-branch">
        <summary>{label}<Icon name="warning" /></summary>
        <div className="config-sources">{branch.rows}</div>
      </Disclosure>)
    }
  }
  return { rows, count }
}

function DiagnosticGroup({ kind, label, items }: { kind: string; label: string; items: ConfigDiagnostic[] }) {
  const level = severity(kind)
  return <Disclosure identity={`diagnostic:${kind}`} aria-label={label} data-kind={kind} open={kind !== 'added' && kind !== 'filled'}>
    <summary>{label} <span>{items.length}</span>{level && <Icon name={level} />}</summary>
    <ul>{items.map((item, index) => <li key={index} data-severity={level}><DiagnosticInfo item={item} /></li>)}</ul>
  </Disclosure>
}

function ConfigDiagnostics({ snapshot: { diagnostics, sources } }: { snapshot: ConfigSnapshot }) {
  const [onlyIssues, setOnlyIssues] = useState(false)
  const tree = useMemo(() => declarations(sources, onlyIssues), [sources, onlyIssues])
  const groups = new Map<string, ConfigDiagnostic[]>()
  for (const kind of diagnosticLabels.keys()) groups.set(kind, [])
  for (const diagnostic of diagnostics) {
    const items = groups.get(diagnostic.kind)
    if (items) items.push(diagnostic)
    else groups.set(diagnostic.kind, [diagnostic])
  }
  const visible = Array.from(groups).filter(([kind, items]) => items.length && (!onlyIssues || severity(kind)))
  return <section className="inspector-sheet config-diagnostics" aria-label="配置诊断">
    <div className="inspector-bar">
      <h2><Icon name="diagnostic" />配置诊断</h2>
      <IssueFilter active={onlyIssues} onChange={setOnlyIssues} />
    </div>
    <FilterView active={onlyIssues}>
      {visible.map(([kind, items]) => <DiagnosticGroup key={kind} kind={kind} label={diagnosticLabels.get(kind) ?? kind} items={items} />)}
      {tree.count > 0 && <DetailList title="声明来源" count={tree.count}>
        <div className="config-source-head"><span>配置项</span><span>当前生效值</span></div>
        <div className="config-sources">{tree.rows}</div>
      </DetailList>}
      {!visible.length && !tree.count && <p className="inspector-note">未发现配置异常。</p>}
    </FilterView>
  </section>
}

type ConfigState =
  | { kind: 'loading'; snapshot?: never }
  | { kind: 'error'; message: string; snapshot?: never }
  | { kind: 'ready'; snapshot: ConfigSnapshot }

export function ConfigPanel({ configOnly = false, session }: { configOnly?: boolean; session?: ConfigNavigation }) {
  const [navigation] = useState(() => session ?? createConfigSession())
  const [state, setState] = useState<ConfigState>({ kind: 'loading' })
  const { snapshot } = state

  useEffect(() => {
    if (state.kind !== 'loading') return
    const abort = new AbortController()
    void loadConfig(abort.signal).then(snapshot => {
      if (!abort.signal.aborted) setState({ kind: 'ready', snapshot })
    }, (error: Error) => {
      if (!abort.signal.aborted) setState({ kind: 'error', message: error.message })
    })
    return () => abort.abort()
  }, [state.kind])

  return <ConfigSession.Provider value={navigation}><div className="inspector config-panel">
    <InspectorHeading title="Config" meta={configOnly ? <strong>仅配置模式</strong> : '只读配置'} />
    <p className="config-panel__snapshot">本次启动快照 · 修改配置后请重启 Pi-Argonauts。</p>
    {snapshot && snapshot.blockers.length > 0 && <div className="inspector-sheet config-diagnostics config-blockers">
      <DiagnosticGroup kind="required" label="阻止正常启动" items={snapshot.blockers} />
    </div>}
    {state.kind === 'error' && <div className="inspector-note" role="alert">
      {state.message} <NierButton onClick={() => setState({ kind: 'loading' })}>重试读取配置</NierButton>
    </div>}
    {state.kind === 'loading' && <p className="inspector-note" role="status">正在读取配置……</p>}
    <EnvironmentPanel configLoaded={state.kind !== 'loading'}>
      {snapshot && (snapshot.diagnostics.length > 0 || snapshot.sourceCount > 0) && <ConfigDiagnostics snapshot={snapshot} />}
    </EnvironmentPanel>
    {snapshot && <ConfigBrowser files={snapshot.files} />}
  </div></ConfigSession.Provider>
}
