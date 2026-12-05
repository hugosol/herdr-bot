import { useEffect, useId, useState } from 'react'
import { NierTitleText } from '../app/NierTitleText'
import { loadConfig, type ConfigFile } from '../controllers/configController'
import { configLabel, type ConfigNodes } from './configTree'
import './configPanel.css'

function ConfigTree({ nodes }: { nodes: ConfigNodes }) {
  return <div className="config-panel__tree">
    {Array.from(nodes, ([key, node]) => {
      const label = configLabel(key)
      const identity = `${typeof key}:${key}`
      return node.kind === 'group'
        ? <details key={identity} className="config-panel__group" open>
          <summary>{label}</summary>
          <ConfigTree nodes={node.children} />
        </details>
        : <dl key={identity} className="config-panel__value">
          <dt>{label}</dt>
          <dd>{typeof node.value === 'string' ? node.value : JSON.stringify(node.value)}</dd>
        </dl>
    })}
  </div>
}

type ConfigState =
  | { kind: 'loading' }
  | { kind: 'error'; message: string }
  | { kind: 'ready'; files: ConfigFile[] }

export function ConfigPanel() {
  const [state, setState] = useState<ConfigState>({ kind: 'loading' })
  const fileId = useId()

  useEffect(() => {
    const abort = new AbortController()
    void loadConfig(abort.signal).then(files => {
      if (!abort.signal.aborted) setState({ kind: 'ready', files })
    }, (error: Error) => {
      if (!abort.signal.aborted) setState({ kind: 'error', message: error.message })
    })
    return () => abort.abort()
  }, [])

  return <div className="config-panel">
    <h1 className="nier-page-title"><NierTitleText>Config</NierTitleText></h1>
    {state.kind === 'loading' && <p className="config-panel__notice" role="status">正在读取配置……</p>}
    {state.kind === 'error' && <p className="config-panel__notice" role="alert">{state.message}</p>}
    {state.kind === 'ready' && (state.files.length === 0
      ? <p className="config-panel__notice">尚无配置文件。</p>
      : state.files.map((file, index) => {
        const heading = `${fileId}-${index}`
        return <section key={index} className="config-panel__file" aria-labelledby={heading}>
          <h2 id={heading} className="config-panel__path">{file.path}</h2>
          {file.error !== null && <p className="config-panel__notice" role="alert">{file.error}</p>}
          {file.nodes.size > 0 ? <ConfigTree nodes={file.nodes} />
            : file.error === null && <p className="config-panel__notice">此文件没有配置项。</p>}
        </section>
      }))}
  </div>
}
