import { useEffect, useId, useState } from 'react'
import { InspectorHeading } from '../app/InspectorHeading'
import { NierButton } from '../app/NierButton'
import { loadConfig, type ConfigFile } from '../controllers/configController'
import { configLabel, type ConfigNodes } from './configTree'
import './configPanel.css'

function ConfigTree({ nodes, nested = false }: { nodes: ConfigNodes; nested?: boolean }) {
  return <div className={nested ? 'config-panel__tree inspector-branch' : 'config-panel__tree'}>
    {Array.from(nodes, ([key, node]) => {
      const label = configLabel(key)
      const identity = `${typeof key}:${key}`
      return node.kind === 'group'
        ? <details key={identity} className="config-panel__group" open>
          <summary>{label}</summary>
          <ConfigTree nodes={node.children} nested />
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

  function jumpToFile(id: string) {
    const heading = document.getElementById(id)
    heading?.focus({ preventScroll: true })
    heading?.scrollIntoView({ block: 'start' })
  }

  return <div className="inspector config-panel">
    <InspectorHeading title="Config" meta="只读配置">
      {state.kind === 'ready' && state.files.length > 1 && <nav className="config-index" aria-label="定位配置文件">
        {state.files.map((file, index) => <NierButton key={index} title={file.path}
          onClick={() => jumpToFile(`${fileId}-${index}`)}>
          {file.path.split(/[\\/]/).at(-1)}
        </NierButton>)}
      </nav>}
    </InspectorHeading>
    {state.kind === 'loading' && <p className="inspector-note" role="status">正在读取配置……</p>}
    {state.kind === 'error' && <p className="inspector-note" role="alert">{state.message}</p>}
    {state.kind === 'ready' && (state.files.length === 0
      ? <p className="inspector-note">尚无配置文件。</p>
      : state.files.map((file, index) => {
        const heading = `${fileId}-${index}`
        return <section key={index} className="inspector-sheet config-panel__file" aria-labelledby={heading}>
          <h2 id={heading} className="inspector-bar config-panel__path" tabIndex={-1}>{file.path}</h2>
          {file.error !== null && <p className="inspector-note" role="alert">{file.error}</p>}
          {file.nodes.size > 0 ? <ConfigTree nodes={file.nodes} />
            : file.error === null && <p className="inspector-note">此文件没有配置项。</p>}
        </section>
      }))}
  </div>
}
