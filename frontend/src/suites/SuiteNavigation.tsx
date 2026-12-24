import { useMemo, useState, type ReactNode } from 'react'
import { NierButton } from '../app/NierButton'
import { NierTitleText } from '../app/NierTitleText'
import { harnessLabels, type Suite, type SuiteList } from '../controllers/suiteController'
import type { Capability } from './SuiteCapabilities'
import { SuiteDialog } from './SuiteDialog'
import { catalogEntries, HostMark, SuitePlate } from './SuitePlate'
import './suiteNavigation.css'

type Host = Suite['harness']
const hosts = ['omp', 'pi'] as const

type NavigationProps = {
  data: SuiteList
  notice: ReactNode
  current?: string
  workspace: boolean
  busy: boolean
  onCreate: (host: Host) => void
  onSelect: (suite: Suite, kind?: Capability) => void
  onRepair: (id: string) => void
  onBack: () => void
}

export function SuiteNavigation({ data, notice, current, workspace, busy, onCreate, onSelect, onRepair, onBack }: NavigationProps) {
  const [scope, setScope] = useState<Host | 'all'>('all')
  const [query, setQuery] = useState('')
  const [folded, setFolded] = useState({ omp: false, pi: false })
  const [collapsed, setCollapsed] = useState(false)
  const [drawer, setDrawer] = useState(false)
  const [fixed, setFixed] = useState(false)
  const [errorsOpen, setErrorsOpen] = useState(false)
  const groups = useMemo(() => {
    const entries = catalogEntries(data, query)
    return hosts.filter(host => scope === 'all' || host === scope).map(host => {
      const rows = entries.filter(({ suite }) => suite.harness === host)
      const names = new Set<string>()
      const duplicates = new Set<string>()
      for (const { suite } of rows) {
        if (names.has(suite.name)) duplicates.add(suite.name)
        names.add(suite.name)
      }
      return { host, rows, duplicates }
    }).filter(group => group.rows.length)
  }, [data, query, scope])
  const count = groups.reduce((sum, group) => sum + group.rows.length, 0)
  const filter = [scope === 'all' ? '' : harnessLabels[scope], query.trim()].filter(Boolean).join(' · ')
  const back = <NierButton className="suite-back" variant="quiet" onClick={onBack} disabled={busy} aria-label="返回 Suite 列表">
    <span aria-hidden="true">‹</span>全部 Suite</NierButton>

  if (workspace) {
    const switcher = <section className="suite-switcher" aria-label="Suite 切换">
      {filter && <div className="suite-active-filter">
        <span>筛选结果 · {count}</span><strong>{filter}</strong>
        <button type="button" aria-label="清除筛选" title="清除筛选" onClick={() => { setScope('all'); setQuery('') }}>×</button>
      </div>}
      <div className="suite-switch-list">
        {!count && <p>{filter ? '没有匹配的 Suite。' : '尚未定义 Suite'}</p>}
        {groups.map(({ host, rows, duplicates }) => <section key={host}>
          <h3>{harnessLabels[host]}</h3>
          {rows.map(({ suite }) => <button key={suite.id} type="button" className="work-option suite-row" disabled={busy}
            aria-label={`${suite.name} · ${suite.id}`} aria-pressed={current === suite.id} title={suite.id}
            onClick={() => { setDrawer(false); onSelect(suite) }}>
            <HostMark host={host} /><span>{suite.name}{duplicates.has(suite.name) && <code>{suite.id}</code>}</span>
          </button>)}
        </section>)}
      </div>
    </section>
    return <aside className="suite-rail" data-collapsed={collapsed}>
      <div className="work-actions">{back}
        <NierButton variant="quiet" className="suite-collapse" aria-expanded={!collapsed}
          aria-label={collapsed ? '展开侧栏' : '收起侧栏'} onClick={() => setCollapsed(!collapsed)}>{collapsed ? '»' : '«'}</NierButton>
        <NierButton variant="quiet" className="suite-mobile-switch" aria-haspopup="dialog" onClick={() => setDrawer(true)}>切换 Suite</NierButton>
      </div>
      {!collapsed && !drawer && switcher}
      {drawer && <SuiteDialog drawer title="切换 Suite" onClose={() => setDrawer(false)}>{switcher}</SuiteDialog>}
    </aside>
  }

  return <section className="suite-catalog" aria-label="Suite 列表">
    <header className="work-actions">
      <h1><NierTitleText>Suite</NierTitleText></h1>
      <NierButton variant="quiet" disabled={busy} aria-haspopup="dialog" onClick={() => setFixed(true)}>固定扩展</NierButton>
      <NierButton variant="primary" disabled={busy} onClick={() => onCreate(scope === 'pi' ? 'pi' : 'omp')} aria-label="创建 Suite"><span aria-hidden="true">＋</span>创建</NierButton>
    </header>
    {notice}
    {!!data.errors.length && <details className="suites-errors" open={errorsOpen} onToggle={event => setErrorsOpen(event.currentTarget.open)}>
      <summary>配置错误 · {data.errors.length}</summary>
      {data.errors.map(error => <div key={error.id}>
        <p>{error.message}</p>
        <NierButton disabled={busy} onClick={() => onRepair(error.id)}>修复 {error.id}</NierButton>
      </div>)}
    </details>}
    <div className="suite-search">
      <input className="suite-input" type="search" aria-label="搜索 Suite" placeholder="搜索名称、ID、资源路径或服务名称…"
        value={query} onChange={event => setQuery(event.target.value)} />
      <div className="suites-filters" role="group" aria-label="按宿主筛选">
        {(['all', ...hosts] as const).map(host => <button type="button" key={host} aria-pressed={scope === host} onClick={() => setScope(host)}>
          {host === 'all' ? '全部' : harnessLabels[host]}
        </button>)}
      </div>
    </div>
    {!count && <p>{filter ? '没有匹配的 Suite。' : '尚未定义 Suite'}</p>}
    {groups.map(({ host, rows }) => <section className="suite-group" key={host}>
      <h2><button type="button" aria-expanded={!folded[host]} onClick={() => setFolded({ ...folded, [host]: !folded[host] })}>
        {harnessLabels[host]} <small>{rows.length}</small><span aria-hidden="true">{folded[host] ? '+' : '−'}</span>
      </button></h2>
      {!folded[host] && <div className="suite-plates">
        {rows.map(entry => <SuitePlate key={entry.suite.id} {...entry} busy={busy} onSelect={onSelect} />)}
      </div>}
    </section>)}
    {fixed && <SuiteDialog title="固定扩展" onClose={() => setFixed(false)}><FixedExtensions data={data} /></SuiteDialog>}
  </section>
}

