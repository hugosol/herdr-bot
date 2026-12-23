import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import type { ConsoleAgent, ConsoleConversationPhase, ConsolePhase, ConsoleTool, ConsoleWorkflow } from '../controllers/agentController'

type WorkflowCall = ConsoleWorkflow['calls'][number]
const callStatuses = { active: '执行中', finished: '已结束', cancelled: '已取消' } as const
export function callStatusLabel(status: WorkflowCall['status']) {
  return callStatuses[status]
}

const phaseLabels = { generating: '生成中', tools: '工具中', waiting: '等待中', 'after-run': '运行后', idle: '空闲', failed: '失败' } as const

function ConversationPhase({ phase }: { phase?: ConsolePhase }) {
  return phase && <>
    <span className="console-tree-phase" data-phase={phase}>{phaseLabels[phase]}</span>
    <span className="console-tree-flow" aria-hidden="true" />
  </>
}

export function directTasks(tools: ConsoleTool[] | undefined, rootId: number) {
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
export type Branch = { call: WorkflowCall; mapName: string; parent?: WorkflowCall; source?: WorkflowNode; children: Branch[]; failures: number }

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

function branchName({ source, mapName }: Branch) {
  return source?.title?.trim() || mapName
}

export function InspectIcon() {
  return <svg aria-hidden="true" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.7">
    <path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12Z" />
    <circle cx="12" cy="12" r="3" />
  </svg>
}

const order = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' })

export function managerBranches(calls: WorkflowCall[], root: WorkflowCall | undefined, titles: Record<string, string>) {
  const branches = new Map<string, Branch>()
  const dispatchParents = new Map<string, { parent: Branch; node: WorkflowNode }>()
  for (const call of calls) {
    const mapName = call.mapName?.trim() || (Object.hasOwn(titles, call.mapTitle) && titles[call.mapTitle].trim()) || call.mapTitle.replace(/\.json$/i, '')
    const branch: Branch = { call, mapName, children: [], failures: 0 }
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
  inspectedCallId?: string
  onInspect: (callId: string) => void
  disabled: boolean
  onFocus: (conversationId: number) => void
  phases: Map<number, ConsolePhase>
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
  const current = conversationId === focus.focusedConversationId
  const preview = !current && call && focus.inspectedCallId === call.callId
  const label = root ? title : `Map manager ${title}`
  const fullName = disambiguator ? `${title} · ${disambiguator}` : title
  const branchLabel = `${title} 的分支`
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
    <div className="console-tree-item" data-preview={preview || undefined}>
      {hasChildren && <button type="button" className="console-tree-disclosure" aria-expanded={expanded}
        aria-label={branchLabel} onClick={() => setExpanded(!expanded)}><svg aria-hidden="true" width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round"><path d="m6 4 4 4-4 4" /></svg></button>}
      <button type="button" className="console-tree-row console-tree-edge" aria-label={label}
        title={fullName} aria-description={fullName}
        data-located={located || undefined} aria-current={current ? 'true' : undefined} data-phase={phase}
        disabled={focus.disabled || conversationId === undefined}
        onClick={() => { if (conversationId !== undefined) focus.onFocus(conversationId) }}>
        <strong>{title}</strong>
        {disambiguator && <span className="console-node-id">{disambiguator}</span>}
        {failures > 0 && <span className="console-failure-count">{failures} 失败</span>}
        {call && (terminal || (!phase && !failures)) && <span className="console-tree-status">{callStatusLabel(call.status)}</span>}
        {conversationId === undefined && <span className="console-tree-status">{call?.status === 'active' ? '正在建立会话' : '会话不可用'}</span>}
        <ConversationPhase phase={phase} />
      </button>
      {call && <button type="button" className="console-tree-inspect" aria-label={`查看执行详情：${fullName}`}
        aria-pressed={focus.inspectedCallId === call.callId} title={`查看执行详情：${fullName}`}
        onClick={() => focus.onInspect(call.callId)}>
        <InspectIcon />
      </button>}
    </div>
    {hasChildren && <ol aria-label={branchLabel} hidden={!expanded}>
      {children.map(branch => <TreeItem key={branch.call.callId} title={branchName(branch)} call={branch.call}
        disambiguator={duplicates?.has(branchName(branch)) ? branch.source?.nodeId ?? branch.call.callId : undefined}
        conversationId={branch.call.conversationId} failures={branch.failures} focus={focus}>{branch.children}</TreeItem>)}
      {tasks && Array.from(tasks, ([id, name]) => <li key={id} aria-label={`Task 委派 ${name}`}>
        <div className="console-tree-row console-tree-task"><span className="console-tree-kind">Task</span><strong title={name}>{name}</strong></div>
      </li>)}
    </ol>}
  </li>
}

export function SessionTree({ agent, branches, root, tasks, phases, failures, ...focus }: {
  failures: number
  agent: ConsoleAgent
  branches: Branch[]
  root?: WorkflowCall
  tasks?: Map<string, string>
  phases?: ConsoleConversationPhase[]
} & Omit<FocusProps, 'phases'>) {
  const phaseById = new Map(phases?.map(entry => [entry.conversationId, entry.phase]))
  const tree = useRef<HTMLElement>(null)
  useEffect(() => {
    if (focus.location) tree.current?.querySelector('[data-located]')?.scrollIntoView?.({ block: 'nearest' })
  }, [focus.location])
  return <section ref={tree} className="console-session-tree" aria-label="会话树">
    <ol>
      <TreeItem root failures={failures} title="conversation" call={root} conversationId={agent.conversationId}
        tasks={tasks} focus={{ ...focus, phases: phaseById }}>{branches}</TreeItem>
    </ol>
  </section>
}
