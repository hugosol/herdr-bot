import { useId } from 'react'
import type { NodeDock } from '../../controllers/schedulerController'
import { PolicyMark } from './NodePolicyIcons'
import './node-settings.css'

export type NodeSettingsValue = { dock: NodeDock; auto_approved: boolean; auto_close: boolean; end_node?: boolean }
export type QuickPolicy = {
  settings?: NodeSettingsValue
  busy: boolean
  onToggle: (key: 'auto_approved' | 'auto_close') => void
  onSave: () => void
  onCancel: () => void
}

type Props = { value: NodeSettingsValue; script?: boolean } & (
  { readOnly: true; botName?: string; quick?: QuickPolicy } |
  { readOnly?: false; disabled: boolean; onChange: (patch: Partial<NodeSettingsValue>) => void }
)

function PolicySummary({ value, script, quick, botName }: Extract<Props, { readOnly: true }>) {
  const { dock, auto_approved, auto_close, end_node } = value
  const dockName = typeof dock === 'string' ? dock || '未绑定'
    : dock.input_id === undefined ? '执行时指定' : `来自节点输入 ${dock.input_id}`
  const approval = <PolicyMark policy={auto_approved ? 'automatic' : 'manual'} />
  const close = <PolicyMark policy={auto_close ? 'close' : 'keep'} />
  return <section aria-label="node 配置概览" className="scheduler-policy-summary">
    <div className="scheduler-node-context">
      {botName && <><span>{botName}</span><span aria-hidden="true">·</span></>}
      <span className="scheduler-dock-setting">Dock：{dockName}</span>
    </div>
    <div className="scheduler-quick-policy">
      {end_node ? <PolicyMark policy="handoff" /> : script ? <>
        {approval}{auto_close && close}<span>脚本固定 · 无会话</span>
      </> : quick ? <>
        <button type="button" disabled={quick.busy} title={auto_approved ? '点击切换为人工批准' : '点击切换为自动批准'} onClick={() => quick.onToggle('auto_approved')}>{approval}</button>
        <button type="button" disabled={quick.busy} title={auto_close ? '点击切换为保持打开' : '点击切换为自动关闭'} onClick={() => quick.onToggle('auto_close')}>{close}</button>
        {quick.settings && <div className="scheduler-quick-actions">
          <span role="status">{quick.busy ? '保存中…' : '未保存'}</span>
          <button type="button" disabled={quick.busy} onClick={quick.onCancel}>取消</button>
          <button type="button" disabled={quick.busy} onClick={quick.onSave}>保存</button>
        </div>}
      </> : <>{approval}{close}</>}
    </div>
    {script && (!auto_approved || auto_close) && <p role="status">当前策略与脚本冲突，请在编辑中改为自动批准且不关闭会话。</p>}
  </section>
}

