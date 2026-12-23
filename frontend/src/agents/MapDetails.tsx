import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import type { ConsoleNodeExecution, ConsoleWorkflow } from '../controllers/agentController'
import { callStatusLabel, duplicateTitles, type Branch, type FailureLocation } from './SessionTree'
import { ScriptOutput } from './ScriptOutput'
import './map-details.css'

type WorkflowCall = ConsoleWorkflow['calls'][number]
type WorkflowNode = WorkflowCall['nodes'][number]
type NodeStatus = WorkflowNode['status']

const executionLabels: Record<ConsoleNodeExecution['kind'], string> = {
  native: 'Map', external: 'Task', script: 'Script', end: 'End',
}

const statusLabels: Record<NodeStatus, string> = {
  pending: '待执行', planning: '规划中', accepted: '已接受', launched: '已启动',
  'waiting-child': '等待子流程', succeeded: '执行成功', completed: '已完成', failed: '执行失败', unknown: '状态未知',
}
const statusOrder = Object.keys(statusLabels) as NodeStatus[]

function NodeCounts({ nodes }: { nodes: WorkflowNode[] }) {
  const counts: Partial<Record<NodeStatus, number>> = {}
  for (const { status } of nodes) counts[status] = (counts[status] ?? 0) + 1
  const running = (counts.planning ?? 0) + (counts.accepted ?? 0) + (counts.launched ?? 0) + (counts['waiting-child'] ?? 0)
  return <>
    <div className="map-counts">
      <span>已完成 {counts.completed ?? 0}</span>
      <span>执行中 {running}</span>
      {counts.succeeded && <span>执行成功 {counts.succeeded}</span>}
      {counts.pending && <span>待执行 {counts.pending}</span>}
      {counts.unknown && <span>未知 {counts.unknown}</span>}
      <span data-status={counts.failed && 'failed'}>失败 {counts.failed ?? 0}</span>
    </div>
    {nodes.length > 0 && <div className="map-distribution" role="group" aria-label="节点状态分布">
      {statusOrder.map(status => counts[status] && <span key={status} data-status={status}
        style={{ flex: counts[status] }} role="img" aria-label={`${statusLabels[status]} · ${counts[status]}`} title={`${statusLabels[status]} · ${counts[status]}`} />)}
    </div>}
  </>
}

function WorkflowFiles({ files, title }: { files: WorkflowCall['outputs']; title: string }) {
  if (!files?.length) return null
  return <div className="map-outputs">
    <strong>{title}</strong>
    <ul aria-label={title}>{files.map(file => <li key={file.id}>{file.id}：{file.path}{file.dockId && ` · Dock：${file.dockId}`}</li>)}</ul>
  </div>
}

function nodeName(node: WorkflowNode) {
  return node.title?.trim() || node.nodeId
}

type SeenFailures = Map<string, string | undefined>

function NodeDetails({ node, duplicate, seen, location }: {
  node: WorkflowNode; duplicate: boolean; seen: SeenFailures; location?: FailureLocation
}) {
  const { nodeId, status, execution, approved, collected, latestReportBody, outputs, attemptId } = node
  const agentId = execution?.kind === 'external' || execution?.kind === 'end' ? execution.agentId : undefined
  const pid = execution?.kind === 'script' ? execution.pid : undefined
  const name = nodeName(node)
  const identity = name === nodeId ? nodeId : `${name} ${nodeId}`
  const [expanded, setExpanded] = useState(false)
  const details = useRef<HTMLDetailsElement>(null)
  useEffect(() => {
    if (status !== 'failed') return
    const first = !seen.has(nodeId) || seen.get(nodeId) !== attemptId
    if (first) seen.set(nodeId, attemptId)
    if (first || location) details.current!.open = true
    if (location) details.current!.querySelector('summary')?.scrollIntoView?.({ block: 'nearest' })
  }, [status, nodeId, attemptId, seen, location])
  return <details ref={details} className="map-node" data-disclosure={`node:${nodeId}`}
    onToggle={event => setExpanded(event.currentTarget.open)}>
    <summary aria-label={`节点 ${identity} ${statusLabels[status]}`} title={identity}>
      <strong>{name}</strong>
      {duplicate && name !== nodeId && <span className="console-node-id">{nodeId}</span>}
      <span data-status={status}>{statusLabels[status]}</span>
    </summary>
    <div className="map-node-body" role="group" aria-label={`节点 ${nodeId} 的详情`}>
      <div className="map-node-facts">
        <strong>{name}</strong>
        {execution && <span>{executionLabels[execution.kind]}</span>}
        {approved && <span>{approved === 'manual' ? '人工批准' : '自动批准'}</span>}
        {collected !== undefined && <span>{collected ? '已收集' : '未收集'}</span>}
      </div>
      {expanded && execution?.kind === 'script' && attemptId && <ScriptOutput attemptId={attemptId} known node />}
      {latestReportBody && <div className="map-report"><strong>最新报告</strong><p>{latestReportBody}</p></div>}
      <WorkflowFiles files={node.files} title="派发输入" />
      <WorkflowFiles files={outputs} title={status === 'completed' ? '节点成果' : '候选成果'} />
      <dl>
        {name !== nodeId && <><dt>nodeId</dt><dd>{nodeId}</dd></>}
        {attemptId && <><dt>attemptId</dt><dd>{attemptId}</dd></>}
        {agentId && <><dt>agentId</dt><dd>{agentId}</dd></>}
        {pid !== undefined && <><dt>pid</dt><dd>{pid}</dd></>}
      </dl>
    </div>
  </details>
}

