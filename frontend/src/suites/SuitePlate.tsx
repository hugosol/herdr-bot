import { harnessLabels, type Suite, type SuiteList } from '../controllers/suiteController'
import { byHost, capabilities, shortPath, type Capability } from './SuiteCapabilities'

export function HostMark({ host }: { host: Suite['harness'] }) {
  return <svg className="suite-mark" viewBox="0 0 32 32" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinejoin="round" aria-hidden="true">
    {host === 'omp'
      ? <>
        <path fill="currentColor" stroke="none" d="M0 4 9 9v6l-7-4zm32 0-9 5v6l7-4zM3 15l6 3 3 7-6-4zm26 0-6 3-3 7 6-4z" />
        <path d="M16 3 21 9v10l-5 10-5-10V9zM13 12h6m-5 0v5m4-5v5" />
      </>
      : <path strokeLinecap="round" d="M16 28C12 17 3 20 1 6q10 4 15 15Q21 10 31 6c-2 14-11 11-15 22ZM11 5h10m-7 0-2 7m6-7 2 7" />}
  </svg>
}

type Slot = { kind: Capability; count: number; match?: string }
export type CatalogEntry = { suite: Suite; slots: Slot[] }

export function catalogEntries(data: SuiteList, query: string) {
  const needle = query.trim().toLowerCase()
  const matches = (text: string) => text.toLowerCase().includes(needle)
  const entries: CatalogEntry[] = []
  for (const suite of data.suites) {
    const slots: Slot[] = []
    for (const kind of byHost[suite.harness]) {
      const values = kind === 'skills' || kind === 'extensions' ? suite[kind]
        : kind === 'prompts' ? (suite.harness === 'pi' ? suite.prompts : undefined)
          : data.nativeNames?.[suite.id]?.[kind]
      if (values?.length) slots.push({ kind, count: values.length, match: needle ? values.find(matches) : undefined })
    }
    if (!needle || matches(suite.name) || matches(suite.id) || slots.some(slot => slot.match)) entries.push({ suite, slots })
  }
  return entries.sort((a, b) => a.suite.name.localeCompare(b.suite.name, 'zh-CN') || a.suite.id.localeCompare(b.suite.id))
}

type Props = CatalogEntry & { busy: boolean; onSelect: (suite: Suite, kind?: Capability) => void }

export function SuitePlate({ suite, slots, busy, onSelect }: Props) {
  const label = `${suite.name} · ${suite.id}`
  const hit = slots.find(slot => slot.match)
  return <article className="suite-plate" data-host={suite.harness}>
    <button type="button" className="suite-plate-main" aria-label={label} title={label} disabled={busy} onClick={() => onSelect(suite)}>
      <span className="suite-stamp"><HostMark host={suite.harness} />{harnessLabels[suite.harness]}</span>
      <span className="suite-inscription"><strong>{suite.name}</strong><code>{suite.id}</code></span>
      <svg className="suite-enter" viewBox="0 0 20 20" width="17" height="17" fill="none" stroke="currentColor" strokeWidth="1.5" aria-hidden="true"><path d="M4 16 16 4M5 4h11v11" /></svg>
    </button>
    <div className="suite-slots">
      {slots.map(({ kind, count, match }) => {
        const [title, unit, icon] = capabilities[kind]
        return <button key={kind} type="button" data-kind={kind} data-match={!!match} disabled={busy}
          aria-label={`${label} · ${title}`} title={`${title} · ${count} ${unit}`} onClick={() => onSelect(suite, kind)}>
          <svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinejoin="round" aria-hidden="true"><path d={icon} /></svg>
          {count}
        </button>
      })}
      {!slots.length && <span>未配置</span>}
      {suite.harness === 'pi' && suite.codemode === 'only' && <small>ONLY</small>}
    </div>
    {hit?.match && <div className="suite-hit">{capabilities[hit.kind][0]} · {shortPath(hit.match)}</div>}
  </article>
}
