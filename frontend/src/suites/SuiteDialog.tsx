import { lazy, Suspense, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { NierButton } from '../app/NierButton'
import { readSuiteSetup, type SuiteSetup } from '../controllers/suiteController'

const SetupDocuments = lazy(() => import('./SuiteDocuments').then(module => ({ default: module.SetupDocuments })))

type Props = { title: string; drawer?: boolean; onClose: () => void; children: ReactNode }

export function SuiteDialog({ title, drawer, onClose, children }: Props) {
  const dialog = useRef<HTMLDialogElement>(null)
  useLayoutEffect(() => {
    const element = dialog.current!
    element.showModal()
    return () => element.close()
  }, [])

  return <dialog ref={dialog} className={`dock-dialog nier-dialog suite-dialog${drawer ? ' suite-drawer' : ''}`}
    aria-label={title} onCancel={event => { event.preventDefault(); onClose() }}>
    <header className="work-actions">
      <h2>{title}</h2>
      <NierButton variant="quiet" onClick={onClose}>关闭</NierButton>
    </header>
    <div className="suite-dialog-content">{children}</div>
  </dialog>
}

export function SuiteGuide({ id, onClose }: { id: string; onClose: () => void }) {
  const [files, setFiles] = useState<SuiteSetup>()
  const [error, setError] = useState('')
  useEffect(() => {
    let current = true
    readSuiteSetup(id).then(result => { if (current) setFiles(result) }, reason => {
      if (current) setError(`无法读取配置说明：${reason.message}`)
    })
    return () => { current = false }
  }, [id])
  const loading = <p role="status">正在读取配置说明…</p>
  return <SuiteDialog title="配置说明" onClose={onClose}>
    {error ? <p role="alert">{error}</p> : !files ? loading :
      <Suspense fallback={loading}><SetupDocuments files={files} /></Suspense>}
  </SuiteDialog>
}