type Navigation = {
  location?: FailureLocation
  branches: ReadonlyMap<string, Branch>
  disabled: boolean
  onFocus: (conversationId: number) => void
}

type Reading = { top: number; expanded: Set<string>; seen: SeenFailures }

export function MapDetails({ call, ...navigation }: Navigation & { call?: WorkflowCall }) {
  const [readings] = useState(() => new Map<string, Reading>())
  return call ? <CallDetails key={call.callId} call={call} readings={readings} {...navigation} /> : null
}

function CallDetails({ call, readings, branches, disabled, onFocus, location }: Navigation & {
  call: WorkflowCall
  readings: Map<string, Reading>
}) {
  const viewport = useRef<HTMLElement>(null)
  const [seen] = useState<SeenFailures>(() => readings.get(call.callId)?.seen ?? new Map())
  useLayoutEffect(() => {
    const panel = viewport.current!
    const saved = readings.get(call.callId)
    if (saved) {
      for (const item of panel.querySelectorAll<HTMLDetailsElement>('details[data-disclosure]')) {
        item.open = saved.expanded.has(item.dataset.disclosure!)
      }
      panel.scrollTop = saved.top
    }
    return () => {
      const expanded = new Set<string>()
      for (const item of panel.querySelectorAll<HTMLDetailsElement>('details[open][data-disclosure]')) {
        expanded.add(item.dataset.disclosure!)
      }
      readings.set(call.callId, { top: panel.scrollTop, expanded, seen })
    }
  }, [call.callId, readings, seen])

  const branch = branches.get(call.callId)
  const parent = branch?.parent
  const duplicates = duplicateTitles(call.nodes, nodeName)
  return <section ref={viewport} className="console-map-details" aria-label="执行详情">
    {parent && <button type="button" className="map-navigation" disabled={disabled || parent.conversationId === undefined}
      onClick={() => { if (parent.conversationId !== undefined) onFocus(parent.conversationId) }}>
      <span aria-hidden="true">‹ </span>返回父 Manager
    </button>}
    <div className="map-overview">
      <h3 title={call.mapTitle}><span>{call.mapTitle}</span> · {callStatusLabel(call.status)}</h3>
      <NodeCounts nodes={call.nodes} />
    </div>
    <details className="map-call-info" data-disclosure="call">
      <summary>调用信息</summary>
      <p className="map-notice">会话空闲不表示流程结束。外部节点不会随内部取消自动停止。</p>
      <dl>
        <dt>Map</dt><dd>{call.mapTitle}</dd>
        {branch?.source && <>
          {branch.source.title && <><dt>节点</dt><dd>{branch.source.title}</dd></>}
          <dt>nodeId</dt><dd>{branch.source.nodeId}</dd>
        </>}
        <dt>callId</dt><dd>{call.callId}</dd>
        {call.parentCallId && <><dt>parentCallId</dt><dd>{call.parentCallId}</dd></>}
      </dl>
    </details>
    <WorkflowFiles files={call.bindings} title="变量绑定" />
    {call.nodes.map(node => {
      const child = node.attemptId ? branches.get(node.attemptId)?.call : undefined
      return <div className="map-node-row" key={node.nodeId}>
        <NodeDetails node={node} duplicate={duplicates.has(nodeName(node))} seen={seen}
          location={location?.callId === call.callId && location.nodeId === node.nodeId ? location : undefined} />
        {child && <button type="button" className="map-navigation" aria-label={`进入子 Map ${child.mapTitle}`}
          title={child.mapTitle} disabled={disabled || child.conversationId === undefined}
          onClick={() => { if (child.conversationId !== undefined) onFocus(child.conversationId) }}>
          子 Map <span aria-hidden="true">↗</span>
        </button>}
      </div>
    })}
    <WorkflowFiles files={call.outputs} title="最终输出" />
  </section>
}
