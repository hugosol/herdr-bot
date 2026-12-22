import { startLabel, type AgentLaunch } from '../controllers/agentController'
import { harnessLabels } from '../controllers/suiteController'

type LaunchStagesProps = {
  launch: AgentLaunch | null
  harness?: keyof typeof harnessLabels
  sendInitialMessage?: boolean
  interrupted?: boolean
}

export function isAdmitted(launch: AgentLaunch) {
  return launch.progress?.admitted ?? Boolean(launch.agentId)
}

export function LaunchStages({ launch, harness, sendInitialMessage = true, interrupted }: LaunchStagesProps) {
  const detailed = harness !== undefined
  const progress = launch?.progress
  const failed = launch?.stage === 'failed'
  const pending = !interrupted && !failed && launch?.stage !== 'succeeded'
  const prepared = launch !== null && launch.failure?.stage !== 'workspace'
  const started = launch?.harnessStartOutcome === 'started'
  const admitted = launch && isAdmitted(launch)
  const start = !launch ? '待启动' : pending && !started ? '正在启动'
    : startLabel(interrupted && !started ? undefined : launch.harnessStartOutcome)
  const admission = admitted ? 'Agent 已接入' : launch?.admissionTimedOut ? 'Agent 接入超时'
    : pending ? progress?.registered ? '已登记，等待确认' : '等待接入'
    : !interrupted && launch?.harnessStartOutcome === 'not_started' ? '未接入' : 'Agent 接入未确认'
  const showInput = progress?.inputRequired ?? (sendInitialMessage && !(launch?.stage === 'succeeded' && !launch.inputSubmitted))
  const input = launch?.inputSubmitted ? '初始指示已提交'
    : launch?.inputOutcome === 'unknown' ? '初始指示投递结果未确认'
    : launch?.inputOutcome === 'rejected' ? '初始指示被拒绝'
    : launch?.inputOutcome === 'not-submitted' ? '初始指示未提交'
    : pending ? launch?.stage === 'submitting' ? '正在提交初始指示' : '待提交'
    : launch?.stage === 'succeeded' ? '无需发送初始指示' : '初始指示尚无提交确认'
  return <>
    {detailed && <div data-kind={prepared ? 'success' : failed ? 'error' : undefined}>
      <dt>准备启动环境</dt><dd>{prepared ? '已完成' : failed ? '准备失败' : '正在准备'}</dd>
    </div>}
    <div data-kind={started ? 'success' : failed ? 'error' : undefined}>
      <dt>{detailed ? '启动终端' : '启动'}</dt>
      <dd>{start}</dd>
    </div>
    {detailed && <div data-kind={progress?.nativeIdentity ? 'success' : undefined}>
      <dt>初始化 Harness</dt>
      <dd>{progress?.nativeIdentity ? '已完成' : !pending ? '未确认'
        : started ? `正在等待 ${harnessLabels[harness]} 初始化` : '待初始化'}</dd>
    </div>}
    {detailed && <div data-kind={progress?.nativeIdentity ? 'success' : undefined}>
      <dt>原生会话身份</dt><dd>{progress?.nativeIdentity ? '已确认' : pending ? '等待确认' : '未确认'}</dd>
    </div>}
    <div data-kind={admitted ? 'success' : launch?.admissionTimedOut ? 'error' : undefined}>
      <dt>{detailed ? 'Agent 接入' : '接入'}</dt><dd>{admission}</dd>
    </div>
    {detailed && <div data-kind={progress?.inputReady ? 'success' : launch?.failure?.stage === 'start' && admitted ? 'error' : undefined}>
      <dt>输入就绪</dt><dd>{progress?.inputReady ? '已就绪' : pending ? '等待就绪' : '未确认'}</dd>
    </div>}
    {(!detailed || showInput) && <div data-kind={launch?.inputSubmitted ? 'success' : launch?.failure?.stage === 'submit' ? 'error' : undefined}>
      <dt>{detailed ? '提交初始指示' : '初始指示'}</dt><dd>{input}</dd>
    </div>}
    {launch?.inputSubmitted && <div><dt>提交回执</dt><dd>已发起原生调用，处理结果请查看终端。</dd></div>}
  </>
}
