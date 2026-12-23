import { afterEach, expect, it, vi } from 'vitest'
import { observeConsoleAgents, type ConsoleAgent, type ConsoleDelegation } from '../../src/controllers/agentController'
import { FakeSessionEventSource, resetFakeEventSources } from '../support/fakeSessionEventSource'

afterEach(() => {
  vi.unstubAllGlobals()
  resetFakeEventSources()
})

it('Console 接受旧审批和原始空文本，拒绝格式错误的公开输入与节点要求', () => {
  vi.stubGlobal('EventSource', FakeSessionEventSource)
  const agent: ConsoleAgent = { agentId: 'chief', runId: 'run', conversationId: 1, status: 'ready', name: 'chief', model: 'local', thinking: 'off' }
  const receive = vi.fn()
  const stop = observeConsoleAgents([agent], receive, vi.fn())
  try {
    const source = FakeSessionEventSource.instances[0]
    const legacy = { confirmationId: 'old', title: '确认 Bot 委派启动', message: 'Legacy request', expiresAt: null, replaySafe: true }
    const input = { id: 'brief', mode: 'text' as const, required: true }
    const delegation: ConsoleDelegation = {
      kind: 'map', botId: 'review', botName: 'Review', mapName: 'Check', mapFile: 'check.json',
      managerSource: 'default', managerTaskId: 'manager', managerTaskName: 'Reviewer',
      dockId: 'work', dockSource: 'chief', cwd: '/work', userInput: 'Inspect', outputRule: [{ id: 'proof' }],
      materials: [], files: [], parameters: { brief: '' }, inputs: [
        { ...input, default: { text: 'Use when omitted' } },
        { id: 'rules', mode: 'file', required: false, default: { path: 'rules.txt', dockId: 'docs' } },
      ],
    }
    const approval = { ...legacy, confirmationId: 'new', delegation, form: { inputs: [input], parameters: { brief: '' } } }
    const snapshot = { ...agent, working: false, messages: [], confirmations: [legacy, approval] }
    const workflow = (request: unknown) => ({ calls: [{ callId: 'call', mapTitle: 'Check', status: 'active', nodes: [{ nodeId: 'review', status: 'pending', request }] }] })
    source.emit('snapshot', { ...snapshot, confirmations: [{ ...approval, delegation: {
      ...delegation, inputs: [{ ...input, default: { text: false } }],
    } }] })
    source.emit('snapshot', { ...snapshot, workflow: workflow({ hidden: true }) })
    expect(receive).not.toHaveBeenCalled()
    const valid = { ...snapshot, workflow: workflow('Inspect the original.') }
    source.emit('snapshot', valid)
    expect(receive).toHaveBeenCalledWith(agent.runId, valid)
  } finally {
    stop()
  }
})
