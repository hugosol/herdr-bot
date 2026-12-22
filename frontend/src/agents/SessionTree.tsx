import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import type { OrchestrateAgent, OrchestrateConversationPhase, OrchestratePhase, OrchestrateTool, OrchestrateWorkflow } from '../controllers/agentController'

type WorkflowCall = OrchestrateWorkflow['calls'][number]
const callStatuses = { active: '执行中', finished: '已结束', cancelled: '已取消' } as const
export function callStatusLabel(status: WorkflowCall['status']) {
  return callStatuses[status]
}

const phaseLabels = { generating: '生成中', tools: '工具中', waiting: '等待中', 'after-run': '运行后', idle: '空闲', failed: '失败' } as const

function ConversationPhase({ phase }: { phase?: OrchestratePhase }) {
  return phase && <>
    <span className="orchestrate-tree-phase" data-phase={phase}>{phaseLabels[phase]}</span>
    <span className="orchestrate-tree-flow" aria-hidden="true" />
  </>
}

export function directTasks(tools: OrchestrateTool[] | undefined, rootId: number) {
  if (!tools?.length) return
  let tasks: Map<string, string> | undefined
  for (const tool of tools) {
    if (tool.conversationId !== rootId || tool.name !== 'chief_delegate' || tool.target?.kind !== 'task') continue
    tasks ??= new Map()
    tasks.set(tool.callId, tool.target.botId ?? tool.target.taskId ?? '委派')
  }
  return tasks
}

export type FailureLocation = { callId: string; nodeId: string; attemptId?: string; ancestors: Set<string> }
type WorkflowNode = WorkflowCall['nodes'][number]
export type Branch = { call: WorkflowCall; parent?: WorkflowCall; source?: WorkflowNode; children: Branch[]; failures: number }

export function duplicateTitles<T>(items: T[], title: (item: T) => string) {
  const seen = new Set<string>()
  const duplicates = new Set<string>()
  for (const item of items) {
    const name = title(item)
    if (seen.has(name)) duplicates.add(name)
    else seen.add(name)
  }
  return duplicates
}

function branchName({ source, call }: Branch) {
  return source?.title?.trim() || source?.nodeId || call.mapTitle
}

const order = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' })

export function managerBranches(calls: WorkflowCall[], root?: WorkflowCall) {
  const branches = new Map<string, Branch>()
  const dispatchParents = new Map<string, { parent: Branch; node: WorkflowNode }>()
  for (const call of calls) {
    const branch: Branch = { call, children: [], failures: 0 }
    branches.set(call.callId, branch)
    for (const node of call.nodes) {
      if (node.attemptId) dispatchParents.set(node.attemptId, { parent: branch, node })
    }
  }
  const top: Branch[] = []
  for (const branch of branches.values()) {
    const { call } = branch
    if (call === root) continue
    const dispatch = dispatchParents.get(call.callId)
    branch.source = dispatch?.node
    const parent = dispatch?.parent ?? (call.parentCallId ? branches.get(call.parentCallId) : undefined)
    branch.parent = parent?.call
    if (parent && parent.call !== root) parent.children.push(branch)
    else top.push(branch)
  }
  const byId = (a: Branch, b: Branch) => order.compare(a.call.callId, b.call.callId)
  let firstFailure: { call: WorkflowCall; node: WorkflowCall['nodes'][number] } | undefined
  function countFailures(branch: Branch): number {
    const { call } = branch
    for (const node of call.nodes) {
      if (node.status !== 'failed') continue
      firstFailure ??= { call, node }
      branch.failures++
    }
    for (const child of branch.children.sort(byId)) branch.failures += countFailures(child)
    return branch.failures
  }
  let failures = root ? countFailures(branches.get(root.callId)!) : 0
  for (const branch of top.sort(byId)) failures += countFailures(branch)
  return { top, branches, failures, firstFailure }
}

type FocusProps = {
  location?: FailureLocation
  focusedConversationId: number
  disabled: boolean
  onFocus: (conversationId: number) => void
  phases: Map<number, OrchestratePhase>
}

