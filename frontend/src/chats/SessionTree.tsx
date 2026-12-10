import { useState } from 'react'
import type { ReactNode } from 'react'
import type { OrchestrateChat, OrchestrateConversationPhase, OrchestrateNodeExecution, OrchestratePhase, OrchestrateTool, OrchestrateToolTarget, OrchestrateWorkflow } from '../controllers/chatController'

type WorkflowCall = OrchestrateWorkflow['calls'][number]
type WorkflowNode = WorkflowCall['nodes'][number]
type TaskDelegation = OrchestrateTool & { target: OrchestrateToolTarget }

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

const order = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' })
const compareIds = (left?: string, right?: string) => order.compare(left ?? '', right ?? '')

type Branch = {
  call: WorkflowCall
  nodes: { node: WorkflowNode; child?: Branch }[]
  children: Branch[]
}

type FocusProps = {
  focusedConversationId: number
  disabled: boolean
  onFocus?: (conversationId: number) => void
  phases: Map<number, OrchestratePhase>
}

function buildBranch(call: WorkflowCall, calls: Map<string, WorkflowCall>, rendered: Set<string>): Branch {
  rendered.add(call.callId)
  const dispatched = call.nodes.filter(node => node.attemptId !== undefined)
    .sort((left, right) => compareIds(left.attemptId, right.attemptId))
  const nodes = dispatched.map(node => {
    const child = node.attemptId === undefined ? undefined : calls.get(node.attemptId)
    return {
      node,
      child: child && child.callId !== call.callId && !rendered.has(child.callId)
        ? buildBranch(child, calls, rendered) : undefined,
    }
  })
  const children = [...calls.values()].filter(child => child.parentCallId === call.callId &&
      !rendered.has(child.callId) && !dispatched.some(node => node.attemptId === child.callId))
    .sort((left, right) => compareIds(left.callId, right.callId))
    .map(child => buildBranch(child, calls, rendered))
  return { call, nodes, children }
}

function ConversationEdge({ call, focusedConversationId, disabled, onFocus, phases, children }: FocusProps & {
  call: WorkflowCall
  children: ReactNode
}) {
  const conversationId = call.conversationId
  const selected = conversationId !== undefined && conversationId === focusedConversationId
  const phase = conversationId === undefined ? undefined : phases.get(conversationId)
  return <button type="button" className="orchestrate-tree-row orchestrate-tree-edge"
    aria-label={`Map manager ${call.mapTitle}`}
    aria-current={selected ? 'true' : undefined}
    data-phase={phase}
    disabled={disabled || conversationId === undefined || onFocus === undefined}
    onClick={() => { if (conversationId !== undefined) onFocus?.(conversationId) }}>
    {children}
    <ConversationPhase phase={phase} />
  </button>
}

const endpointKinds = { external: 'task', script: 'script', end: 'end' } as const

function endpointTarget(execution: OrchestrateNodeExecution) {
  if (execution.kind === 'script') {
    return execution.pid === undefined ? undefined : { name: 'pid', value: String(execution.pid) }
  }
  if (execution.kind === 'external' || execution.kind === 'end') {
    return execution.chatId ? { name: 'chatId', value: execution.chatId } : undefined
  }
  return undefined
}

function NodeEndpoint({ node }: { node: WorkflowNode }) {
  const [expanded, setExpanded] = useState(false)
  const execution = node.execution
  const endpoint = execution && execution.kind !== 'native' ? execution : undefined
  const target = endpoint && endpointTarget(endpoint)
  return <>
    <div className="orchestrate-tree-virtual">
      <span className="orchestrate-tree-virtual-edge" aria-hidden="true" />
      <button type="button" className="orchestrate-tree-endpoint" aria-label={`节点 ${node.nodeId} ${node.status}`}
        aria-expanded={expanded} onClick={() => setExpanded(value => !value)}>
        <span className="orchestrate-tree-kind">节点</span>
        <strong>{node.nodeId}</strong>
        <span className="orchestrate-tree-status">{node.status}</span>
      </button>
    </div>
    {expanded && endpoint && <div className="orchestrate-tree-details" role="group" aria-label={`节点 ${node.nodeId} 的详情`}>
      <dl>
        <div><dt>{target?.name ?? (endpoint.kind === 'script' ? 'pid' : 'chatId')}</dt>
          <dd>{target?.value ?? 'pending'}</dd></div>
        <div><dt>kind</dt><dd>{endpointKinds[endpoint.kind]}</dd></div>
        <div><dt>status</dt><dd>{node.status}</dd></div>
        {node.approved != null && <div><dt>approved</dt><dd>{node.approved}</dd></div>}
        {node.collected !== undefined && <div><dt>collected</dt><dd>{String(node.collected)}</dd></div>}
      </dl>
    </div>}
  </>
}

function NodeBranch({ node, child, ...focus }: { node: WorkflowNode; child?: Branch } & FocusProps) {
  if (node.execution?.kind === 'native') {
    return child
      ? <CallBranch branch={child} {...focus} />
      : <li aria-label={`Map manager ${node.nodeId}`}>
        <div className="orchestrate-tree-row">
          <span className="orchestrate-tree-kind">Map manager</span>
          <strong>{node.nodeId}</strong>
          <span className="orchestrate-tree-status">{node.status}</span>
        </div>
      </li>
  }
  return <li aria-label={`节点 ${node.nodeId}`}>
    <NodeEndpoint node={node} />
    {child && <ol aria-label={`${node.nodeId} 的 dispatch`}>
      <CallBranch branch={child} {...focus} />
    </ol>}
  </li>
}

