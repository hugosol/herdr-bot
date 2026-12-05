import type { LaunchEffects } from '../controllers/workflowController'

export function WorkflowLaunchEffects({ effects }: { effects: LaunchEffects }) {
  const started = effects.agentStartOutcome === 'started' || (effects.agentStartOutcome === undefined && effects.agentStarted)
  const input = effects.inputOutcome === 'submitted' || effects.inputSubmitted ? '初始指示已提交'
    : effects.inputOutcome === 'unknown' ? '初始指示投递结果未确认'
    : effects.inputOutcome === 'rejected' || effects.inputAttempted === false ? '初始指示未提交'
    : '初始指示尚无提交确认'

  return <dl>
    <div><dt>启动</dt><dd>{started ? 'agent 已启动' : effects.agentStartOutcome === 'not_started' ? 'agent 未启动' : 'agent 启动未确认'}</dd></div>
    <div><dt>接入</dt><dd>{effects.chatId ? 'Chat 已接入' : 'Chat 接入未确认'}</dd></div>
    <div><dt>初始指示</dt><dd>{input}</dd></div>
    {(['workspaceId', 'tabId', 'paneId', 'agentName', 'sessionId', 'chatId', 'childRunId'] as const).map(key => {
      const value = effects[key]
      return value == null ? null : <div key={key}><dt>{key}</dt><dd>{value}</dd></div>
    })}
    {(['recordsInitialized', 'childRecordsInitialized', 'associationSaved', 'inputAttempted'] as const).map(key => (
      <div key={key}><dt>{key}</dt><dd>{String(effects[key] ?? '未知')}</dd></div>
    ))}
  </dl>
}
