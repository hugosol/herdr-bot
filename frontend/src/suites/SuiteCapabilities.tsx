import { lazy, Suspense, useEffect, useRef, useState } from 'react'
import { flushSync } from 'react-dom'
import { NierButton } from '../app/NierButton'
import { readSuiteSetup, type Suite, type SuiteSetup } from '../controllers/suiteController'
import { FileEditor, ResourceEditor, type EditProps } from './SuiteFields'
import type { Editor } from './suiteDraft'

const SetupDocuments = lazy(() => import('./SuiteDocuments').then(module => ({ default: module.SetupDocuments })))
const capabilities = {
  skills: ['Skills', '个来源', 'M3 7l9-5 9 5-9 5z M3 12l9 5 9-5 M3 17l9 5 9-5'],
  extensions: ['Extensions', '个入口', 'M3 3h7a2.5 2.5 0 1 1 5 0h5v6a2.5 2.5 0 1 0 0 5v7h-6a2.5 2.5 0 1 0-5 0H3v-7a2.5 2.5 0 1 0 0-5z'],
  mcp: ['MCP', '个服务', 'M9 9h6v6H9z M2 2h5v5H2z M17 2h5v5h-5z M10 19h4v4h-4z M7 7l2 2m6 0 2-2m-5 8v4'],
  lsp: ['LSP', '个服务', 'M7 6l-6 6 6 6m10-12 6 6-6 6M14 3l-4 18'],
  dap: ['DAP', '个调试器', 'M6 8h12v7a6 6 0 0 1-12 0z M9 8V5a3 3 0 0 1 6 0v3M2 5l4 4m12 0 4-4M2 13h4m12 0h4M2 21l4-4m12 0 4 4m-10-5v6'],
  prompts: ['Prompt Templates', '个路径', 'M5 2h10l4 4v16H5z M14 2v5h5M8 11h8m-8 4h8m-8 4h5'],
  codemode: ['Codemode', '', 'M2 4h20v16H2z M6 9l3 3-3 3m6 0h5'],
  setup: ['配置说明', '', 'M12 6Q6 2 2 5v15q4-3 10 0 6-3 10 0V5q-4-3-10 1v14'],
} as const
const nativeKeys = { mcp: 'mcpServers', lsp: 'servers', dap: 'adapters' } as const
type Native = keyof typeof nativeKeys
export type Capability = keyof typeof capabilities
export const byHost: Record<Suite['harness'], Capability[]> = {
  omp: ['skills', 'extensions', 'mcp', 'lsp', 'dap', 'setup'],
  pi: ['skills', 'extensions', 'mcp', 'prompts', 'codemode', 'setup'],
}

type Setup = SuiteSetup | Error | null

function nativeEntries(kind: Native, raw: string) {
  try {
    const values = JSON.parse(raw)?.[nativeKeys[kind]]
    if (values && typeof values === 'object' && !Array.isArray(values)) return Object.entries<unknown>(values)
  } catch { /* An unfinished draft is still editable. */ }
  return null
}

function describe(kind: Capability, editor: Editor, setup: Setup) {
  const fields = editor.fields!
  if (kind === 'setup') {
    const items = setup instanceof Error ? ['读取失败'] : !setup ? ['正在读取…'] :
      ['setup.toml', 'setup.md'].filter(name => name in setup)
    return { items, count: items.length ? '只读' : '未提供', changed: false }
  }
  if (kind === 'codemode') return { items: [fields.codemode], count: fields.codemode, changed: fields.codemode !== (editor.original?.codemode ?? 'on') }
  const unit = capabilities[kind][1]
  if (kind === 'mcp' || kind === 'lsp' || kind === 'dap') {
    const file = `${kind}.json` as const
    const changed = editor.edits[file] !== undefined
    const text = editor.edits[file] ?? editor.source?.files[file]?.text
    if (!text?.trim()) return { items: [], count: changed && editor.source?.files[file] ? '待删除' : '未配置', changed }
    const entries = nativeEntries(kind, text)
    if (!entries) return { items: [file], count: '格式有误', changed }
    return { items: entries.map(([name]) => name), count: `${entries.length} ${unit}`, changed }
  }
  const items = fields[kind].split('\n').map(line => line.trim()).filter(Boolean)
  return { items, count: items.length ? `${items.length} ${unit}` : '未配置', changed: fields[kind] !== (editor.original?.[kind] ?? '') }
}

