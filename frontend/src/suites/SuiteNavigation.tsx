import { useState } from 'react'
import { NierButton } from '../app/NierButton'
import { NierTitleText } from '../app/NierTitleText'
import { harnessLabels, type Suite, type SuiteList } from '../controllers/suiteController'

type Host = Suite['harness']
export type Scope = Host | 'all'
const hosts = ['omp', 'pi'] as const

type NavigationProps = {
  data: SuiteList
  notice?: string
  current?: string
  fixed: boolean
  busy: boolean
  scope: Scope
  query: string
  onScope: (scope: Scope) => void
  onQuery: (query: string) => void
  onCreate: () => void
  onSelect: (suite: Suite) => void
  onRepair: (id: string) => void
  onFixed: () => void
}

export function SuiteNavigation({ data, notice, current, fixed, busy, scope, query, onScope, onQuery,
  onCreate, onSelect, onRepair, onFixed }: NavigationProps) {
  const needle = query.trim().toLowerCase()
  const matches = (text: string) => text.toLowerCase().includes(needle)
  const rows = data.suites.filter(suite => (scope === 'all' || suite.harness === scope) && (matches(suite.name) || matches(suite.id)))
  const errors = data.errors.filter(error => matches(error.id))
  return <section className="suites-list" aria-label="Suite 列表">
    <header className="work-actions">
      <h1><NierTitleText>Suite</NierTitleText></h1>
      <NierButton disabled={busy} onClick={onCreate} aria-label="创建 Suite"><span aria-hidden="true">＋</span>创建</NierButton>
    </header>
    {notice && <div role="status" className="suite-notice">{notice}</div>}
    <input className="suite-input" type="search" aria-label="搜索 Suite" placeholder="搜索名称或 ID…"
      value={query} onChange={event => onQuery(event.target.value)} />
    <div className="suites-filters" role="group" aria-label="按宿主筛选">
      {(['all', ...hosts] as const).map(host => <button type="button" key={host} aria-pressed={scope === host} onClick={() => onScope(host)}>
        {host === 'all' ? '全部' : harnessLabels[host]}
      </button>)}
    </div>
    <div className="suites-scroll" key={`${scope}:${needle}`}>
      {!rows.length && <p>{needle ? '没有匹配的 Suite。' : '尚未定义 Suite'}</p>}
      {rows.map(suite => <button className="work-option suites-row" type="button" key={suite.id} disabled={busy}
        aria-label={`${suite.name} · ${suite.id}`} aria-pressed={current === suite.id} onClick={() => onSelect(suite)}>
        <strong>{suite.name}</strong><span>{harnessLabels[suite.harness]}</span>
        <code>{suite.id}</code>
      </button>)}
      {errors.length > 0 && <section className="suites-errors" aria-label="配置错误">
        <h3>配置错误</h3>
        {errors.map(error => <div key={error.id}>
          <p>{error.message}</p>
          <NierButton disabled={busy} onClick={() => onRepair(error.id)}>修复 {error.id}</NierButton>
        </div>)}
      </section>}
    </div>
    <button className="suites-fixed-link" type="button" aria-label="固定扩展" aria-pressed={fixed} disabled={busy} onClick={onFixed}>
      <strong>固定扩展</strong><span>只读　›</span>
    </button>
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
