import { startLabel, type ChatCreation } from '../controllers/chatController'

export function LaunchStages({ creation }: { creation: ChatCreation }) {
  const admission = creation.chatId ? 'Chat 已接入' : creation.agentStartOutcome === 'not_started' ? '未接入'
    : creation.admissionTimedOut ? 'Chat 接入超时' : 'Chat 接入未确认'
  const input = creation.inputSubmitted ? '初始指示已提交'
    : creation.inputOutcome === 'unknown' ? '初始指示投递结果未确认'
    : creation.inputOutcome === 'rejected' ? '初始指示被拒绝'
    : creation.inputOutcome === 'not-submitted' ? '初始指示未提交'
    : creation.stage === 'succeeded' ? '无需发送初始指示' : '初始指示尚无提交确认'
  return <>
    <div><dt>启动</dt><dd>{startLabel(creation.agentStartOutcome)}</dd></div>
    <div><dt>接入</dt><dd>{admission}</dd></div>
    <div><dt>初始指示</dt><dd>{input}</dd></div>
    {creation.inputSubmitted && <div><dt>提交回执</dt><dd>已发起原生调用，处理结果请查看终端。</dd></div>}
  </>
}