function shortPath(path: string) {
  const parts = path.split(/[\\/]/).filter(Boolean)
  const last = parts.at(-1) ?? path
  if (last === 'SKILL.md' && parts.length > 1) return `${parts.at(-2)}/${last}`
  return last.match(/^\$\{.*\.([^.}]+)\}$/)?.[1] ?? last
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
  const entries = nativeEntries(kind, text)
  return <>
    <div className="work-actions suite-source-actions">
      <code>{kind}.json</code>
      {entries && <NierButton onClick={() => setRaw(!raw)}>{raw ? '查看明细' : '查看原文'}</NierButton>}
      <CopyText text={text} />
    </div>
    {raw || !entries ? <pre>{text}</pre> : entries.length ? entries.map(([name, config]) =>
      <details key={name} className="suite-entry" open>
        <summary>{name}</summary><pre>{JSON.stringify(config, null, 2)}</pre>
      </details>) : <p>此文件未声明服务。</p>}
  </>
}

function Detail({ kind, editor, onChange, editing, setup }: EditProps & { kind: Capability; editing: boolean; setup: Setup }) {
  const fields = editor.fields!
  if (kind === 'setup') {
    if (setup instanceof Error) return <p role="alert">{setup.message}</p>
    if (!setup) return <p role="status">正在读取配置说明…</p>
    return <Suspense fallback={<p role="status">正在加载文档…</p>}><SetupDocuments files={setup} /></Suspense>
  }
  if (kind === 'mcp' || kind === 'lsp' || kind === 'dap') {
    const name = `${kind}.json` as const
    if (editing) return <FileEditor name={name} editor={editor} onChange={onChange} />
    const file = editor.source?.files[name]
    return file ? <NativeDetail kind={kind} text={file.text} /> : <p>未配置 {name}。</p>
  }
  if (editing) return <ResourceEditor kind={kind} editor={editor} onChange={onChange} />
  if (kind === 'codemode') return <p>Codemode <code>{fields.codemode}</code></p>
  return <>
    {kind === 'skills' && <p>技能来源由宿主发现，不代表已加载的技能。{fields.harness === 'pi' ? 'Pi 递归查找。' : 'OMP 只检查指定目录和直接子目录。'}</p>}
    {!fields[kind] ? <p>未配置</p> : <ul className="suite-paths">{fields[kind].split('\n').map((path, index) =>
      <li key={index}><code>{path}</code><CopyText text={path} /></li>)}</ul>}
  </>
}

type Props = EditProps & { editing: boolean; expanded: Capability | null; onExpand: (kind: Capability | null) => void }

export function SuiteCapabilities({ editor, onChange, editing, expanded, onExpand }: Props) {
  const [setup, setSetup] = useState<Setup>(null)
  const id = editor.source?.id
  const board = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (!id) return
    let current = true
    readSuiteSetup(id).then(files => { if (current) setSetup(files) }, error => {
      if (current) setSetup(new Error(`无法读取配置说明：${error.message}`))
    })
    return () => { current = false }
  }, [id])

  function toggle(kind: Capability) {
    const update = () => {
      if (!board.current) return
      flushSync(() => onExpand(expanded ? null : kind))
      board.current?.querySelector<HTMLButtonElement>(`[data-kind="${kind}"] .suite-toggle`)?.focus({ preventScroll: true })
    }
    if (document.startViewTransition && !window.matchMedia('(prefers-reduced-motion: reduce)').matches) {
      document.startViewTransition(update)
    } else update()
  }

  const kinds = expanded ? [expanded] : byHost[editor.fields!.harness]
  return <div className="suite-board" ref={board} data-expanded={!!expanded}>
    {kinds.map(kind => {
      const [title, , icon] = capabilities[kind]
      const summary = !expanded ? describe(kind, editor, id ? setup : {}) : null
      return <section key={kind} data-kind={kind} className="suite-tile" aria-label={title} style={{ viewTransitionName: `suite-${kind}` }}>
        <button type="button" className="suite-toggle" aria-label={expanded ? '收起' : title} aria-expanded={!!expanded}
          onClick={() => toggle(kind)}>
          <span className="suite-category">
            <svg viewBox="0 0 24 24" width="21" height="21" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinejoin="round" strokeLinecap="round" aria-hidden="true"><path d={icon} /></svg>
            {title}
          </span>
          {summary ? <>
            <span className="suite-count">{summary.count}</span>
            <span className="suite-sample">{summary.items.slice(0, 3).map((item, i) =>
              <code key={i}>{kind === 'skills' || kind === 'extensions' || kind === 'prompts' ? shortPath(item) : item}</code>)}
            </span>
            <span className="suite-more">{summary.changed && <strong>未保存</strong>}{summary.items.length > 3 && `还有 ${summary.items.length - 3} 项`}</span>
          </> : <span className="suite-contract">收起</span>}
          <svg className="suite-arrow" viewBox="0 0 20 20" width="18" height="18" fill="none" stroke="currentColor" strokeWidth="1.5" aria-hidden="true"><path d="M4 16 16 4M5 4h11v11" /></svg>
        </button>
        {expanded && <div className="suite-body"><Detail kind={kind} editor={editor} editing={editing} onChange={onChange} setup={id ? setup : {}} /></div>}
      </section>
    })}
  </div>
}