/** Full editor settings never rewrite the content JSON draft. */
export function NodeSettings(props: Props) {
  const id = useId()
  if (props.readOnly) return <PolicySummary {...props} />
  const { value } = props
  return <section aria-label="node 配置概览" className="scheduler-node-settings">
    <div className="scheduler-status-setting">
      <span className="scheduler-setting-label">end_node</span>
      <label className="scheduler-setting-choice"><input type="checkbox" aria-label="end_node" checked={value.end_node === true} disabled={props.disabled} aria-describedby={`${id}-end-help`} onChange={event => props.onChange({ end_node: event.target.checked })} />结束节点 · 交给用户</label>
      <p id={`${id}-end-help`} className="scheduler-help">每个 Map 最多一个结束节点，只能绑定普通 normal Task 的 Bot（非 Map／脚本），不能有后继，也不能交付新成果。其他所有节点完成后才可派发；派发成功后由管理者显式结束 Run，不表示业务完成。无需节点报告或 complete，Agent 保持开放且可 Resume，不自动关闭。保存后可用「检查」核对。</p>
      {value.end_node && <p className="scheduler-help">成果批准／auto_close 对结束节点不适用；原值保留，取消结束节点后恢复显示。</p>}
    </div>
    {!value.end_node && <div className="scheduler-status-grid">
      <div className="scheduler-status-setting" data-policy={value.auto_approved === false ? 'manual' : 'auto'}>
        <span className="scheduler-setting-label">成果批准 · auto_approved</span>
        <strong className="scheduler-state-mark">{value.auto_approved === false ? '人工批准' : '自动批准'}<small>{String(value.auto_approved)}</small></strong>
        {!props.script && <fieldset className="scheduler-policy-options" aria-label="auto_approved" disabled={props.disabled}>
          {(['auto', 'manual'] as const).map(mode => <label key={mode} className="scheduler-setting-choice"><input type="radio" aria-label={mode} name={`${id}-approval-mode`} value={mode} checked={value.auto_approved === (mode === 'auto')} onChange={() => props.onChange({ auto_approved: mode === 'auto' })} />{mode === 'auto' ? '自动（默认）' : '人工'}</label>)}
        </fieldset>}
        <p className="scheduler-help">模式不是已批准事实。人工模式由用户在节点 Agent 原生确认中明确 Yes；报告发送无需确认，批准不会完成或推进节点。</p>
      </div>
      <div className="scheduler-status-setting" data-auto-close={String(value.auto_close)}>
        <span className="scheduler-setting-label">auto_close</span>
        <strong className="scheduler-state-mark">{value.auto_close ? '已开启' : '已关闭'}<small>{String(value.auto_close)}</small></strong>
        {!props.script && <label className="scheduler-setting-choice"><input type="checkbox" aria-label="auto_close" checked={value.auto_close} disabled={props.disabled} aria-describedby={`${id}-close-help`} onChange={event => props.onChange({ auto_close: event.target.checked })} />启用自动关闭</label>}
      </div>
    </div>}
    {props.script && <div className="scheduler-help"><p>脚本节点固定自动批准（auto_approved:true），成功校验后自动报告，无 Agent 或 Tab 可关闭（auto_close:false）。</p>
      {(value.auto_approved === false || value.auto_close) && <><p role="status">当前策略与脚本冲突；原值已保留，请显式修正后保存。</p>
        <button type="button" disabled={props.disabled} onClick={() => props.onChange({ auto_approved: true, auto_close: false })}>改为自动批准且不关闭会话</button>
      </>}
    </div>}
    <div className="scheduler-dock-setting">
        <fieldset className="scheduler-policy-options" aria-label="Dock 类型" disabled={props.disabled}>
          <label className="scheduler-setting-choice"><input type="radio" name={`${id}-dock-type`} checked={typeof value.dock === 'string'} onChange={() => props.onChange({ dock: '' })} />固定 Dock</label>
          <label className="scheduler-setting-choice"><input type="radio" name={`${id}-dock-type`} checked={typeof value.dock !== 'string' && value.dock.input_id === undefined} onChange={() => props.onChange({ dock: { type: 'dynamic' } })} />手动动态 Dock</label>
          <label className="scheduler-setting-choice"><input type="radio" name={`${id}-dock-type`} checked={typeof value.dock !== 'string' && value.dock.input_id !== undefined} onChange={() => props.onChange({ dock: { type: 'dynamic', input_id: '' } })} />输入驱动的动态 Dock</label>
        </fieldset>
        {typeof value.dock === 'string' ? <>
          <label htmlFor={`${id}-dock`}>Dock</label><input id={`${id}-dock`} value={value.dock} placeholder="namespace/name" aria-describedby={`${id}-dock-help`} disabled={props.disabled} onChange={event => props.onChange({ dock: event.target.value })} />
          <p id={`${id}-dock-help`} className="scheduler-help">填写稳定 ID，不是本机目录；保存 Map 无需先登记，启动 Run 时校验固定绑定。</p>
        </> : value.dock.input_id === undefined ? <p>dynamic · 不保存预设；每次执行必须显式指定已登记的 Dock。</p> : <>
          <label htmlFor={`${id}-dock-input`}>节点输入 ID</label><input id={`${id}-dock-input`} value={value.dock.input_id} aria-describedby={`${id}-dock-input-help`} disabled={props.disabled} onChange={event => props.onChange({ dock: { type: 'dynamic', input_id: event.target.value } })} />
          <p id={`${id}-dock-input-help`} className="scheduler-help">填写本节点 inputs 中的输入名，不是变量 ID。派发时读取该输入文件中的 dock_id，不接受手动指定。</p>
        </>}
    </div>
    <div className="scheduler-setting-help">
      <p id={`${id}-close-help`}>关闭 Tab 会终止 Tab 内终端及相关进程。</p>
    </div>
  </section>
}