function TreeItem({ title, disambiguator, call, conversationId, children, root = false, focus, tasks, failures }: {
  disambiguator?: string
  failures: number
  title: string
  call?: WorkflowCall
  conversationId?: number
  children: Branch[]
  root?: boolean
  focus: FocusProps
  tasks?: Map<string, string>
}) {
  const [expanded, setExpanded] = useState(true)
  const label = root ? '根 conversation' : `Map manager ${call!.mapTitle}`
  const fullName = disambiguator ? `${title} · ${disambiguator}` : title
  const branchLabel = `${call?.mapTitle ?? title} 的分支`
  const duplicates = children.length > 1 ? duplicateTitles(children, branchName) : undefined
  const live = conversationId === undefined ? undefined : focus.phases.get(conversationId)
  const terminal = call && call.status !== 'active'
  const phase = live === 'failed' || (!terminal && !failures) ? live : undefined
  const located = focus.location && call?.callId === focus.location.callId
  useLayoutEffect(() => {
    if (focus.location && (root || (call && focus.location.ancestors.has(call.callId)))) setExpanded(true)
  }, [focus.location, root, call?.callId])
  const hasChildren = children.length > 0 || Boolean(tasks?.size)
  return <li aria-label={label}>
    <div className="orchestrate-tree-item">
      {hasChildren && <button type="button" className="orchestrate-tree-disclosure" aria-expanded={expanded}
        aria-label={branchLabel} onClick={() => setExpanded(!expanded)}>{expanded ? '▾' : '▸'}</button>}
      <button type="button" className="orchestrate-tree-row orchestrate-tree-edge" aria-label={label}
        title={fullName} aria-description={fullName}
        data-located={located || undefined} aria-current={conversationId === focus.focusedConversationId ? 'true' : undefined} data-phase={phase}
        disabled={focus.disabled || conversationId === undefined}
        onClick={() => { if (conversationId !== undefined) focus.onFocus(conversationId) }}>
        {root && <span className="orchestrate-tree-kind">根</span>}
        <strong>{title}</strong>
        {disambiguator && <span className="orchestrate-node-id">{disambiguator}</span>}
        {failures > 0 && <span className="orchestrate-failure-count">{failures} 失败</span>}
        {call && (terminal || (!phase && !failures)) && <span className="orchestrate-tree-status">{callStatusLabel(call.status)}</span>}
        {conversationId === undefined && <span className="orchestrate-tree-status">{call?.status === 'active' ? '正在建立会话' : '会话不可用'}</span>}
        <ConversationPhase phase={phase} />
      </button>
    </div>
    {hasChildren && <ol aria-label={branchLabel} hidden={!expanded}>
      {children.map(branch => <TreeItem key={branch.call.callId} title={branchName(branch)} call={branch.call}
        disambiguator={duplicates?.has(branchName(branch)) ? branch.source?.nodeId ?? branch.call.callId : undefined}
        conversationId={branch.call.conversationId} failures={branch.failures} focus={focus}>{branch.children}</TreeItem>)}
      {tasks && Array.from(tasks, ([id, name]) => <li key={id} aria-label={`Task 委派 ${name}`}>
        <div className="orchestrate-tree-row orchestrate-tree-task"><span className="orchestrate-tree-kind">Task</span><strong title={name}>{name}</strong></div>
      </li>)}
    </ol>}
  </li>
}

export function SessionTree({ agent, branches, root, tasks, phases, failures, ...focus }: {
  failures: number
  agent: OrchestrateAgent
  branches: Branch[]
  root?: WorkflowCall
  tasks?: Map<string, string>
  phases?: OrchestrateConversationPhase[]
} & Omit<FocusProps, 'phases'>) {
  const phaseById = new Map(phases?.map(entry => [entry.conversationId, entry.phase]))
  const tree = useRef<HTMLElement>(null)
  useEffect(() => {
    if (focus.location) tree.current?.querySelector('[data-located]')?.scrollIntoView?.({ block: 'nearest' })
  }, [focus.location])
  return <section ref={tree} className="orchestrate-session-tree" aria-label="会话树">
    <h3>会话树</h3>
    <ol>
      <TreeItem root failures={failures} title={root?.mapTitle ?? agent.name} call={root} conversationId={agent.conversationId}
        tasks={tasks} focus={{ ...focus, phases: phaseById }}>{branches}</TreeItem>
    </ol>
  </section>
}