const roleNames = {
  standalone: '普通独立Agent', manager: '管理者', node: 'workflow节点', chief: '需求分流者', 'chief-delegated': 'chief 直接委派的 Agent',
}

export function FixedExtensions({ data }: { data: SuiteList }) {
  const [host, setHost] = useState<Host>('omp')
  const extensions = data.fixedExtensions.filter(item => item.harness === host)
  return <section className="suites-fixed" aria-label="Task 固定扩展">
    <h2>Task 固定扩展</h2>
    <p>按宿主、执行角色和实际委派关联加载，不受 Suite 选择影响。这里只展示已配置的入口，不表示已连接或正在运行。</p>
    <div className="suites-filters" role="group" aria-label="固定扩展宿主">
      {hosts.map(item => <button type="button" key={item} aria-pressed={host === item} onClick={() => setHost(item)}>{harnessLabels[item]}</button>)}
    </div>
    {extensions.length ? <ul>{extensions.map(extension => <li key={extension.id}>
      <strong>{extension.label}</strong>{extension.label !== extension.id && <> · <code>{extension.id}</code></>}
      <div><code>{extension.entrypoint}</code></div>
      <span>适用：{extension.roles.map(role => roleNames[role]).join('、') || '无适用角色'}</span>
    </li>)}</ul> : <p>此宿主暂无固定扩展。</p>}
  </section>
}
