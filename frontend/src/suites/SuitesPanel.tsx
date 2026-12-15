import { useEffect, useRef, useState, type FormEvent } from 'react'
import {
  checkSuite, harnessLabels, nativeFiles, readSuite, suiteRequest, SuiteRequestError,
  type Suite, type SuiteList, type SuitePackage,
} from '../controllers/suiteController'
import { createEditor, editPackage, hasChanges, packageChanges, type Editor } from './suiteDraft'
import { NierButton } from '../app/NierButton'
import { WorkbenchHeading } from '../app/Workbench'
import { SuiteFields } from './SuiteFields'
import './suites.css'

type Scope = Suite['harness'] | 'all'
const hosts = ['omp', 'pi'] as const
type Feedback = { kind: 'error' | 'conflict' | 'notice'; message: string } | { kind: 'check'; warnings: string[] }

function ResourcePaths({ paths }: { paths: string[] }) {
  return paths.length ? <ul className="suites-path-list">
    {paths.map((path, index) => <li key={index}><code>{path}</code></li>)}
  </ul> : <p className="scope-note">未选择</p>
}

function SuiteCatalog({ data, scope, setScope, editing, busy, open, repair }: {
  data: SuiteList; scope: Scope; setScope: (scope: Scope) => void
  editing: string | null; busy: boolean; open: (suite: Suite) => void; repair: (id: string) => void
}) {
  return <section aria-label="Suite 列表" className="suites-list">
    <div className="suites-filters" role="group" aria-label="按宿主筛选">
      {(['all', ...hosts] as const).map(host => <button type="button" key={host} aria-pressed={scope === host} onClick={() => setScope(host)}>
        {host === 'all' ? '全部' : harnessLabels[host]}
      </button>)}
    </div>
    <div className="suites-groups">
      {hosts.filter(host => scope === 'all' || scope === host).map(host => {
        const suites = data.suites.filter(suite => suite.harness === host)
        return <section className="suites-group" key={host} aria-label={`${harnessLabels[host]} 工具集`}>
          <header><h3>{harnessLabels[host]} 工具集</h3><span>{suites.length} 个 Suite</span></header>
          {suites.length === 0 ? <p>尚未定义 Suite</p> : suites.map(suite => <button className="work-option suites-row" key={suite.id} type="button" disabled={busy}
            aria-label={`${suite.name} · ${suite.id}`} aria-pressed={editing === suite.id} onClick={() => open(suite)}>
            <span className="suites-row-identity"><span className="suites-list-name">{suite.name}</span><span className="suites-host">{harnessLabels[host]}</span></span>
            <span className="suites-list-id">{suite.id}</span>
            <span className="suites-list-meta">{suite.skills.length} skill 来源 · {suite.extensions.length} extension</span>
          </button>)}
        </section>
      })}
      {data.errors.length > 0 && <section className="suites-group suites-errors" aria-label="配置错误">
        <h3>配置错误</h3>
        {data.errors.map(error => <div key={error.id}>
          <strong>{error.id}</strong><p>{error.message}</p>
          <button type="button" disabled={busy} onClick={() => repair(error.id)}>修复 {error.id}</button>
        </div>)}
      </section>}
    </div>
  </section>
}

function FixedExtensions({ data }: { data: SuiteList }) {
  return <section className="suites-fixed" aria-label="全局固定 extension" aria-describedby="suite-fixed-note">
    <details>
      <summary>全局固定 extension <span>只读 · {data.fixedExtensions.length} 项</span></summary>
      <p className="scope-note" id="suite-fixed-note">固定 extension 按宿主、执行角色和实际委派关联加载，不受 Suite 选择影响。这里展示已配置的入口与适用范围，不表示已连接或正在运行。</p>
      <div className="suites-fixed-groups">
        {hosts.map(agent => <section key={agent} aria-label={`${agent.toUpperCase()} 固定 extension`}>
          <h4>{harnessLabels[agent]}</h4>
          {data.fixedExtensions.some(extension => extension.agent === agent) ? <ul>
            {data.fixedExtensions.filter(extension => extension.agent === agent).map(extension => <li key={extension.id}>
              <span className="suites-fixed-name">{extension.label}{extension.label !== extension.id && <> · <span className="suites-resource-id">{extension.id}</span></>}</span>
              <span className="suites-extension-path">{extension.entrypoint}</span>
              <span className="suites-fixed-roles">适用：{extension.roles.map(role => ({ standalone: '普通独立Chat', manager: '管理者', node: 'workflow节点', chief: '需求分流者', 'chief-delegated': 'chief 直接委派的 Chat' })[role]).join('、') || '无适用角色'}</span>
            </li>)}
          </ul> : <p className="scope-note">此宿主暂无固定 extension。</p>}
        </section>)}
      </div>
    </details>
  </section>
}

