import { useRef, useState } from 'react'
import { OperationConfirmation } from '../../agents/OperationConfirmation'
import { commitMapLaunch, queryMapLaunch, type MapLaunchPreview, type MapLaunchResult } from '../../controllers/workflowController'

type State = { kind: 'review' | 'submitting' | 'querying' | 'uncertain' | 'rejected'; message: string | null }

export function MapLaunchConfirmation({ preview, onStarted, onClose, active = true }: {
  active?: boolean; preview: MapLaunchPreview; onStarted: (result: MapLaunchResult) => void; onClose: () => void
}) {
  const [state, setState] = useState<State>({ kind: 'review', message: null })
  const [open, setOpen] = useState(true)
  const inFlight = useRef(false)
  const submitted = useRef(false)
  const busy = state.kind === 'submitting' || state.kind === 'querying'

  async function request(query: boolean) {
    if (inFlight.current || (!query && (submitted.current || Date.now() >= preview.expiresAt))) return
    inFlight.current = true
    if (!query) submitted.current = true
    setState({ kind: query ? 'querying' : 'submitting', message: null })
    try {
      const receipt = await (query ? queryMapLaunch(preview.previewId) : commitMapLaunch(preview.previewId))
      if (receipt.kind === 'accepted') onStarted(receipt.result)
      else setState({ kind: receipt.kind === 'uncertain' ? 'uncertain' : 'rejected', message: receipt.message })
    } finally {
      inFlight.current = false
    }
  }

  function dismiss() {
    if (inFlight.current) return
    if (state.kind === 'uncertain') setOpen(false)
    else onClose()
  }

  const query = <button type="button" disabled={busy} onClick={() => void request(true)}>核实启动结果</button>
  return <>
    {open && active ? <OperationConfirmation title={preview.title} message={preview.message} expiresAt={preview.expiresAt}
      busy={busy} error={state.message} approveDisabled={submitted.current}
      onApprove={() => void request(false)} onReject={dismiss}>
      {state.kind === 'uncertain' && query}
    </OperationConfirmation> : <section aria-label="待核实的 Map 发起">
      <p role="alert">{state.message ?? '正在核实原发起结果…'} 发起身份：<code>{preview.previewId}</code></p>
      {query}<button type="button" disabled={busy} onClick={() => setOpen(true)}>查看发起预览</button>
    </section>}
  </>
}
