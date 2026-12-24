import type { Capability } from './SuiteCapabilities'

const frame = <g strokeWidth="1.4">
  <path d="M0-50 39-16V16L0 50-39 16V-16Z" opacity=".78" />
  <g className="suite-etch" strokeWidth="1">
    <path d="M0-57 45-19V19L0 57-45 19V-19Z" opacity=".58" />
    <path d="M-45-11v-8l12-10m66 0 12 10v8M-45 11v8l12 10m66 0 12-10v-8" strokeWidth="2" />
    <circle r="32" strokeDasharray="1 4.03" opacity=".75" />
    <path d="M0-54v14m0 80v14M-52 0h18m68 0h18M-42-5V5M42-5V5" />
    <path d="M0-61 4-55 0-49-4-55ZM0 61 4 55 0 49-4 55Z" fill="currentColor" />
  </g>
</g>

const emblems = {
  skills: <>
    <path d="M0 22V-12Q-10-22-23-18V13Q-10 10 0 22ZM0-12Q10-22 23-18V13Q10 10 0 22" />
    <path d="M-18-11Q-11-13-5-7M-18-4Q-11-6-5 0M-18 3Q-11 1-5 7M18-11Q11-13 5-7M18-4Q11-6 5 0M18 3Q11 1 5 7" strokeWidth="1.6" />
    <path className="suite-etch" d="M-27-13V17Q-12 14-2 25H2Q12 14 27 17V-13" strokeWidth="1.4" />
    <path className="suite-book-star" d="M0-30 3-25 8-23 3-21 0-16-3-21-8-23-3-25Z" stroke="none" fill="currentColor" />
  </>,
  extensions: <>
    <g className="suite-gear">
      <path d="M-6-27H6L8-20 14-16 21-18 27-8 21-4V4L27 8 21 18 14 16 8 20 6 27H-6L-8 20-14 16-21 18-27 8-21 4V-4L-27-8-21-18-14-16-8-20Z" />
      <circle r="15" />
      <path className="suite-etch" d="M-3-23H3M18-14l3 5m0 18-3 5M3 23H-3M-18 14l-3-5m0-18 3-5" strokeWidth="1.5" />
    </g>
    <path d="M0-10 9 0 0 10-9 0Z" /><circle r="2.3" fill="currentColor" />
  </>,
  mcp: <>
    <path d="M-3-16-17 8M3-16 17 8M-14 13H14M0-14V-9M-15 10-6 4M15 10 6 4M0-9 9 0 0 9-9 0Z" />
    <path className="suite-etch" d="M-29 19l4-3m50 0 4 3M0-31v5M-11-8l3 2M11-8 8-6M0 16v5" strokeWidth="1.4" />
    <circle cy="-21" r="6.5" /><circle cx="20" cy="13" r="6.5" /><circle cx="-20" cy="13" r="6.5" />
    <circle r="2.5" fill="currentColor" />
    <g className="suite-nodes" fill="currentColor" stroke="none">
      <circle cy="-21" r="3.5" /><circle cx="20" cy="13" r="3.5" /><circle cx="-20" cy="13" r="3.5" />
    </g>
  </>,
  lsp: <>
    <circle r="24" />
    <g className="suite-dial">
      <path d="M0-30v8M0 30v-8M-30 0h8m52 0h-8" />
      <circle className="suite-etch" r="27.5" strokeDasharray="1 6.2" strokeWidth="3" />
    </g>
    <path d="M-8-10-19 0-8 10M8-10 19 0 8 10M5-17-5 17" strokeWidth="2.6" />
  </>,
  dap: <>
    <circle r="23" /><circle r="14" /><circle r="6" /><circle r="1.6" fill="currentColor" />
    <path className="suite-etch" d="M-16-16l6 6M16 16l-6-6M-16 16l6-6M16-16l-6 6" strokeWidth="1.4" />
    <path className="suite-sight" d="M0-30v20M0 30v-20M-30 0h20m40 0H10" strokeWidth="2.6" />
  </>,
  prompts: <>
    <path className="suite-quill" d="M-20 22Q-6 1 16-16M-12 11Q-10-17 24-25Q25-10 15-1L9 0 12 2Q3 11-12 11ZM-6 4V-6M2-3 4-14M-5 4 3 3" />
    <path d="M-21 25H12m5 0h3" />
  </>,
}

export function SuiteCrest({ kind }: { kind: Capability }) {
  return <svg className="suite-crest" style={{ viewTransitionName: `suite-crest-${kind}` }} viewBox="-54 -63 108 126" aria-hidden="true" fill="none"
    stroke="currentColor" strokeWidth="2.1" strokeLinecap="round" strokeLinejoin="round">
    {frame}{emblems[kind]}
  </svg>
}

const inlay = <svg className="suite-corner" width="51" height="36" aria-hidden="true" stroke="currentColor" fill="none">
  <path d="M1 36V12.5L12.5 1H51" strokeWidth="2" />
  <path d="M7.5 32V15.5L15.5 7.5H46" opacity=".66" />
</svg>
const bracket = <svg className="suite-corner" width="25" height="25" aria-hidden="true" stroke="currentColor" fill="none">
  <path d="M1 25V1H25" strokeWidth="2" />
  <path d="M5.5 17V5.5H17" opacity=".68" />
</svg>

export function SuiteCorners({ kind }: { kind: Capability }) {
  if (kind === 'skills' || kind === 'extensions') return <>{inlay}{inlay}</>
  if (kind === 'mcp') return <>{bracket}{bracket}{bracket}{bracket}</>
  return null
}