export function SuitesPanel({ active }: { active: boolean }) {
  const [data, setData] = useState<SuiteList | null>(null)
  const [editing, setEditing] = useState<string | null>(null)
  const [editor, setEditor] = useState<Editor | null>(null)
  const [preview, setPreview] = useState<SuitePackage | null>(null)
  const [scope, setScope] = useState<Scope>('all')
  const [busy, setBusy] = useState(false)
  const [feedback, setFeedback] = useState<Feedback | null>(null)
  const createButton = useRef<HTMLButtonElement>(null)
  const opener = useRef<HTMLElement | null>(null)
  const editorTitle = useRef<HTMLHeadingElement>(null)
  const alert = useRef<HTMLDivElement>(null)
  const wasActive = useRef(false)
  const selected = data?.suites.find(suite => suite.id === editing)
  const dirty = editor !== null && hasChanges(editor)

  function canLeave() {
    return !busy && (!dirty || window.confirm('放弃未保存的 Suite 修改？'))
  }

  useEffect(() => {
    if (!dirty) return
    const leave = (event: BeforeUnloadEvent) => event.preventDefault()
    window.addEventListener('beforeunload', leave)
    return () => window.removeEventListener('beforeunload', leave)
  }, [dirty])

  async function run(action: () => Promise<void>) {
    setBusy(true); setFeedback(null)
    try { await action() }
    catch (error) {
      setFeedback({ kind: error instanceof SuiteRequestError && error.code === 'suite-conflict' ? 'conflict' : 'error',
        message: error instanceof Error ? error.message : '无法连接 Suite 服务，未确认保存。' })
      requestAnimationFrame(() => alert.current?.focus())
    } finally { setBusy(false) }
  }

  useEffect(() => {
    const entering = active && !wasActive.current
    wasActive.current = active
    if (!entering || editor || busy) return
    void run(async () => {
      setPreview(null)
      setData(await suiteRequest())
    })
  }, [active, editor, busy])

  function rememberOpener() {
    opener.current = document.activeElement instanceof HTMLElement ? document.activeElement : null
    setPreview(null); setFeedback(null)
  }

  function open(suite?: Suite) {
    if (!canLeave()) return
    rememberOpener()
    setEditing(suite?.id ?? null)
    setEditor(suite ? null : createEditor(scope === 'pi' ? 'pi' : 'omp'))
    requestAnimationFrame(() => editorTitle.current?.focus())
  }

  function edit(id: string, repair: boolean) {
    if (!canLeave()) return
    if (repair && !editor) rememberOpener()
    void run(async () => {
      const source = await readSuite(id)
      setEditing(id); setEditor(editPackage(source, repair)); setPreview(null)
      requestAnimationFrame(() => editorTitle.current?.focus())
    })
  }

  function closeEditor(backToList: boolean) {
    if (!canLeave()) return
    setEditor(null); setFeedback(null)
    if (!backToList && selected) {
      requestAnimationFrame(() => editorTitle.current?.focus())
      return
    }
    setEditing(null); setPreview(null)
    requestAnimationFrame(() => {
      const target = opener.current
      const button = target?.getClientRects().length ? target : createButton.current
      button?.focus()
    })
  }

  function reload() {
    if (!canLeave()) return
    void run(async () => {
      const result = await suiteRequest()
      setData(result); setEditor(null); setPreview(null)
      if (!result.suites.some(suite => suite.id === editing)) setEditing(null)
      setFeedback({ kind: 'notice', message: '已重新读取 Suite。' })
    })
  }

  function save(event: FormEvent) {
    event.preventDefault()
    if (!editor || busy) return
    void run(async () => {
      const changes = packageChanges(editor)
      if (!Object.keys(changes.files).length) {
        setFeedback({ kind: 'notice', message: '没有需要保存的修改。' })
        return
      }
      const result = editor.source ? await suiteRequest('PUT', changes.id, changes) : await suiteRequest('POST', undefined, changes)
      setData(result)
      const saved = result.suites.find(suite => suite.id === changes.id)
      if (!saved) throw new Error(result.errors.find(error => error.id === changes.id)?.message ?? '未能确认 Suite 已保存，请重新读取。')
      if (scope !== 'all') setScope(saved.harness)
      setEditing(saved.id); setEditor(null); setFeedback({ kind: 'notice', message: 'Suite 已保存。' })
      requestAnimationFrame(() => editorTitle.current?.focus())
    })
  }

  function remove(id: string) {
    if (!window.confirm(`删除 Suite「${id}」的配置文件？此操作会放弃未保存的修改，保留目录中的其他文件。`)) return
    void run(async () => {
      setData(await suiteRequest('DELETE', id)); setEditor(null); setEditing(null)
      setFeedback({ kind: 'notice', message: 'Suite 已删除。' })
      requestAnimationFrame(() => createButton.current?.focus())
    })
  }

  return <section className="workbench suites-panel" aria-label="Suite 管理" data-detail={editor !== null || selected !== undefined}>
    <WorkbenchHeading title="Suite" description="按宿主组合 skill 与工具。">
      <NierButton ref={createButton} variant={editor || selected ? 'secondary' : 'primary'} disabled={busy || !data} onClick={() => open()}>创建 Suite</NierButton>
      <NierButton variant="quiet" disabled={busy} onClick={reload}>重新读取 Suite</NierButton>
    </WorkbenchHeading>
    {feedback && (feedback.kind === 'notice' ? <p role="status">{feedback.message}</p> : feedback.kind === 'check' ?
      <div className="suites-guidance" role="status">
        {feedback.warnings.length ? <><strong>本次检查发现以下问题</strong><ul>{feedback.warnings.map((warning, index) => <li key={index}>{warning}</li>)}</ul></> : '本次检查未发现问题。'}
        <p>仅检查已保存的配置和声明的路径，不检查 skill 目录内容。结果只反映本次检查时的状态。</p>
      </div> : <div ref={alert} tabIndex={-1} className="zone-error suites-alert" role="alert">
        {feedback.message}
        {feedback.kind === 'conflict' && editor?.source && <>
          <p>文件已被其他人修改。当前草稿已保留，请复制需要的内容后重新读取文件。</p>
          <button type="button" disabled={busy} onClick={() => edit(editor.id, !editor.fields)}>重新读取文件</button>
        </>}
      </div>)}
    {!data && !feedback && <p role="status">正在读取 Suite…</p>}
    <div className="suites-layout">
      {data && <SuiteCatalog data={data} scope={scope} setScope={setScope} editing={editing} busy={busy} open={open} repair={id => edit(id, true)} />}
      {selected && !editor && <section className="work-detail suites-overview" aria-label="Suite 概览">
        <header className="work-actions suites-editor-actions">
          <div><h2 ref={editorTitle} tabIndex={-1}>{selected.name}</h2><code>{selected.id}</code></div>
          <NierButton variant="primary" disabled={busy} onClick={() => edit(selected.id, false)}>编辑 Suite</NierButton>
          <NierButton disabled={busy} onClick={() => void run(async () => {
            const { warnings } = await checkSuite(selected.id)
            setFeedback({ kind: 'check', warnings })
          })}>检查配置</NierButton>
          <NierButton disabled={busy} onClick={() => closeEditor(true)}>返回 Suite 列表</NierButton>
        </header>
        <div className="suites-overview-facts">
          <span className="suites-host">{harnessLabels[selected.harness]}</span><span>{selected.skills.length} skill 来源</span><span>{selected.extensions.length} extension</span>
          {selected.harness === 'pi' && <span>Codemode {selected.codemode}</span>}
        </div>
        <section className="suites-path-section" aria-label="可用 skill"><h3>可用 skill</h3><ResourcePaths paths={selected.skills} /></section>
        <section className="suites-path-section" aria-label="extension"><h3>extension</h3><ResourcePaths paths={selected.extensions} /></section>
        {selected.harness === 'pi' && <section className="suites-path-section" aria-label="Prompt templates"><h3>Prompt templates</h3><ResourcePaths paths={selected.prompts} /></section>}
        <button type="button" disabled={busy} aria-expanded={!!preview} onClick={() => {
          if (preview) setPreview(null)
          else void run(async () => setPreview(await readSuite(selected.id)))
        }}>{preview ? '收起' : '查看'}原生配置</button>
        {preview && <section aria-label="原生配置" className="suites-preview">
          {nativeFiles.some(name => preview.files[name]) ? nativeFiles.map(name => preview.files[name] && <div key={name}>
            <h3>{name}</h3><pre>{preview.files[name].text}</pre>
          </div>) : <p className="scope-note">未配置原生文件。</p>}
        </section>}
      </section>}
      {editor && <form className="work-detail suites-editor" onSubmit={save} aria-label="Suite 编辑">
        <fieldset disabled={busy}>
          <legend>{editor.source ? '查看 / 编辑 Suite' : '创建 Suite'}</legend>
          <div className="work-actions suites-editor-actions">
            <h2 ref={editorTitle} tabIndex={-1}>{editor.source ? editor.fields?.name ?? `修复 ${editor.id}` : '新工具集'}</h2>
            <NierButton type="submit" variant="primary" disabled={!dirty}>保存 Suite</NierButton>
            <NierButton onClick={() => closeEditor(false)}>取消编辑</NierButton>
            <NierButton onClick={() => closeEditor(true)}>返回 Suite 列表</NierButton>
          </div>
          {!editor.fields && <p className="suites-guidance">{data?.errors.find(error => error.id === editor.id)?.message ?? 'suite.json 无法加载，请修复原文。'}</p>}
          <SuiteFields editor={editor} onChange={setEditor} />
          {editor.source && <div className="suites-danger"><p className="scope-note">Task 引用的 Suite 不能删除。</p><button type="button" onClick={() => remove(editor.id)}>删除 Suite</button></div>}
        </fieldset>
      </form>}
    </div>
    {data && <FixedExtensions data={data} />}
  </section>
}