function BranchItems({ branch, ...focus }: { branch: Branch } & FocusProps) {
  return <>
    {branch.nodes.map(({ node, child }) => <NodeBranch key={node.nodeId} node={node} child={child} {...focus} />)}
    {branch.children.map(child => <CallBranch key={child.call.callId} branch={child} {...focus} />)}
  </>
}

function isTaskDelegation(tool: OrchestrateTool, conversationId: number): tool is TaskDelegation {
  return tool.conversationId === conversationId && tool.name === 'chief_delegate' && tool.target?.kind === 'task'
}

function TaskDelegationBranch({ tool }: { tool: TaskDelegation }) {
  const target = tool.target
  const label = target.botId ?? target.taskId ?? '委派'
  return <li aria-label={`Task 委派 ${label}`}>
    <div className="orchestrate-tree-virtual">
      <span className="orchestrate-tree-virtual-edge" aria-hidden="true" />
      <button type="button" className="orchestrate-tree-endpoint" aria-label={`Task 委派 ${label}`}>
        <span className="orchestrate-tree-kind">Task</span>
        <strong>{label}</strong>
      </button>
    </div>
  </li>
}

function CallBranch({ branch, ...focus }: { branch: Branch } & FocusProps) {
  return <li aria-label={`Map manager ${branch.call.mapTitle}`}>
    <ConversationEdge call={branch.call} {...focus}>
      <span className="orchestrate-tree-kind">Map manager</span>
      <strong>{branch.call.mapTitle}</strong>
      <span className="orchestrate-tree-status">{callStatusLabel(branch.call.status)}</span>
    </ConversationEdge>
    <ol aria-label={`${branch.call.mapTitle} 的分支`}>
      <BranchItems branch={branch} {...focus} />
    </ol>
  </li>
}

export function SessionTree({ chat, calls = [], tools = [], phases = [], focusedConversationId = chat.conversationId, disabled = false, onFocus }: {
  chat: OrchestrateChat
  calls?: OrchestrateWorkflow['calls']
  tools?: OrchestrateTool[]
  phases?: OrchestrateConversationPhase[]
  focusedConversationId?: number
  disabled?: boolean
  onFocus?: (conversationId: number) => void
}) {
  const rootCall = calls.find(call => call.conversationId === chat.conversationId)
  const byCallId = new Map(calls.map(call => [call.callId, call]))
  const rendered = new Set<string>()
  const rootBranch = rootCall ? buildBranch(rootCall, byCallId, rendered) : undefined
  const topLevel: Branch[] = []
  const rootless = calls.filter(call => !call.parentCallId || !byCallId.has(call.parentCallId))
    .sort((left, right) => compareIds(left.callId, right.callId))
  for (const call of rootless) {
    if (!rendered.has(call.callId)) topLevel.push(buildBranch(call, byCallId, rendered))
  }
  const delegations: TaskDelegation[] = []
  const delegated = new Set<string>()
  for (const tool of tools) {
    if (!isTaskDelegation(tool, chat.conversationId) || delegated.has(tool.callId)) continue
    delegated.add(tool.callId)
    delegations.push(tool)
  }
  const rootTitle = rootCall?.mapTitle ?? chat.name
  const hasBranches = Boolean(rootBranch?.nodes.length || rootBranch?.children.length || topLevel.length || delegations.length)
  const phaseByConversation = new Map(phases.map(entry => [entry.conversationId, entry.phase]))
  const focus = { focusedConversationId, disabled, onFocus, phases: phaseByConversation }
  const rootSelected = focusedConversationId === chat.conversationId
  const rootPhase = phaseByConversation.get(chat.conversationId)
  return <section className="orchestrate-session-tree" aria-label="会话树">
    <h3>会话树</h3>
    <ol>
      <li aria-label="根 conversation">
        <button type="button" className="orchestrate-tree-row orchestrate-tree-edge"
          aria-label="根 conversation" aria-current={rootSelected ? 'true' : undefined}
          data-phase={rootPhase}
          disabled={disabled || onFocus === undefined} onClick={() => onFocus?.(chat.conversationId)}>
          <span className="orchestrate-tree-kind">根 conversation</span>
          <strong>{rootTitle}</strong>
          {rootCall && <span className="orchestrate-tree-status">{callStatusLabel(rootCall.status)}</span>}
          <ConversationPhase phase={rootPhase} />
        </button>
        {hasBranches
          ? <ol aria-label={`${rootTitle} 的分支`}>
            {rootBranch && <BranchItems branch={rootBranch} {...focus} />}
            {topLevel.map(branch => <CallBranch key={branch.call.callId} branch={branch} {...focus} />)}
            {delegations.map(tool => <TaskDelegationBranch key={tool.callId} tool={tool} />)}
          </ol>
          : <p className="orchestrate-tree-empty">尚无 Map 分支。</p>}
      </li>
    </ol>
  </section>
}
