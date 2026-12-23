import { useEffect, useMemo, useRef, useState } from 'react'
import type { BotCatalog } from '../../../controllers/botController'
import { loadMap, type MapNode, type WorkflowMap } from '../../../controllers/schedulerController'
import { parseError, project, type Child, type Flow, type FlowFile, type Group } from './projection'
import { FlowCanvas } from './FlowCanvas'
import './file-flow.css'

type Level = { file: string; map: WorkflowMap; parent?: MapNode; ancestors: string[] }

function useFlow(level: Level, targets: Map<string, string>) {
  const calls = useMemo(() => {
    const result = new Map<string, Child>()
    for (const [id, node] of Object.entries(level.map.nodes)) {
      const file = targets.get(node.bot_id)
      if (!file) continue
      const cyclic = file === level.file || level.ancestors.includes(file)
      result.set(id, cyclic ? { file, error: `循环引用：${file}` } : { file })
    }
    return result
  }, [level, targets])
  const [loaded, setLoaded] = useState(calls)
  useEffect(() => {
    const controller = new AbortController()
    const { signal } = controller
    const pending = new Map<string, string[]>()
    for (const [id, child] of calls) {
      if (child.error) continue
      const ids = pending.get(child.file)
      if (ids) ids.push(id)
      else pending.set(child.file, [id])
    }
    setLoaded(calls)
    for (const [file, ids] of pending) {
      function settle(child: Child) {
        if (signal.aborted) return
        setLoaded(previous => {
          const next = new Map(previous)
          for (const id of ids) next.set(id, child)
          return next
        })
      }
      void loadMap(file, signal).then(map => {
        if (signal.aborted) return
        const cycles = new Map<string, string>()
        for (const [id, node] of Object.entries(map.nodes)) {
          const target = targets.get(node.bot_id)
          if (target && (target === file || target === level.file || level.ancestors.includes(target))) cycles.set(id, target)
        }
        settle({ file, map, cycles })
      }, error => {
        const reason = error instanceof Error ? error.message : '定义不可读'
        settle({ file, error: `子 Map 读取失败：${file} · ${reason}` })
      })
    }
    return () => controller.abort()
  }, [calls, level, targets])
  return useMemo(() => project(level.map, loaded, level.parent), [level, loaded])
}

function Details({ flow, file, locate, close }: {
  flow: Flow; file: FlowFile; locate: (key: string) => void; close: () => void
}) {
  return <>
    <header><h4>{file.id}</h4><button type="button" onClick={close}>关闭文件详情</button></header>
    {file.description && <p className="scheduler-text">{file.description}</p>}
    <p className="flow-meta">{file.badges.join(' · ')}</p>
    {file.details.map((detail, i) => <p className="scheduler-text" key={i}>{detail}</p>)}
    {(['outputs', 'inputs'] as const).map(side => {
      const entries = flow.works.flatMap(work => {
        const ports = work[side].filter(p => p.key === file.key)
        if (!ports.length) return []
        const scope = work.scope && flow.groups.find(group => group.key === work.scope)?.title
        return <button key={work.key} type="button" onClick={() => locate(work.key)}>
          {scope && `${scope} / `}{work.title} · {ports.map(p => p.port).join('、')} <span aria-hidden="true">↗</span>
        </button>
      })
      return entries.length > 0 && <div className="flow-relations" key={side}>
        <strong>{side === 'outputs' ? '提供节点 · 输出形参' : '使用节点 · 输入形参'}</strong>{entries}
      </div>
    })}
  </>
}

function FlowLevel({ level, targets, descend }: {
  level: Level; targets: Map<string, string>; descend: (level: Level) => void
}) {
  const flow = useFlow(level, targets)
  const [selection, setSelection] = useState<{ file?: string; work?: string }>({})
  const [message, setMessage] = useState('')
  const list = useRef<HTMLElement>(null)
  if (!flow) return <p className="flow-notice" role="alert">{parseError}</p>
  const file = flow.files.find(item => item.key === selection.file)
  const groups = new Map(flow.groups.map(group => [group.key, group.title]))
  function enter({ key, child }: Group) {
    if (!child.map) return
    if (!child.map.variables.length) { setMessage('该子 Map 没有文件变量'); return }
    setMessage('')
    descend({ file: child.file, map: child.map, parent: level.map.nodes[key], ancestors: [...level.ancestors, level.file] })
  }
  function choose(key: string) {
    setMessage('')
    setSelection({ file: key })
    const index = flow!.files.findIndex(item => item.key === key)
    const panel = list.current
    const target = panel?.querySelectorAll('button')[index]
    if (!panel || !target) return
    const bounds = panel.getBoundingClientRect(), row = target.getBoundingClientRect()
    if (row.top < bounds.top || row.bottom > bounds.bottom) panel.scrollTop += row.top - bounds.top
  }
  function locate(work: string) {
    setMessage('')
    setSelection({ file: file?.key, work })
  }
  return <>
    {!level.map.variables.length && <p className="flow-notice">当前 Map 未声明文件变量</p>}
    {message && <p className="flow-notice" role="status">{message}</p>}
    <FlowCanvas flow={flow} selection={selection} choose={choose} locate={locate} enter={enter} />
    <div className="flow-reading">
      <section ref={list} aria-label="文件变量列表" className="flow-list">
        <h4>文件变量 <span>{flow.files.length}</span></h4>
        {flow.files.map(item => <button key={item.key} type="button" aria-pressed={item === file} onClick={() => choose(item.key)}>
          <strong>{item.id}</strong><small>{item.scope && `${groups.get(item.scope)} / `}{item.badges.join(' · ')}</small>
        </button>)}
      </section>
      <aside key={file?.key} aria-label="文件详情" className="flow-details">
        {file ? <Details flow={flow} file={file} locate={locate} close={() => setSelection({})} />
          : <><h4>文件详情</h4><p className="flow-meta">从画布或列表选择文件，查看来源、使用节点与公开接口。</p></>}
      </aside>
    </div>
  </>
}

export function FileFlow({ file, map, catalog }: { file: string; map: WorkflowMap; catalog: BotCatalog }) {
  const targets = useMemo(() => {
    const result = new Map<string, string>()
    for (const bot of catalog.bots) if (bot.map_file) result.set(bot.id, bot.map_file)
    return result
  }, [catalog])
  const [path, setPath] = useState<Level[]>([{ file, map, ancestors: [] }])
  return <div className="file-flow">
    <nav aria-label="文件流转路径">
      {path.map(({ map, parent }, i) => <span key={i}>
        {i !== 0 && <span aria-hidden="true"> / </span>}
        {i === path.length - 1 ? <strong aria-current="page">{map.title}</strong>
          : <button type="button" onClick={() => setPath(path.slice(0, i + 1))}>{map.title}</button>}
        {parent && <small>经 {parent.title}</small>}
      </span>)}
    </nav>
    {path.map((level, i) => <div key={i} hidden={i !== path.length - 1}>
      <FlowLevel level={level} targets={targets} descend={next => setPath([...path, next])} />
    </div>)}
  </div>
}
