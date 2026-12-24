import { useLayoutEffect, useRef, useState } from 'react'
import { flushSync } from 'react-dom'
import { NierButton } from '../app/NierButton'
import type { Suite } from '../controllers/suiteController'
import { SuiteCorners, SuiteCrest } from './SuiteCrest'
import { FileEditor, ResourceEditor, type EditProps } from './SuiteFields'
import type { Editor } from './suiteDraft'
import './SuiteCapabilities.css'

export type Capability = 'skills' | 'extensions' | 'mcp' | 'lsp' | 'dap' | 'prompts'
export const capabilities: Record<Capability, readonly [title: string, unit: string, iconPath: string]> = {
  skills: ['Skills', '个来源', 'M3 7l9-5 9 5-9 5z M3 12l9 5 9-5 M3 17l9 5 9-5'],
  extensions: ['Extensions', '个入口', 'M3 3h7a2.5 2.5 0 1 1 5 0h5v6a2.5 2.5 0 1 0 0 5v7h-6a2.5 2.5 0 1 0-5 0H3v-7a2.5 2.5 0 1 0 0-5z'],
  mcp: ['MCP', '个服务', 'M9 9h6v6H9z M2 2h5v5H2z M17 2h5v5h-5z M10 19h4v4h-4z M7 7l2 2m6 0 2-2m-5 8v4'],
  lsp: ['LSP', '个服务', 'M7 6l-6 6 6 6m10-12 6 6-6 6M14 3l-4 18'],
  dap: ['DAP', '个调试器', 'M6 8h12v7a6 6 0 0 1-12 0z M9 8V5a3 3 0 0 1 6 0v3M2 5l4 4m12 0 4-4M2 13h4m12 0h4M2 21l4-4m12 0 4 4m-10-5v6'],
  prompts: ['Prompt Templates', '个路径', 'M5 2h10l4 4v16H5z M14 2v5h5M8 11h8m-8 4h8m-8 4h5'],
}
const nativeKeys = { mcp: 'mcpServers', lsp: 'servers', dap: 'adapters' } as const
type Native = keyof typeof nativeKeys
export const byHost: Record<Suite['harness'], Capability[]> = {
  omp: ['skills', 'extensions', 'mcp', 'lsp', 'dap'],
  pi: ['skills', 'extensions', 'mcp', 'prompts'],
}

function nativeConfig(kind: Native, raw: string): Record<string, unknown> | null {
  try {
    const values = JSON.parse(raw)?.[nativeKeys[kind]]
    if (values && typeof values === 'object' && !Array.isArray(values)) return values
  } catch { /* An unfinished draft is still editable. */ }
  return null
}

function describe(kind: Capability, editor: Editor) {
  const fields = editor.fields!
  const unit = capabilities[kind][1]
  if (kind === 'mcp' || kind === 'lsp' || kind === 'dap') {
    const file = `${kind}.json` as const
    const changed = editor.edits[file] !== undefined
    const text = editor.edits[file] ?? editor.source?.files[file]?.text
    if (!text?.trim()) return { items: [], count: changed && editor.source?.files[file] ? '待删除' : '未配置', changed }
    const config = nativeConfig(kind, text)
    if (!config) return { items: [file], count: '格式有误', changed }
    const items = Object.keys(config)
    return { items, count: `${items.length} ${unit}`, changed }
  }
  const items = fields[kind].split('\n').map(line => line.trim()).filter(Boolean)
  return { items, count: items.length ? `${items.length} ${unit}` : '未配置', changed: fields[kind] !== (editor.original?.[kind] ?? '') }
}

export function shortPath(path: string) {
  const parts = path.split(/[\\/]/).filter(Boolean)
  const last = parts.at(-1) ?? path
  if (last === 'SKILL.md' && parts.length > 1) return `${parts.at(-2)}/${last}`
  return last.match(/^\$\{.*\.([^.}]+)\}$/)?.[1] ?? last
}

function Sample({ kind, items, changed }: { kind: Capability; items: string[]; changed: boolean }) {
  const core = kind === 'skills' || kind === 'extensions'
  const rows = core ? 5 : kind === 'mcp' ? 4 : 3
  const maxColumns = Math.min(Math.ceil(items.length / rows), core ? 3 : kind === 'mcp' ? 2 : 1)
  const sample = useRef<HTMLSpanElement>(null)
  const [capacity, setCapacity] = useState(1)

  // The sidebar can resize a tile without resizing the viewport. Allow 154px per name plus the gap between columns.
  useLayoutEffect(() => {
    const node = sample.current
    if (!node || maxColumns < 2) return
    const gap = 16
    const fit = (width: number) => setCapacity(Math.min(maxColumns, Math.max(1, Math.floor((width + gap) / (154 + gap)))))
    fit(node.clientWidth)
    const observer = new ResizeObserver(([entry]) => fit(entry.contentRect.width))
    observer.observe(node)
    return () => observer.disconnect()
  }, [maxColumns])

  const columns = Math.min(maxColumns, capacity)
  const visible = Math.min(items.length, rows * columns)
  const remaining = items.length - visible
  const names = []
  for (let i = 0; i < visible; i++) {
    const item = items[i]
    names.push(<code key={i}>{core || kind === 'prompts' ? shortPath(item) : item}</code>)
  }
  return <>
    {visible > 0 && <span className="suite-sample" ref={sample}
      style={{ gridTemplateRows: `repeat(${Math.ceil(visible / columns)}, auto)` }}>
      {names}
    </span>}
    {(changed || remaining > 0) && <span className="suite-more">
      {changed && <strong>未保存</strong>}{remaining > 0 && `还有 ${remaining} 项`}
    </span>}
  </>
}

