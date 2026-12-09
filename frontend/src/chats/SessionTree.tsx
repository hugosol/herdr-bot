import type { ReactNode } from 'react'
import type { DurableChat, DurableWorkflow } from '../controllers/chatController'

type WorkflowCall = DurableWorkflow['calls'][number]
type WorkflowNode = WorkflowCall['nodes'][number]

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

type FocusProps = {
  focusedConversationId: number
  disabled: boolean
  onFocus?: (conversationId: number) => void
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

function ConversationEdge({ call, focusedConversationId, disabled, onFocus, children }: FocusProps & {
  call: WorkflowCall
  children: ReactNode
}) {
  const conversationId = call.conversationId
  const selected = conversationId !== undefined && conversationId === focusedConversationId
  return <button type="button" className="durable-tree-row durable-tree-edge"
    aria-label={`Map manager ${call.mapTitle}`}
    aria-current={selected ? 'true' : undefined}
    disabled={disabled || conversationId === undefined || onFocus === undefined}
    onClick={() => { if (conversationId !== undefined) onFocus?.(conversationId) }}>
    {children}
  </button>
}

function BranchItems({ branch, ...focus }: { branch: Branch } & FocusProps) {
  return <>
    {branch.nodes.map(({ node, child }) => <li key={node.nodeId} aria-label={`节点 ${node.nodeId}`}>
      <div className="durable-tree-row">
        <span className="durable-tree-kind">节点</span>
        <strong>{node.nodeId}</strong>
        <span className="durable-tree-status">{node.status}</span>
      </div>
      {child && <ol aria-label={`${node.nodeId} 的 dispatch`}>
        <CallBranch branch={child} {...focus} />
      </ol>}
    </li>)}
    {branch.children.map(child => <CallBranch key={child.call.callId} branch={child} {...focus} />)}
  </>
}

function CallBranch({ branch, ...focus }: { branch: Branch } & FocusProps) {
  return <li aria-label={`Map manager ${branch.call.mapTitle}`}>
    <ConversationEdge call={branch.call} {...focus}>
      <span className="durable-tree-kind">Map manager</span>
      <strong>{branch.call.mapTitle}</strong>
      <span className="durable-tree-status">{callStatusLabel(branch.call.status)}</span>
    </ConversationEdge>
    <ol aria-label={`${branch.call.mapTitle} 的分支`}>
      <BranchItems branch={branch} {...focus} />
    </ol>
  </li>
}

export function SessionTree({ chat, calls = [], focusedConversationId = chat.conversationId, disabled = false, onFocus }: {
  chat: DurableChat
  calls?: DurableWorkflow['calls']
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
  const rootTitle = rootCall?.mapTitle ?? chat.name
  const hasBranches = Boolean(rootBranch?.nodes.length || rootBranch?.children.length || topLevel.length)
  const focus = { focusedConversationId, disabled, onFocus }
  const rootSelected = focusedConversationId === chat.conversationId
  return <section className="durable-session-tree" aria-label="会话树">
    <h3>会话树</h3>
    <ol>
      <li aria-label="根 conversation">
        <button type="button" className="durable-tree-row durable-tree-edge"
          aria-label="根 conversation" aria-current={rootSelected ? 'true' : undefined}
          disabled={disabled || onFocus === undefined} onClick={() => onFocus?.(chat.conversationId)}>
          <span className="durable-tree-kind">根 conversation</span>
          <strong>{rootTitle}</strong>
          {rootCall && <span className="durable-tree-status">{callStatusLabel(rootCall.status)}</span>}
        </button>
        {hasBranches
          ? <ol aria-label={`${rootTitle} 的分支`}>
            {rootBranch && <BranchItems branch={rootBranch} {...focus} />}
            {topLevel.map(branch => <CallBranch key={branch.call.callId} branch={branch} {...focus} />)}
          </ol>
          : <p className="durable-tree-empty">尚无 Map 分支。</p>}
      </li>
    </ol>
  </section>
}
