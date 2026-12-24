import { useContext, useEffect, useId, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { NierButton } from '../app/NierButton'
import { ConfigSession, createConfigSession, DetailList, DetailName, Disclosure, FilterView, Icon, IssueFilter, useBulkToggle } from './DetailList'
import { needsConfirmation, requestEnvironment, type CheckState, type Dependency, type EnvironmentSnapshot } from '../controllers/environmentController'

const labels: Record<CheckState, string> = {
  unchecked: '未检测', passed: '通过', failed: '检测失败', blocked: '依赖未满足', invalid: '声明错误',
}

function severity(state: CheckState) {
  if (state === 'failed' || state === 'invalid') return 'error'
  if (state === 'blocked') return 'warning'
}

function Status({ state, suite = false }: { state: CheckState; suite?: boolean }) {
  const level = severity(state)
  return <span className="config-badge" data-state={state}>
    {level && <Icon name={level} />}
    {suite && state === 'passed' ? '已知检查项通过' : suite && state === 'invalid' ? '检查项有误' : labels[state]}
  </span>
}

type Locate = (key: string) => void

function Requirements({ keys, states, locate }: { keys: string[]; states: Map<string, CheckState>; locate?: Locate }) {
  return <ul className="environment-dependencies" aria-label="所需依赖">
    {keys.map(key => {
      const state = states.get(key)
      return <li key={key}>
        {state && locate ? <NierButton variant="quiet" onClick={() => locate(key)} title="定位到依赖清单">
          <code>{key}</code><Icon name="locate" />
        </NierButton> : <code>{key}</code>}
        {state ? <Status state={state} /> : '未声明'}
      </li>
    })}
  </ul>
}

function Command({ dependency: { entry, checkParams } }: { dependency: Dependency }) {
  return <span className="environment-command">
    <code>{entry || '入口未解析'}</code>
    {checkParams === null ? ' · 仅检查入口' : <> · 参数 <code>{JSON.stringify(checkParams)}</code></>}
  </span>
}

function VerificationMethod({ command, legend = false }: { command: boolean; legend?: boolean }) {
  const label = command ? '用命令验证' : '仅检查入口'
  return <span className="environment-method" title={label} role={legend ? undefined : 'img'} aria-label={legend ? undefined : label}>
    <svg aria-hidden="true" focusable="false" width="16" height="16" viewBox="0 0 24 24" fill="none"
      stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round">
      {command ? <><rect x="2" y="4" width="20" height="16" rx="2" /><path d="m6 9 3 3-3 3m6 0h5" /></>
        : <><path d="M10 21H4V3h10l5 5v3m-5-8v6h5" /><circle cx="15" cy="16" r="4" /><path d="m18 19 3 3" /></>}
    </svg>
    {legend && label}
  </span>
}

function DependencyRow({ dependency, states, id }: { dependency: Dependency; states: Map<string, CheckState>; id: string }) {
  const { key, state, message, checkParams, sources, expectPattern, dependencies, stdout, stderr } = dependency
  const showOutput = checkParams !== null && state !== 'unchecked' && state !== 'invalid'
  return <Disclosure identity={key} id={id} aria-label={key} className="config-detail environment-dependency" data-severity={severity(state)}>
    <summary>
      <DetailName label={key.slice(key.indexOf('.') + 1)} required={dependency.required}>
        <VerificationMethod command={checkParams !== null} />
      </DetailName>
      <Status state={state} />
    </summary>
    <dl>
      {message && <><dt>检测说明</dt><dd className="environment-message">{message}</dd></>}
      <dt>依赖键</dt><dd><code>{key}</code>{dependency.thirdParty && <span className="environment-origin">第三方</span>}</dd>
      <dt>验证方式</dt><dd><Command dependency={dependency} /></dd>
      {key.startsWith('features.') && <><dt>声明来源</dt><dd>{sources.join('\n')}</dd></>}
      {dependencies.length > 0 && <><dt>所需依赖</dt><dd><Requirements keys={dependencies} states={states} /></dd></>}
      {expectPattern !== null && <><dt>预期输出</dt><dd><code>{expectPattern}</code></dd></>}
      {showOutput && <>
        <dt>标准输出</dt><dd><pre aria-label="标准输出" tabIndex={0}>{stdout}</pre></dd>
        <dt>标准错误</dt><dd><pre aria-label="标准错误" tabIndex={0}>{stderr}</pre></dd>
      </>}
    </dl>
  </Disclosure>
}

type ResultsProps = { snapshot: EnvironmentSnapshot; states: Map<string, CheckState> }

function Results({ snapshot: { dependencies, errors }, states, onlyIssues, prefix }: ResultsProps & { onlyIssues: boolean; prefix: string }) {
  const visible = onlyIssues ? dependencies.filter(item => severity(item.state)) : dependencies
  return <>
    {errors.length > 0 && <div className="inspector-note" role="alert" data-severity="error">
      <strong>环境声明错误</strong>
      {errors.map((error, index) => <div key={index}>{error}</div>)}
    </div>}
    {onlyIssues && !visible.length ? <p className="inspector-note">
      {dependencies.some(item => item.state === 'unchecked') ? '尚有依赖未检测。' : '没有匹配的依赖。'}
    </p> : <DetailList title="依赖清单" count={visible.length} legend={<>
      <VerificationMethod command legend />
      <VerificationMethod command={false} legend />
    </>}>
      {dependencies.length === 0 && <p className="inspector-note">没有环境依赖声明。</p>}
      {['core', 'features'].map(scope => {
        const items = visible.filter(item => item.key.startsWith(`${scope}.`))
        items.sort((a, b) => Number(a.checkParams === null) - Number(b.checkParams === null) || a.key.localeCompare(b.key, 'en'))
        return items.length > 0 && <Disclosure key={scope} identity={scope} className="config-branch" open>
          <summary>{scope} <span>{items.length}</span><Icon name="warning" /></summary>
          {items.map(item => <DependencyRow key={item.key} id={prefix + item.key} dependency={item} states={states} />)}
        </Disclosure>
      })}
    </DetailList>}
  </>
}

function SuiteChecks({ snapshot: { suites }, states, locate }: ResultsProps & { locate: Locate }) {
  const [onlyIssues, setOnlyIssues] = useState(false)
  const visible = onlyIssues ? suites.filter(item => severity(item.state)) : suites
  const bulk = useBulkToggle()
  return <Disclosure identity="suites" className="inspector-sheet environment-group" aria-label="Suite 检查" open>
    <summary><Icon name="suite" />Suite 检查 <span>{suites.length}</span><Icon name="warning" /></summary>
    <div className="config-tools">
      <p>检查结果仅供诊断，不限制发起操作，也不保证实际运行成功。</p>
      <IssueFilter active={onlyIssues} onChange={setOnlyIssues} />
      {visible.length > 0 && bulk.button}
    </div>
    <div {...bulk.container}>
      <FilterView active={onlyIssues}>
        {!visible.length && <p className="inspector-note">{suites.some(suite => suite.state === 'unchecked')
          ? '尚有 Suite 未检测。' : '没有匹配的 Suite。'}</p>}
        {visible.map(suite => <Disclosure key={suite.id} identity={`suite:${suite.id}`} aria-label={suite.id}
          className="config-detail environment-suite" data-severity={severity(suite.state)}>
          <summary><span className="suite-name">{suite.name} · <code>{suite.id}</code></span><Status state={suite.state} suite /></summary>
          <div className="suite-results">
            {suite.issues.map((issue, index) => <p className="environment-message" key={index}>{issue}</p>)}
            {suite.dependencies.length > 0 && <Requirements keys={suite.dependencies} states={states} locate={locate} />}
          </div>
        </Disclosure>)}
      </FilterView>
    </div>
  </Disclosure>
}

function ConfirmProbes({ dependencies, cancel, approve }: {
  dependencies: Dependency[]; cancel: () => void; approve: () => void
}) {
  const dialog = useRef<HTMLDialogElement>(null)
  useLayoutEffect(() => {
    const element = dialog.current!
    element.showModal()
    return () => element.close()
  }, [])
  return <dialog ref={dialog} className="dock-dialog nier-dialog dock-modal--native environment-confirm"
    aria-labelledby="environment-title" aria-describedby="environment-risk" onCancel={cancel}>
    <h2 className="dock-dialog__title" id="environment-title">确认第三方探测命令</h2>
    <p className="dock-dialog__hint" id="environment-risk">本次检查将在服务所在机器上运行以下第三方命令，可能更改本机文件或设置。请核对程序和参数。确认仅对本次检查有效。</p>
    <ul tabIndex={0} aria-label="第三方探测命令">
      {dependencies.map(item => needsConfirmation(item) && <li key={item.key}>
        <strong>{item.key}</strong>
        <Command dependency={item} />
        {item.sources.map((source, index) => <div key={index}>{source}</div>)}
      </li>)}
    </ul>
    <div className="dock-dialog__actions">
      <NierButton onClick={cancel}>取消</NierButton>
      <NierButton variant="primary" onClick={approve}>确认并检查</NierButton>
    </div>
  </dialog>
}

type PanelState =
  | { kind: 'loading' | 'forbidden'; snapshot?: never }
  | { kind: 'error'; message: string; snapshot?: EnvironmentSnapshot }
  | { kind: 'ready' | 'confirming' | 'submitting'; snapshot: EnvironmentSnapshot }

function received(result: EnvironmentSnapshot | 'forbidden'): PanelState {
  return result === 'forbidden' ? { kind: 'forbidden' } : { kind: 'ready', snapshot: result }
}

export function EnvironmentPanel({ configLoaded = true, children }: { configLoaded?: boolean; children?: ReactNode }) {
  const [state, setState] = useState<PanelState>({ kind: 'loading' })
  const { snapshot } = state
  const [onlyIssues, setOnlyIssues] = useState(false)
  const [target, setTarget] = useState<{ key: string }>()
  const prefix = useId()
  const navigation = useContext(ConfigSession)
  const [session] = useState(() => navigation ?? createConfigSession())
  const columns = useRef<HTMLDivElement>(null)
  const ready = configLoaded && state.kind !== 'loading'
  useLayoutEffect(() => {
    if (!ready) return
    const sheets = columns.current!
    const environment = sheets.firstElementChild!
    const diagnostics = sheets.children[1]
    environment.scrollTop = session.environmentTop
    if (diagnostics) diagnostics.scrollTop = session.diagnosticsTop
    if (session.pageTop) window.scrollTo(0, session.pageTop)
    return () => {
      session.environmentTop = environment.scrollTop
      session.diagnosticsTop = diagnostics?.scrollTop ?? 0
      session.pageTop = window.scrollY
    }
  }, [ready, session])

  // Wait for the unfiltered tree to commit before opening the target and its ancestors.
  useLayoutEffect(() => {
    if (!target) return
    const row = document.getElementById(prefix + target.key) as HTMLDetailsElement | null
    if (!row) return
    for (let node: HTMLDetailsElement | null = row; node; node = node.parentElement!.closest('details')) node.open = true
    const summary = row.querySelector('summary')!
    summary.focus({ preventScroll: true })
    summary.scrollIntoView?.({ block: 'center' })
    row.classList.add('is-located')
    const timer = window.setTimeout(() => setTarget(undefined), 1600)
    return () => { window.clearTimeout(timer); row.classList.remove('is-located') }
  }, [prefix, target])

  const previousCheck = useRef<number | null>(undefined)
  const [completed, setCompleted] = useState(false)
  const checkedAt = snapshot?.checkedAt
  useEffect(() => {
    const previous = previousCheck.current
    previousCheck.current = checkedAt
    if (previous === undefined || checkedAt == null || checkedAt === previous) return
    setCompleted(true)
    const timer = window.setTimeout(() => setCompleted(false), 3000)
    return () => window.clearTimeout(timer)
  }, [checkedAt])
  useEffect(() => {
    if (state.kind !== 'loading' && state.kind !== 'ready' && state.kind !== 'confirming') return
    const abort = new AbortController()
    function read() {
      void requestEnvironment({ signal: abort.signal }).then(result => {
        if (abort.signal.aborted) return
        if (state.kind === 'confirming' && result !== 'forbidden' && !result.running &&
            result.confirmation === state.snapshot.confirmation && result.checkedAt === state.snapshot.checkedAt) {
          setState({ kind: 'confirming', snapshot: result })
        } else setState(received(result))
      }, (error: Error) => {
        if (!abort.signal.aborted) setState({ kind: 'error', message: error.message, snapshot })
      })
    }
    // Other local pages can start a check even while this page is idle.
    const timer = snapshot ? window.setTimeout(read, snapshot.running ? 750 : 3000) : undefined
    if (!snapshot) read()
    return () => { abort.abort(); window.clearTimeout(timer) }
  }, [state, snapshot])

  async function check(current: EnvironmentSnapshot) {
    setState({ kind: 'submitting', snapshot: current })
    try {
      setState(received(await requestEnvironment({ confirmation: current.confirmation })))
    } catch (error) {
      setState({ kind: 'error', message: (error as Error).message, snapshot: current })
    }
  }

  const lastCheck = snapshot && snapshot.checkedAt !== null ? new Date(snapshot.checkedAt) : null
  const busy = state.kind === 'submitting' || snapshot?.running
  const states = new Map(snapshot?.dependencies.map(item => [item.key, item.state]))
  function locate(key: string) {
    if (!severity(states.get(key)!)) setOnlyIssues(false)
    setTarget({ key })
  }
  return <ConfigSession.Provider value={session}>
    <div className="config-columns" ref={columns}>
      <section className="inspector-sheet config-environment" aria-label="环境依赖">
        <div className="inspector-bar">
          <h2><Icon name="environment" />环境依赖</h2>
          {snapshot && <IssueFilter active={onlyIssues} onChange={setOnlyIssues} />}
          {snapshot && state.kind !== 'error' && <NierButton variant="primary" disabled={busy || (!snapshot.dependencies.length && !snapshot.suites.length)}
            aria-haspopup={snapshot.confirmation === null ? undefined : 'dialog'}
            onClick={() => snapshot.confirmation === null ? check(snapshot) : setState({ kind: 'confirming', snapshot })}>
            <Icon name={busy ? 'running' : 'check'} />{busy ? '检测中' : '检查依赖'}
          </NierButton>}
          {state.kind === 'error' && <NierButton onClick={() => setState({ kind: 'loading' })}>重新读取环境依赖</NierButton>}
        </div>
        <div className="environment-progress" aria-live="polite">
          {state.kind === 'loading' && '正在读取环境依赖…'}
          {state.kind === 'forbidden' && '仅可在服务所在机器上查看和检查环境依赖。'}
          {state.kind === 'error' && snapshot && '仍显示上次读取结果 · '}
          {busy && state.kind !== 'error' && '正在检测… '}
          {completed && !busy && state.kind === 'ready' && <strong>检测完成 · </strong>}
          {lastCheck ? <>上次检测：<time dateTime={lastCheck.toISOString()}>{lastCheck.toLocaleString('zh-CN')}</time></>
            : snapshot && !busy && '尚未检测'}
        </div>
        {state.kind === 'error' && <p role="alert" className="inspector-note">{state.message}</p>}
        {snapshot && <>
          <p className="inspector-note">查看不会执行命令。安装工具后可重新检查，修改声明或入口后需重启。</p>
          <FilterView active={onlyIssues}>
            <Results snapshot={snapshot} onlyIssues={onlyIssues} states={states} prefix={prefix} />
          </FilterView>
          {state.kind === 'confirming' && <ConfirmProbes dependencies={snapshot.dependencies}
            cancel={() => setState({ kind: 'ready', snapshot })} approve={() => check(snapshot)} />}
        </>}
      </section>
      {children}
    </div>
    {snapshot && snapshot.suites.length > 0 && <SuiteChecks snapshot={snapshot} states={states} locate={locate} />}
  </ConfigSession.Provider>
}
