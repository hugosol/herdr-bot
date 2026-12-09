import type { DurableChat, DurableTool, DurableToolTarget, DurableWorkflow } from '../controllers/chatController'

type WorkflowCall = DurableWorkflow['calls'][number]
type WorkflowNode = WorkflowCall['nodes'][number]
type TaskDelegation = DurableTool & { target: DurableToolTarget }

const callStatuses = { active: '执行中', finished: '已结束', cancelled: '已取消' } as const
export function callStatusLabel(status: WorkflowCall['status']) {
  return callStatuses[status]
}

const order = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' })
const compareIds = (left?: string, right?: string) => order.compare(left ?? '', right ?? '')

type Branch = {
  call: WorkflowCall
  nodes: { node: WorkflowNode; child?: Branch }[]
  children: Branch[]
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

function CallRow({ call }: { call: WorkflowCall }) {
  return <div className="durable-tree-row">
    <span className="durable-tree-kind">Map manager</span>
    <strong>{call.mapTitle}</strong>
    <span className="durable-tree-status">{callStatusLabel(call.status)}</span>
  </div>
}

function NodeBranch({ node, child }: { node: WorkflowNode; child?: Branch }) {
  if (node.execution?.kind === 'native') {
    return child
      ? <CallBranch branch={child} />
      : <li aria-label={`Map manager ${node.nodeId}`}>
        <div className="durable-tree-row">
          <span className="durable-tree-kind">Map manager</span>
          <strong>{node.nodeId}</strong>
          <span className="durable-tree-status">{node.status}</span>
        </div>
      </li>
  }
  return <li aria-label={`节点 ${node.nodeId}`}>
    <div className="durable-tree-virtual">
      <span className="durable-tree-virtual-edge" aria-hidden="true" />
      <button type="button" className="durable-tree-endpoint" aria-label={`节点 ${node.nodeId} ${node.status}`}>
        <span className="durable-tree-kind">节点</span>
        <strong>{node.nodeId}</strong>
        <span className="durable-tree-status">{node.status}</span>
      </button>
    </div>
    {child && <ol aria-label={`${node.nodeId} 的 dispatch`}>
      <CallBranch branch={child} />
    </ol>}
  </li>
}

function BranchItems({ branch }: { branch: Branch }) {
  return <>
    {branch.nodes.map(({ node, child }) => <NodeBranch key={node.nodeId} node={node} child={child} />)}
    {branch.children.map(child => <CallBranch key={child.call.callId} branch={child} />)}
  </>
}

function isTaskDelegation(tool: DurableTool, conversationId: number): tool is TaskDelegation {
  return tool.conversationId === conversationId && tool.name === 'chief_delegate' && tool.target?.kind === 'task'
}

function TaskDelegationBranch({ tool }: { tool: TaskDelegation }) {
  const target = tool.target
  const label = target.botId ?? target.taskId ?? '委派'
  return <li aria-label={`Task 委派 ${label}`}>
    <div className="durable-tree-virtual">
      <span className="durable-tree-virtual-edge" aria-hidden="true" />
      <button type="button" className="durable-tree-endpoint" aria-label={`Task 委派 ${label}`}>
        <span className="durable-tree-kind">Task</span>
        <strong>{label}</strong>
      </button>
    </div>
  </li>
}

function CallBranch({ branch }: { branch: Branch }) {
  return <li aria-label={`Map manager ${branch.call.mapTitle}`}>
    <CallRow call={branch.call} />
    <ol aria-label={`${branch.call.mapTitle} 的分支`}>
      <BranchItems branch={branch} />
    </ol>
  </li>
}

export function SessionTree({ chat, calls = [], tools = [] }: {
  chat: DurableChat; calls?: DurableWorkflow['calls']; tools?: DurableTool[]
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
  return <section className="durable-session-tree" aria-label="会话树">
    <h3>会话树</h3>
    <ol>
      <li aria-label="根 conversation">
        <div className="durable-tree-row">
          <span className="durable-tree-kind">根 conversation</span>
          <strong>{rootTitle}</strong>
          {rootCall && <span className="durable-tree-status">{callStatusLabel(rootCall.status)}</span>}
        </div>
        {hasBranches
          ? <ol aria-label={`${rootTitle} 的分支`}>
            {rootBranch && <BranchItems branch={rootBranch} />}
            {topLevel.map(branch => <CallBranch key={branch.call.callId} branch={branch} />)}
            {delegations.map(tool => <TaskDelegationBranch key={tool.callId} tool={tool} />)}
          </ol>
          : <p className="durable-tree-empty">尚无 Map 分支。</p>}
      </li>
    </ol>
  </section>
}
