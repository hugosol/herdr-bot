import type { MapNode } from '../../controllers/schedulerController'
import './node-policy.css'

const labels = {
  automatic: '自动批准', manual: '人工批准', close: '自动关闭', keep: '保持打开', handoff: '结束节点 · 交给用户',
}
type Policy = keyof typeof labels

function PolicyIcon({ policy }: { policy: Policy }) {
  return <svg className={`scheduler-policy-icon scheduler-policy-${policy}`} aria-hidden="true" viewBox="0 0 24 24" width="20" height="20"
    fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round">
    {policy === 'automatic' && <><circle cx="12" cy="12" r="9" /><path d="m7.5 12 3.2 3.3L17 8.6" /></>}
    {policy === 'manual' && <><circle cx="9" cy="7" r="4" /><path d="M2 21q0-7 7-7t7 7M15 10l3 3 5-7" /></>}
    {(policy === 'close' || policy === 'keep') && <><rect x="2" y="3" width="20" height="18" rx="1" /><path d="M2 8h20" />
      <path d={policy === 'close' ? 'm9 11.5 6 6m0-6-6 6' : 'M8 14.5h8M12 11v7'} /></>}
    {policy === 'handoff' && <><circle cx="16" cy="7" r="4" /><path d="M9 21a7 7 0 0 1 14 0M1 11h8M5 7l4 4-4 4" /></>}
  </svg>
}

export function PolicyMark({ policy }: { policy: Policy }) {
  return <span className={`scheduler-policy-mark scheduler-policy-${policy}`}><PolicyIcon policy={policy} />{labels[policy]}</span>
}

export function NodePolicyLegend() {
  return <details className="scheduler-policy-legend">
    <summary>图例</summary>
    <div>{(Object.keys(labels) as Policy[]).map(policy => <PolicyMark key={policy} policy={policy} />)}</div>
  </details>
}

export function nodePolicyLabel(node: MapNode) {
  if (node.end_node) return labels.handoff
  return `${node.auto_approved === false ? labels.manual : labels.automatic} · ${node.auto_close ? labels.close : labels.keep}`
}

/** The containing node button announces this description without changing its accessible name. */
export function NodePolicyIcons({ node }: { node: MapNode }) {
  return <span className="scheduler-node-policy-icons" aria-hidden="true" data-label={nodePolicyLabel(node)}>
    {node.end_node ? <PolicyIcon policy="handoff" /> : <>
      <PolicyIcon policy={node.auto_approved === false ? 'manual' : 'automatic'} />
      <PolicyIcon policy={node.auto_close ? 'close' : 'keep'} />
    </>}
  </span>
}
