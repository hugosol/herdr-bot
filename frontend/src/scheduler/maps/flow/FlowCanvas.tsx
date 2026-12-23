import { useId, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { layout, type Scene } from './layout'
import type { Flow, Group } from './projection'

type View = { x: number; y: number; scale: number }
type CanvasProps = {
  flow: Flow; selection: { file?: string; work?: string }
  choose: (key: string) => void; locate: (key: string) => void; enter: (group: Group) => void
}

export function FlowCanvas({ flow, selection, choose, locate, enter }: CanvasProps) {
  const scene = useMemo(() => layout(flow), [flow])
  const viewport = useRef<HTMLDivElement>(null)
  const drag = useRef<{ id: number; x: number; y: number } | null>(null)
  const arrow = useId()
  const [size, setSize] = useState({ width: 900, height: 360 })
  const [view, setView] = useState<View | 'fit' | null>(null)
  const fit = Math.min(1, size.width / scene.width, size.height / scene.height)
  const manual = view === 'fit' ? null : view
  const scale = manual?.scale ?? (view === 'fit' ? fit : Math.max(.68, fit))
  const x = manual?.x ?? Math.max(0, (size.width - scene.width * scale) / 2)
  const y = manual?.y ?? Math.max(0, (size.height - scene.height * scale) / 2)
  const { activeWorks, activeFiles, activePorts } = useMemo(() => {
    const activeWorks = new Set<string>(), activeFiles = new Set<string>()
    const activePorts = new Map<string, Set<string>>()
    const group = selection.work && flow.groups.find(item => item.workKey === selection.work)
    function highlight(scope: string, item: Group | Flow['works'][number]) {
      const ports = activePorts.get(scope) ?? new Set<string>()
      for (const port of item.inputs) { ports.add(port.key); activeFiles.add(port.key) }
      for (const port of item.outputs) { ports.add(port.key); activeFiles.add(port.key) }
      activePorts.set(scope, ports)
    }
    if (group) highlight(group.key, group)
    if (!selection.work && selection.file) activeFiles.add(selection.file)
    for (const work of flow.works) {
      const active = group ? group.key === work.scope : selection.work ? selection.work === work.key
        : selection.file && (work.inputs.some(p => p.key === selection.file) || work.outputs.some(p => p.key === selection.file))
      if (!active) continue
      activeWorks.add(work.key)
      highlight(work.scope, work)
    }
    return { activeWorks, activeFiles, activePorts }
  }, [flow, selection])
  const focused = !!(selection.file || selection.work)

  useLayoutEffect(() => {
    const el = viewport.current!
    function measure() {
      const { clientWidth: width, clientHeight: height } = el
      if (width && height) setSize(old => old.width === width && old.height === height ? old : { width, height })
    }
    measure()
    if (typeof ResizeObserver === 'undefined') return
    const observer = new ResizeObserver(measure)
    observer.observe(el)
    return () => observer.disconnect()
  }, [])

  function reveal(button: HTMLElement) {
    const rect = button.getBoundingClientRect(), bounds = viewport.current!.getBoundingClientRect()
    const dx = rect.left < bounds.left || rect.right > bounds.right ? bounds.left - rect.left + (bounds.width - rect.width) / 2 : 0
    const dy = rect.top < bounds.top || rect.bottom > bounds.bottom ? bounds.top - rect.top + (bounds.height - rect.height) / 2 : 0
    if (dx || dy) setView({ scale, x: x + dx, y: y + dy })
  }
  useLayoutEffect(() => {
    const target = viewport.current?.querySelector<HTMLElement>('[data-locate]')
    if (target) {
      reveal(target)
      const rect = viewport.current!.getBoundingClientRect()
      if (rect.bottom < 0 || rect.top > window.innerHeight) viewport.current!.scrollIntoView({ block: 'nearest' })
    }
  }, [selection, scene])

  function zoom(next: number) {
    const ratio = next / scale
    setView({ scale: next, x: x * ratio + size.width * (1 - ratio) / 2, y: y * ratio + size.height * (1 - ratio) / 2 })
  }
  function render({ lines, blocks, width, height, unusedY }: Scene, scope = '') {
    return <>
      <svg className="flow-lines" aria-hidden="true" width={width} height={height}>
        {lines.map(({ path, work, file, boundary, entersFile }, i) => {
          const active = work ? activeWorks.has(work) : activePorts.get(boundary ?? scope)?.has(file) || (!selection.work && selection.file === file)
          return <path key={i} d={path} data-active={active || undefined} data-muted={focused && !active || undefined} markerEnd={entersFile ? `url(#${arrow})` : undefined} />
        })}
      </svg>
      {unusedY !== undefined && <strong className="flow-unused" style={{ top: unusedY }}>未引用变量</strong>}
      {blocks.map(({ item, x: left, y: top, width, height, next, left: inlets, axis }, index) => {
        const style = { left, top, width, height }
        switch (item.kind) {
          case 'file': {
            const { file } = item
            return <button type="button" key={file.key} style={style} className="work-option flow-card" aria-label={`文件 ${file.id}`}
              aria-pressed={selection.file === file.key} data-active={activeFiles.has(file.key) || undefined}
              data-locate={!selection.work && selection.file === file.key || undefined} onClick={() => choose(file.key)}>
              <strong title={file.id}>
                <svg aria-hidden="true" width="16" height="18" viewBox="0 0 16 18" fill="none" stroke="currentColor" strokeWidth="1.4">
                  <path d="M2 1h7l5 5v11H2z M9 1v5h5 M5 10h6 M5 13h4" />
                </svg>
                <span>{file.id}</span>
              </strong>
              {file.description && <span title={file.description}>{file.description}</span>}
              {file.badges.length > 0 && <small>{file.badges.join(' · ')}</small>}
            </button>
          }
          case 'work': {
            const { work } = item
            const active = activeWorks.has(work.key)
            return <button type="button" style={style} key={work.key} aria-label={`交接 ${work.title}`} className="flow-work"
              data-active={active || undefined} data-muted={focused && !active || undefined} aria-pressed={selection.work === work.key}
              data-locate={selection.work === work.key || undefined}
              onClick={() => locate(work.key)} title={work.error || work.title}>
              <strong style={{ bottom: height - axis + 8 }}>{work.title}</strong>
              <span aria-hidden="true" className="flow-handoff" style={{ top: axis }}
                data-in={!work.inputs.length ? 'start' : inlets.length > 1 ? 'join' : undefined}
                data-out={!work.outputs.length ? 'end' : next.length > 1 ? 'fork' : undefined} />
              {work.error && <small role="alert" style={{ top: axis + 8 }}>{work.error}</small>}
            </button>
          }
          case 'port':
            return <span key={index} style={style} className="flow-pin" title={item.port.port} data-active={activePorts.get(scope)?.has(item.port.key) || (!selection.work && selection.file === item.port.key) || undefined}>{item.port.port}</span>
          case 'group': {
            const { group, content } = item
            const { child } = group
            const selected = selection.work === group.workKey
            const message = child.error ?? (!child.map ? '正在读取子 Map…' : !child.map.variables.length ? '未声明文件变量' : '')
            return <section style={style} key={`group:${group.key}`} className="flow-group" aria-label={group.title} data-active={selected || undefined}>
              <header data-locate={selected || undefined}>
                <svg aria-hidden="true" width="18" height="18" viewBox="0 0 18 18" fill="none" stroke="currentColor" strokeWidth="1.4">
                  <path d="m1 6 8-4 8 4-8 4z M1 9.5l8 4 8-4 M1 13l8 4 8-4" />
                </svg>
                <strong title={child.file}>{group.title}</strong>
                <button type="button" disabled={!child.map || !!child.error} aria-label={`进入 ${group.title}`} onClick={() => enter(group)}>进入 →</button>
              </header>
              <div className="flow-interior">{render(content, group.key)}
                {message && <span style={{ top: content.blocks.length ? content.height : 0 }} role={child.error ? 'alert' : 'status'} className="flow-message">{message}</span>}
              </div>
            </section>
          }
        }
      })}
    </>
  }
  return <>
    <div className="flow-toolbar">
      <span>拖动平移 · 点击文件或交接名称查看关联</span>
      <button type="button" aria-label="缩小文件流转图" onClick={() => zoom(Math.max(Math.min(.2, fit), scale / 1.25))}>−</button>
      <output>{Math.round(scale * 100)}%</output>
      <button type="button" aria-label="放大文件流转图" onClick={() => zoom(Math.min(2, scale * 1.25))}>＋</button>
      <button type="button" onClick={() => setView('fit')}>适应画布</button>
    </div>
    <div role="group" aria-label="文件流转图" className="flow-viewport" ref={viewport} style={{ height: scene.height + 32 }}
      onFocusCapture={event => { if (event.target.matches('button:focus-visible')) reveal(event.target) }}
      onPointerDown={event => {
        if (event.button !== 0 || !event.isPrimary || (event.target as Element).closest('button')) return
        event.currentTarget.setPointerCapture(event.pointerId)
        drag.current = { id: event.pointerId, x: event.clientX - x, y: event.clientY - y }
      }}
      onPointerMove={event => {
        const start = drag.current
        if (start?.id === event.pointerId) setView({ x: event.clientX - start.x, y: event.clientY - start.y, scale })
      }}
      onLostPointerCapture={() => { drag.current = null }}>
      <svg width="0" height="0" aria-hidden="true"><defs>
        <marker id={arrow} viewBox="0 0 10 10" refX="10" refY="5" markerUnits="userSpaceOnUse" markerWidth="9" markerHeight="9" orient="auto">
          <path d="M0 0 L10 5 L0 10 z" fill="context-stroke" />
        </marker>
      </defs></svg>
      <div className="flow-scene" style={{ width: scene.width, height: scene.height, transform: `translate(${x}px, ${y}px) scale(${scale})` }}>
        {render(scene)}
      </div>
    </div>
  </>
}
