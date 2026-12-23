import { useCallback, useId, useLayoutEffect, useMemo, useRef, useState } from 'react'
import type { WorkflowMap } from '../../controllers/schedulerController'
import { orderedMapNodeIds } from './mapNodeOrder'
import './map-graph.css'

// Every node is included, even if it has no edges. Shared display ordering puts
// prerequisites before dependents and preserves definition order for parallel rows.
function positions(map: WorkflowMap, nodeHeight: number) {
  const levels = new Map<string, number>()
  const rows = new Map<number, number>()
  return orderedMapNodeIds(map).map((id) => {
    const column = map.nodes[id].blocked_by.reduce((level, parent) => Math.max(level, (levels.get(parent) ?? -1) + 1), 0)
    levels.set(id, column)
    const row = rows.get(column) ?? 0
    rows.set(column, row + 1)
    return { id, x: 24 + column * 300, y: 24 + row * (nodeHeight + 32) }
  })
}

type View = { scale: number; x: number; y: number }
type Size = { width: number; height: number }
const nodeWidth = 220

// Keep a large graph reachable at both ends; center graphs smaller than the viewport.
function constrain(view: View, size: Size, width: number, height: number): View {
  const axis = (offset: number, extent: number, viewport: number) => extent <= viewport
    ? (viewport - extent) / 2
    : Math.max(viewport - extent - 24, Math.min(24, offset))
  return { ...view, x: axis(view.x, width * view.scale, size.width), y: axis(view.y, height * view.scale, size.height) }
}

