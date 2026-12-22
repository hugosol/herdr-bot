import { startLabel, type AgentLaunch } from '../controllers/agentController'

export function LaunchStages({ launch }: { launch: AgentLaunch }) {
  const admission = launch.agentId ? 'Agent 已接入' : launch.harnessStartOutcome === 'not_started' ? '未接入'
    : launch.admissionTimedOut ? 'Agent 接入超时' : 'Agent 接入未确认'
  const input = launch.inputSubmitted ? '初始指示已提交'
    : launch.inputOutcome === 'unknown' ? '初始指示投递结果未确认'
    : launch.inputOutcome === 'rejected' ? '初始指示被拒绝'
    : launch.inputOutcome === 'not-submitted' ? '初始指示未提交'
    : launch.stage === 'succeeded' ? '无需发送初始指示' : '初始指示尚无提交确认'
  return <>
    <div><dt>启动</dt><dd>{startLabel(launch.harnessStartOutcome)}</dd></div>
    <div><dt>接入</dt><dd>{admission}</dd></div>
    <div><dt>初始指示</dt><dd>{input}</dd></div>
    {launch.inputSubmitted && <div><dt>提交回执</dt><dd>已发起原生调用，处理结果请查看终端。</dd></div>}
  </>
}
