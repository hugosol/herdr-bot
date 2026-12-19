import { useLayoutEffect, useRef, useState } from 'react'
import { NierButton } from '../app/NierButton'
import { readSuiteRemoval, suiteRequest, SuiteRequestError, type SuiteList, type SuiteRemovalPreview } from '../controllers/suiteController'

type Removal =
  | { kind: 'loading' }
  | { kind: 'ready' | 'deleting'; preview: SuiteRemovalPreview }
  | { kind: 'error'; message: string }

function TaskList({ title, tasks }: { title: string; tasks: SuiteRemovalPreview['removed'] }) {
  if (!tasks.length) return null
  return <section className="suites-impact">
    <h3>{title}（{tasks.length}）</h3>
    <ul aria-label={title}>
      {tasks.map(({ id, name, path, index }) => <li key={`${path}:${index}`}>
        <strong>{name}</strong> · <code>{id}</code>
        <div><code>{path}</code> · 第 {index + 1} 项</div>
      </li>)}
    </ul>
  </section>
}

function Impact({ preview: { removed, retained, unreadable } }: { preview: SuiteRemovalPreview }) {
  return <>
    {unreadable.length > 0 && <div className="suites-alert" role="alert">
      以下来源无法读取，关联 Task 清单可能不完整。
      {unreadable.map(path => <div key={path}><code>{path}</code></div>)}
    </div>}
    {!removed.length && !retained.length && !unreadable.length && <p>没有关联的 Task。</p>}
    <TaskList title="包内 Task · 随包删除" tasks={removed} />
    <TaskList title="包外 Task · 保留原引用，发起时会报错" tasks={retained} />
  </>
}

export function SuiteRemoval({ id, dirty, onRemoved }: { id: string; dirty: boolean; onRemoved: (result: SuiteList) => void }) {
  const [state, setState] = useState<Removal | null>(null)
  const dialog = useRef<HTMLDialogElement>(null)
  const open = state !== null
  const deleting = state?.kind === 'deleting'

  useLayoutEffect(() => {
    if (!open) return
    const element = dialog.current!
    element.showModal()
    return () => element.close()
  }, [open])

  function cancel() {
    if (deleting) return
    dialog.current?.close()
    setState(null)
  }

  async function preview() {
    const loading = { kind: 'loading' } as const
    setState(loading)
    let result: Removal
    try {
      result = { kind: 'ready', preview: await readSuiteRemoval(id) }
    } catch (error) {
      result = { kind: 'error', message: `无法预览删除影响。${error instanceof Error ? error.message : ''}` }
    }
    // A cancelled preview can finish after a new one has opened.
    setState(current => current === loading ? result : current)
  }

  async function remove() {
    if (state?.kind !== 'ready') return
    setState({ kind: 'deleting', preview: state.preview })
    try {
      onRemoved(await suiteRequest('DELETE', id, { revision: state.preview.revision }))
    } catch (error) {
      const message = error instanceof SuiteRequestError ? error.message : '无法确认删除结果，请重新预览。'
      setState({ kind: 'error', message })
    }
  }

  return <div className="suites-danger">
    <p className="scope-note">删除前可查看受影响的 Task。</p>
    <NierButton variant="danger" aria-haspopup="dialog" onClick={preview}>删除 Suite</NierButton>
    {state && <dialog className="zone-dialog nier-dialog suites-removal" ref={dialog} aria-labelledby="suite-removal-title"
      aria-describedby="suite-removal-summary" onCancel={event => { event.preventDefault(); cancel() }}>
      <h2 id="suite-removal-title">删除 Suite「{id}」？</h2>
      <div className="suites-removal-body" tabIndex={state.kind === 'ready' ? 0 : undefined}>
        <p id="suite-removal-summary">将删除包内的 suite.json、原生配置、tasks.json、setup.toml 和 setup.md。其他文件保留。
          {dirty && <strong> 未保存的修改将丢失。</strong>}
        </p>
        {state.kind === 'loading' && <p role="status">正在读取关联 Task…</p>}
        {state.kind === 'error' && <div role="alert" className="suites-alert">{state.message}</div>}
        {'preview' in state && <Impact preview={state.preview} />}
      </div>
      <div className="zone-dialog__actions">
        <NierButton disabled={deleting} onClick={cancel}>取消</NierButton>
        {state.kind === 'error' && <NierButton variant="primary" onClick={preview}>重新预览</NierButton>}
        {'preview' in state && <NierButton variant="danger-confirm" disabled={deleting} onClick={remove}>{deleting ? '正在删除…' : '确认删除'}</NierButton>}
      </div>
    </dialog>}
  </div>
}