export function MapGraph({ map, selectedId, onSelect, botProblems = {} }: {
  map: WorkflowMap; selectedId: string | null; onSelect: (id: string) => void; botProblems?: Record<string, string>
}) {
  const instanceId = useId()
  const markerId = `${instanceId}-arrow`
  const viewportRef = useRef<HTMLDivElement>(null)
  const dragRef = useRef<{ pointerId: number; x: number; y: number } | null>(null)
  const [dragging, setDragging] = useState(false)
  const [size, setSize] = useState<Size>({ width: 640, height: 384 })
  const [view, setView] = useState<View>({ scale: 1, x: 0, y: 0 })
  const nodeHeight = 104
  const nodes = useMemo(() => positions(map, nodeHeight), [map, nodeHeight])
  const byId = useMemo(() => new Map(nodes.map((node) => [node.id, node])), [nodes])
  const width = Math.max(280, ...nodes.map((node) => node.x + nodeWidth + 24))
  const height = Math.max(152, ...nodes.map((node) => node.y + nodeHeight + 24))
  const fitScale = Math.min(1, size.width / width, size.height / height)
  const prerequisites = new Set(selectedId === null ? [] : map.nodes[selectedId]?.blocked_by ?? [])
  const successors = new Set(nodes.filter(({ id }) => selectedId !== null && map.nodes[id].blocked_by.includes(selectedId)).map(({ id }) => id))

  useLayoutEffect(() => {
    const viewport = viewportRef.current
    if (!viewport) return
    const measure = () => {
      const { width: measuredWidth, height: measuredHeight } = viewport.getBoundingClientRect()
      if (measuredWidth <= 0 || measuredHeight <= 0) return
      setSize(previous => previous.width === measuredWidth && previous.height === measuredHeight
        ? previous : { width: measuredWidth, height: measuredHeight })
    }
    measure()
    if (typeof ResizeObserver === 'undefined') {
      window.addEventListener('resize', measure)
      return () => window.removeEventListener('resize', measure)
    }
    const observer = new ResizeObserver(measure)
    observer.observe(viewport)
    return () => observer.disconnect()
  }, [nodes.length === 0])

  // A new Map starts fitted. Resizing also restores an overview without moving focus.
  const fit = useCallback(() => {
    setView(constrain({ scale: fitScale, x: 0, y: 0 }, size, width, height))
  }, [size, fitScale, width, height])
  useLayoutEffect(fit, [nodes, fit])

  const revealNode = useCallback((id: string) => {
    const node = byId.get(id)
    if (!node) return
    setView((current) => {
      // Zoom out only when a whole focused node cannot fit at the current scale.
      const scale = Math.min(current.scale, (size.width - 32) / nodeWidth, (size.height - 32) / nodeHeight)
      const left = node.x * scale + current.x
      const top = node.y * scale + current.y
      const right = left + nodeWidth * scale
      const bottom = top + nodeHeight * scale
      const x = left < 16 ? current.x + 16 - left : right > size.width - 16 ? current.x + size.width - 16 - right : current.x
      const y = top < 16 ? current.y + 16 - top : bottom > size.height - 16 ? current.y + size.height - 16 - bottom : current.y
      return constrain({ scale, x, y }, size, width, height)
    })
  }, [byId, size, width, height, nodeHeight])

  useLayoutEffect(() => {
    // Selection reveals its node without fitting the Map again.
    if (selectedId !== null) revealNode(selectedId)
  }, [selectedId, revealNode])

  if (nodes.length === 0) return <p className="scheduler-graph-empty">此 Map 没有 node。</p>

  function zoom(factor: number) {
    const scale = Math.max(fitScale, Math.min(2, view.scale * factor))
    const ratio = scale / view.scale
    setView(constrain({ scale, x: size.width / 2 + (view.x - size.width / 2) * ratio,
      y: size.height / 2 + (view.y - size.height / 2) * ratio }, size, width, height))
  }

  return <div className="scheduler-graph">
    <div className="scheduler-graph-controls">
      <button type="button" aria-label="缩小依赖图" disabled={view.scale <= fitScale} onClick={() => zoom(0.8)}>−</button>
      <span>{Math.round(view.scale * 100)}%</span>
      <button type="button" aria-label="放大依赖图" disabled={view.scale >= 2} onClick={() => zoom(1.25)}>+</button>
      <button type="button" onClick={fit}>适应画布</button>
    </div>
    <div className="scheduler-graph-viewport" ref={viewportRef} data-dragging={dragging || undefined}>
      <svg viewBox={`0 0 ${size.width} ${size.height}`} role="group" aria-label="Map 依赖图"
        onPointerDown={(event) => {
          if (!event.isPrimary || event.button !== 0 || dragRef.current || (event.target instanceof Element && event.target.closest('button'))) return
          event.preventDefault()
          dragRef.current = { pointerId: event.pointerId, x: event.clientX, y: event.clientY }
          event.currentTarget.setPointerCapture?.(event.pointerId)
          setDragging(true)
        }}
        onPointerMove={(event) => {
          const drag = dragRef.current
          if (!drag || drag.pointerId !== event.pointerId) return
          const dx = event.clientX - drag.x, dy = event.clientY - drag.y
          drag.x = event.clientX
          drag.y = event.clientY
          setView((current) => constrain({ ...current, x: current.x + dx, y: current.y + dy }, size, width, height))
        }}
        onPointerUp={(event) => {
          if (dragRef.current?.pointerId !== event.pointerId) return
          dragRef.current = null
          setDragging(false)
          if (event.currentTarget.hasPointerCapture?.(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId)
        }}
        onPointerCancel={() => { dragRef.current = null; setDragging(false) }}
        onLostPointerCapture={() => { dragRef.current = null; setDragging(false) }}>
        <defs><marker id={markerId} viewBox="0 0 10 10" refX="10" refY="5" markerWidth="10" markerHeight="10" orient="auto" markerUnits="userSpaceOnUse">
          <path d="M 0 0 L 10 5 L 0 10 z" fill="var(--nier-info)" />
        </marker></defs>
        <g transform={`translate(${view.x} ${view.y}) scale(${view.scale})`}>
          {nodes.flatMap((target) => map.nodes[target.id].blocked_by.map((sourceId, index) => {
            const source = byId.get(sourceId)
            if (!source) return null
            const x1 = source.x + nodeWidth, y1 = source.y + nodeHeight / 2, x2 = target.x, y2 = target.y + nodeHeight / 2
            const middle = (x1 + x2) / 2
            const related = sourceId === selectedId || target.id === selectedId
            return <path key={`${target.id}-${index}`} role="img" aria-label={`${sourceId} → ${target.id}`}
              className={`scheduler-graph-edge${related ? ' scheduler-graph-edge-related' : ''}`}
              d={source.x < target.x
                ? `M ${x1} ${y1} C ${middle} ${y1}, ${middle} ${y2}, ${x2} ${y2}`
                : `M ${x1} ${y1} h 16 V ${target.y - 16} H ${x2 - 16} V ${y2} h 16`}
              markerEnd={`url(#${markerId})`} />
          }))}
          {nodes.map(({ id, x, y }) => <foreignObject key={id} x={x} y={y} width={nodeWidth} height={nodeHeight}>
            <button type="button" className={`scheduler-node${prerequisites.has(id) || successors.has(id) ? ' scheduler-node-related' : ''}`}
              aria-pressed={selectedId === id} aria-label={`${map.nodes[id].title} ${id}`}
              data-end-node={String(map.nodes[id].end_node ?? false)} data-approval-mode={map.nodes[id].end_node ? undefined : map.nodes[id].auto_approved === false ? 'manual' : 'auto'}
              onFocus={() => revealNode(id)} onClick={() => onSelect(id)}>
              {!map.nodes[id].end_node && map.nodes[id].auto_approved === false && <svg className="scheduler-node-shape" aria-hidden="true" viewBox="0 0 100 100" preserveAspectRatio="none">
                <polygon points="7,1 93,1 99,13 99,87 93,99 7,99 1,87 1,13" vectorEffect="non-scaling-stroke" />
              </svg>}
              <strong title={map.nodes[id].title}>{map.nodes[id].title}</strong><span className="scheduler-node-id-label" title={id}>{id}</span>
              {map.nodes[id].end_node && <small className="scheduler-node-relation">结束节点 · 交给用户</small>}
              {prerequisites.has(id) && <small className="scheduler-node-relation">直接前置</small>}
              {successors.has(id) && <small className="scheduler-node-relation">直接后继</small>}
              {botProblems[id] && <small className="scheduler-node-problem">{botProblems[id]}</small>}
            </button>
          </foreignObject>)}
        </g>
      </svg>
    </div>
  </div>
}
