import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import type { ConsoleNodeExecution, ConsoleWorkflow } from '../controllers/agentController'
import { callStatusLabel, duplicateTitles, InspectIcon, type Branch, type FailureLocation } from './SessionTree'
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
  'waiting-child': '等待子流程', succeeded: '待交接', completed: '已交接', failed: '执行失败', unknown: '状态未知',
}

const groupLabels = {
  completed: statusLabels.completed, running: '执行中', succeeded: statusLabels.succeeded,
  failed: '失败', pending: statusLabels.pending, unknown: statusLabels.unknown,
}
type StatusGroup = keyof typeof groupLabels
const groups = Object.keys(groupLabels) as StatusGroup[]

function statusGroup(status: NodeStatus): StatusGroup {
  switch (status) {
    case 'planning': case 'accepted': case 'launched': case 'waiting-child': return 'running'
    default: return status
  }
}

function MapOverview({ call }: { call: WorkflowCall }) {
  const { nodes } = call
  const counts = { completed: 0, running: 0, succeeded: 0, failed: 0, pending: 0, unknown: 0 }
  for (const node of nodes) counts[statusGroup(node.status)]++
  return <div className="map-overview">
    <div className="map-progress">
      <span data-call-status={call.status}>{callStatusLabel(call.status)}</span>
      <strong>{counts.completed} / {nodes.length} 已交接</strong>
    </div>
    {nodes.length > 0 && <>
      <div className="map-distribution" role="group" aria-label="节点状态分布">
        {groups.map(group => {
          const count = counts[group]
          if (!count) return null
          const label = `${groupLabels[group]} · ${count}`
          return <span key={group} data-status={group} style={{ flex: count }} role="img" aria-label={label} title={label} />
        })}
      </div>
      <div className="map-counts" aria-hidden="true">
        {groups.map(group => counts[group] > 0 && <span key={group} data-status={group}>{groupLabels[group]} {counts[group]}</span>)}
      </div>
    </>}
  </div>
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

function TechnicalDetails({ node }: { node: WorkflowNode }) {
  const { nodeId, attemptId, execution } = node
  const agentId = execution?.kind === 'external' || execution?.kind === 'end' ? execution.agentId : undefined
  const pid = execution?.kind === 'script' ? execution.pid : undefined
  const conversationId = execution?.kind === 'native' ? execution.conversationId : undefined
  const showId = nodeName(node) !== nodeId
  if (!showId && !attemptId && !agentId && pid === undefined && conversationId === undefined) return null
  return <details className="map-technical" data-disclosure={`technical:${nodeId}`}>
    <summary>技术详情</summary>
    <dl>
      {showId && <><dt>nodeId</dt><dd>{nodeId}</dd></>}
      {attemptId && <><dt>attemptId</dt><dd>{attemptId}</dd></>}
      {agentId && <><dt>agentId</dt><dd>{agentId}</dd></>}
      {pid !== undefined && <><dt>pid</dt><dd>{pid}</dd></>}
      {conversationId !== undefined && <><dt>conversationId</dt><dd>{conversationId}</dd></>}
    </dl>
  </details>
}

type SeenFailures = Map<string, string | undefined>
type Reading = { top: number; expanded: Set<string>; seen: SeenFailures }

function NodeDetails({ node, duplicate, seen, location, saved, child }: {
  node: WorkflowNode; duplicate: boolean; seen: SeenFailures; location?: FailureLocation; saved?: Reading; child?: Branch
}) {
  const { nodeId, status, execution, approved, collected, latestReportBody, outputs, attemptId } = node
  const name = nodeName(node)
  const identity = name === nodeId ? nodeId : `${name} ${nodeId}`
  const disclosure = `node:${nodeId}`
  const [expanded, setExpanded] = useState(() => saved?.expanded.has(disclosure) ?? false)
  const details = useRef<HTMLDetailsElement>(null)
  useEffect(() => {
    if (status !== 'failed') return
    const first = !seen.has(nodeId) || seen.get(nodeId) !== attemptId
    if (first) seen.set(nodeId, attemptId)
    if (first || location) details.current!.open = true
    if (location) details.current!.querySelector('summary')?.scrollIntoView?.({ block: 'nearest' })
  }, [status, nodeId, attemptId, seen, location])
  return <details ref={details} className="map-node" data-disclosure={disclosure}
    onToggle={event => setExpanded(event.currentTarget.open)}>
    <summary aria-label={`节点 ${identity} ${statusLabels[status]}`} title={identity}>
      <span className="map-node-name">
        <strong>{name}</strong>
        {duplicate && name !== nodeId && <span className="console-node-id">{nodeId}</span>}
      </span>
      {execution && <span className="map-node-type">{executionLabels[execution.kind]}</span>}
      <span data-status={statusGroup(status)}>{statusLabels[status]}</span>
    </summary>
    <div className="map-node-body" role="group" aria-label={`节点 ${nodeId} 的详情`}>
      {node.request && <div className="map-report"><strong>节点要求</strong><p>{node.request}</p></div>}
      <WorkflowFiles files={node.files} title="派发输入" />
      <div className="map-executor">
        <strong>执行者</strong> {execution ? executionLabels[execution.kind] : status === 'pending' ? '尚未派发' : '未记录'}
        {child && ` · ${child.mapName}`}
      </div>
      {expanded && execution?.kind === 'script' && attemptId && <ScriptOutput attemptId={attemptId} known node />}
      {latestReportBody && <div className="map-report"><strong>最新报告</strong><p>{latestReportBody}</p></div>}
      <WorkflowFiles files={outputs} title={status === 'completed' ? '节点成果' : '候选成果'} />
      {(approved || collected !== undefined) && <div className="map-node-facts">
        {approved && <span>{approved === 'manual' ? '人工批准' : '自动批准'}</span>}
        {collected !== undefined && <span>{collected ? '已收集' : '未收集'}</span>}
      </div>}
      <TechnicalDetails node={node} />
    </div>
  </details>
}

type Navigation = {
  location?: FailureLocation
  branches: ReadonlyMap<string, Branch>
  disabled: boolean
  detached: boolean
  onInspect: (callId: string) => void
  onFocus: (conversationId: number) => void
}

export function MapDetails({ call, ...navigation }: Navigation & { call?: WorkflowCall }) {
  const [readings] = useState(() => new Map<string, Reading>())
  return call ? <CallDetails key={call.callId} call={call} readings={readings} {...navigation} /> : null
}

function CallDetails({ call, readings, branches, disabled, detached, onInspect, onFocus, location }: Navigation & {
  call: WorkflowCall
  readings: Map<string, Reading>
}) {
  const viewport = useRef<HTMLElement>(null)
  const [saved] = useState(() => readings.get(call.callId))
  const [seen] = useState<SeenFailures>(() => saved?.seen ?? new Map())
  useLayoutEffect(() => {
    const panel = viewport.current!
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
  }, [call.callId, readings, saved, seen])

  function navigation(target: WorkflowCall) {
    return {
      disabled: disabled || (!detached && target.conversationId === undefined),
      onClick: () => {
        if (detached) onInspect(target.callId)
        else if (target.conversationId !== undefined) onFocus(target.conversationId)
      },
    }
  }

  const branch = branches.get(call.callId)!
  const { parent, mapName: title } = branch
  const duplicates = duplicateTitles(call.nodes, nodeName)
  return <section ref={viewport} className="console-map-details" aria-label="执行详情" data-detached={detached || undefined}>
    <header className="map-heading">
      {parent && <button type="button" className="map-navigation" {...navigation(parent)}>
        <svg aria-hidden="true" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5"><path d="m7 3-5 5 5 5M2 8h12" /></svg>
        返回父 Manager
      </button>}
      <h3 aria-label={`${title} · ${callStatusLabel(call.status)}`}>
        {detached && <InspectIcon />}{title}
      </h3>
    </header>
    <MapOverview call={call} />
    <WorkflowFiles files={call.outputs} title="交付成果" />
    <div className="map-node-heading">
      <h4>节点详情</h4>
      <details className="map-call-info" data-disclosure="call">
        <summary>调用信息</summary>
        <p className="map-notice">会话空闲不表示流程结束。外部节点不会随内部取消自动停止。</p>
        <dl>
          <dt>Map</dt><dd>{title}</dd>
          {branch.source && <>
            {branch.source.title && <><dt>节点</dt><dd>{branch.source.title}</dd></>}
            <dt>nodeId</dt><dd>{branch.source.nodeId}</dd>
          </>}
          <dt>callId</dt><dd>{call.callId}</dd>
          {call.parentCallId && <><dt>parentCallId</dt><dd>{call.parentCallId}</dd></>}
        </dl>
        <WorkflowFiles files={call.bindings} title="变量绑定" />
      </details>
    </div>
    {call.nodes.map(node => {
      const child = node.attemptId ? branches.get(node.attemptId) : undefined
      return <div className="map-node-row" key={node.nodeId}>
        <NodeDetails node={node} duplicate={duplicates.has(nodeName(node))} seen={seen} saved={saved} child={child}
          location={location?.callId === call.callId && location.nodeId === node.nodeId ? location : undefined} />
        {child && <button type="button" className="map-navigation" aria-label={`进入子 Map ${child.mapName}`}
          title={`进入子 Map ${child.mapName}`} {...navigation(child.call)}><svg aria-hidden="true" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round"><path d="M4 12 12 4M4 4h8v8" /></svg></button>}
      </div>
    })}
  </section>
}