function CopyText({ text }: { text: string }) {
  const [result, setResult] = useState('')
  return <NierButton variant="quiet" onClick={async () => {
    try {
      await navigator.clipboard.writeText(text)
      setResult('已复制')
    } catch { setResult('请手动复制') }
  }}>{result || '复制'}</NierButton>
}

function NativeDetail({ kind, text }: { kind: Native; text: string }) {
  const [raw, setRaw] = useState(false)
  const config = nativeConfig(kind, text)
  const entries = !raw && config ? Object.entries(config) : null
  return <>
    <div className="work-actions suite-source-actions">
      <code>{kind}.json</code>
      {config && <NierButton onClick={() => setRaw(!raw)}>{raw ? '查看明细' : '查看原文'}</NierButton>}
      <CopyText text={text} />
    </div>
    {!entries ? <pre>{text}</pre> : entries.length ? entries.map(([name, value]) =>
      <details key={name} className="suite-entry" open>
        <summary>{name}</summary><pre>{JSON.stringify(value, null, 2)}</pre>
      </details>) : <p>此文件未声明服务。</p>}
  </>
}

function Detail({ kind, editor, onChange, editing }: EditProps & { kind: Capability; editing: boolean }) {
  const fields = editor.fields!
  if (kind === 'mcp' || kind === 'lsp' || kind === 'dap') {
    const name = `${kind}.json` as const
    if (editing) return <FileEditor name={name} editor={editor} onChange={onChange} />
    const file = editor.source?.files[name]
    return file ? <NativeDetail kind={kind} text={file.text} /> : <p>未配置 {name}。</p>
  }
  if (editing) return <ResourceEditor kind={kind} editor={editor} onChange={onChange} />
  return <>
    {kind === 'skills' && <p>技能来源由宿主发现，不代表已加载的技能。{fields.harness === 'pi' ? 'Pi 递归查找。' : 'OMP 只检查指定目录和直接子目录。'}</p>}
    {!fields[kind] ? <p>未配置</p> : <ul className="suite-paths">{fields[kind].split('\n').map((path, index) =>
      <li key={index}><code>{path}</code><CopyText text={path} /></li>)}</ul>}
  </>
}

type Props = EditProps & { editing: boolean; expanded: Capability | null; onExpand: (kind: Capability | null) => void }

export function SuiteCapabilities({ editor, onChange, editing, expanded, onExpand }: Props) {
  const board = useRef<HTMLDivElement>(null)
  const kinds = byHost[editor.fields!.harness]

  function toggle(kind: Capability) {
    const update = () => {
      if (!board.current) return
      flushSync(() => onExpand(expanded ? null : kind))
      const button = board.current?.querySelector<HTMLButtonElement>(`[data-kind="${kind}"] .suite-toggle`)
      button?.focus({ preventScroll: true })
      button?.scrollIntoView({ block: 'nearest' })
    }
    if (document.startViewTransition && !window.matchMedia('(prefers-reduced-motion: reduce)').matches) {
      document.startViewTransition(update)
    } else update()
  }

  function tile(kind: Capability) {
    const title = capabilities[kind][0]
    const summary = expanded ? null : describe(kind, editor)
    const density = !summary ? 'expanded' : !summary.items.length ? 'empty' : summary.items.length > 3 ? 'dense' : 'sparse'
    return <section key={kind} data-kind={kind} data-density={density} className="suite-tile" aria-label={title}
      style={{ viewTransitionName: `suite-${kind}` }}>
      {density !== 'empty' && <SuiteCorners kind={kind} />}
      <button type="button" className="suite-toggle" aria-label={expanded ? '收起' : title} aria-expanded={!!expanded}
        aria-describedby={summary ? `suite-${kind}-count` : undefined} onClick={() => toggle(kind)}>
        <span className="suite-caption">
          <SuiteCrest kind={kind} />
          <span className="suite-category">{title}</span>
          {summary ? <span className="suite-count" id={`suite-${kind}-count`}>{summary.count}</span> : <span className="suite-contract">收起</span>}
          <svg className="suite-arrow" viewBox="0 0 20 20" width="17" height="17" fill="none" stroke="currentColor" strokeWidth="1.5" aria-hidden="true"><path d="M4 16 16 4M5 4h11v11" /></svg>
        </span>
        {summary && <Sample kind={kind} items={summary.items} changed={summary.changed} />}
      </button>
      {expanded && <div className="suite-body"><Detail kind={kind} editor={editor} editing={editing} onChange={onChange} /></div>}
    </section>
  }

  return <div className="suite-board" ref={board} data-expanded={!!expanded}>
    {expanded ? tile(expanded) : <>
      <div className="suite-core">{kinds.slice(0, 2).map(tile)}</div>
      <div className="suite-aux">{kinds.slice(2).map(tile)}</div>
    </>}
  </div>
}
