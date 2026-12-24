import type { Suite } from '../controllers/suiteController'

const armor = <g fill="currentColor" stroke="none">
  <path d="M32-29 97-67 82-27 39-6ZM38 3 80-16 65 17 32 32ZM30 40 58 28 36 60 12 75Z" />
  <path fill="var(--nier-ground)" d="M43-17 87-54 81-39ZM41 20 69-4 64 7ZM29 52 49 37 44 45Z" opacity=".7" />
  <path d="M38-41 79-65M43-4 77-21M29 36 56 23" fill="none" stroke="currentColor" strokeWidth="2" />
  <circle cx="47" cy="-27" r="2" fill="var(--nier-ground)" />
</g>

// Matching path commands let the browser interpolate each feather, keeping the roots anchored.
function PiWings({ folded }: { folded: boolean }) {
  const wing = <g strokeLinecap={folded ? 'butt' : 'round'} strokeLinejoin={folded ? 'miter' : 'round'}>
    <path strokeWidth="3.5" fill="var(--nier-positive)" fillOpacity={folded ? .13 : 0} d={folded
      ? 'M0 73Q10 35 36 8Q65-24 39-84Q38-34 18-5L0 20'
      : 'M0 73Q13 33 43 12Q81-8 96-68Q45-50 22-14L0 20'} />
    <path strokeWidth="2.6" d={folded
      ? 'M43-57Q48-24 16 13M43-24Q36-4 9 31M32 4Q18 16 8 44M22 44 6 80'
      : 'M85-55Q62-18 17 17M70-19Q38-4 10 34M47 8Q27 18 9 46M21 44 8 76'} />
    <path strokeWidth={folded ? 3.5 : 2} stroke={folded ? 'var(--nier-positive)' : 'currentColor'} d={folded
      ? 'M49-53 55-61 58-65M57-31 72-10 51 12M42 23 35 41 17 60'
      : 'M61-43 71-60 81-76M67 13 79 4 91-5M37 39 47 33 57 26'} />
    <g strokeWidth="2" fill={folded ? 'var(--nier-positive)' : 'var(--nier-ground)'}>
      <circle cx={folded ? 60 : 82} cy={folded ? -68 : -79} r="3" />
      <circle cx={folded ? 72 : 94} cy={folded ? -10 : -7} r="3" />
      <circle cx={folded ? 35 : 60} cy={folded ? 41 : 24} r="3" />
    </g>
  </g>
  return <g className="suite-wings">{wing}<g transform="scale(-1 1)">{wing}</g></g>
}

const mechanical = <>
  <circle r="112" strokeDasharray="1 5.28" strokeWidth="4" opacity=".62" />
  <circle r="104" opacity=".45" />
  <path d="M-85-60A104 104 0 0 1-24-101M24-101A104 104 0 0 1 85-60M-85 60A104 104 0 0 0-27 100M27 100A104 104 0 0 0 85 60" strokeWidth="4" />
  {armor}<g transform="scale(-1 1)">{armor}</g>
  <path d="M0-70 33-35 29 28 0 83-29 28-33-35Z" fill="var(--nier-raised)" strokeWidth="3" />
  <path d="M0-56 23-29 19 22 0 61-19 22-23-29Z" strokeWidth="2" />
  <path d="M-14-12H14M-7-12V15M7-12V15" strokeWidth="5" />
  <path fill="currentColor" d="M0-102 5-90 0-78-5-90ZM0-43 6-30H-6ZM0 46 6 29H-6Z" />
  <path d="M-33-35-23-29M33-35 23-29M-29 28-19 22M29 28 19 22M0 88V119" strokeWidth="2" />
</>

const light = <>
  <circle r="109" strokeDasharray="1 7.15" strokeWidth="3" />
  <path d="M-65-76A100 100 0 0 1 65-76M-95 31A100 100 0 0 0-20 98M95 31A100 100 0 0 1 20 98" strokeWidth="1.6" opacity=".7" />
  <path d="M0-81 24-42 0-4-24-42Z" strokeWidth="3" />
  <path d="M-12-46Q-10-50-6-50H12M-4-50Q-4-36-9-32M5-50Q5-34 10-32" strokeWidth="4" />
  <path d="M0-98V-81M0 20V95" /><circle cy="-101" r="3" /><circle cy="99" r="4" />
</>

export function SuiteOrbit({ host, codemodeOnly }: { host: Suite['harness']; codemodeOnly: boolean }) {
  const heavy = host === 'omp'
  return <>
    <svg className="suite-orbit" viewBox="0 0 500 400" preserveAspectRatio="none" aria-hidden="true" fill="none" stroke="currentColor">
      <g transform="translate(250 200) rotate(-13)">
        <path d="M-246 0H246M0-188V188" strokeDasharray="3 7" opacity=".45" />
        <ellipse rx="218" ry="161" strokeWidth={heavy ? 1.5 : 1} />
        {heavy ? <>
          <ellipse rx="227" ry="170" opacity=".58" />
          <ellipse rx="208" ry="152" strokeDasharray="1 5" strokeWidth="4" />
          <ellipse rx="227" ry="170" strokeDasharray="48 86 5 12 5 155" strokeWidth="3" />
        </> : <ellipse rx="230" ry="172" strokeDasharray="120 36 4 12" />}
        <ellipse rx="174" ry="86" transform="rotate(39)" opacity=".54" />
        <g fill="var(--nier-ink)" stroke="var(--nier-raised)" strokeWidth="1.5">
          <circle className="suite-tracer" r="4.5" />
          <circle className="suite-tracer" r="3.5" />
        </g>
      </g>
    </svg>
    <svg className="suite-core" viewBox="-120 -120 240 240" aria-hidden="true" fill="none" stroke="currentColor" strokeLinejoin="round">
      {heavy ? mechanical : <>{light}<PiWings folded={codemodeOnly} /></>}
    </svg>
  </>
}
