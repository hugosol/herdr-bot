import { harnessLabels, type Suite, type SuiteList } from '../controllers/suiteController'
import { byHost, capabilities, shortPath, type Capability } from './SuiteCapabilities'

export function HostMark({ host }: { host: Suite['harness'] }) {
  return <svg className="suite-mark" viewBox="0 0 56 56" fill="none" stroke="currentColor" strokeWidth="1.4" aria-hidden="true">
    {host === 'omp' ? <>
      <path d="M28 2 54 28 28 54 2 28Z" /><path opacity=".45" d="M28 7 49 28 28 49 7 28Z" />
      <path d="m28 13 13 7.5v15L28 43l-13-7.5v-15zM15 20.5 28 28l13-7.5M28 28v15" strokeWidth="2" />
      <path d="m28 13 13 7.5L28 28l-13-7.5z" fill="currentColor" opacity=".19" />
    </> : <>
      <circle cx="28" cy="28" r="23" /><circle cx="28" cy="28" r="18.5" strokeDasharray="1.5 3" />
      <path d="M28 0v10m0 36v10M0 28h10m36 0h10" />
      <path fill="currentColor" stroke="none" d="M15 26q2-7 8-7h17l-1 4h-5q-1 8 0 11 1 3 6-1-1 6-6 6-6 0-3-16h-6q-1 16-5 16-5-1 0-6 2-3 2-10-3 0-7 3" />
    </>}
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
