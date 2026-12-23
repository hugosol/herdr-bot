import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { expect, it, vi } from 'vitest'
import { NativeMapApproval } from '../../src/agents/NativeMapApproval'
import { OperationConfirmation } from '../../src/agents/OperationConfirmation'
import type { ConsoleDelegation } from '../../src/controllers/agentController'

const common = {
  botId: 'review', botName: '方案评审', userInput: '对照文档核实方案。',
  dockId: 'work', cwd: 'C:\\work', dockSource: 'chief' as const,
  materials: [{ id: 'source', dockId: 'docs', path: 'input/brief.md' }],
  files: [{ id: 'source', dockId: 'docs', path: 'C:\\docs\\input\\brief.md' }],
  outputRule: [{ id: 'report' }],
}
const delegation: Extract<ConsoleDelegation, { kind: 'map' }> = {
  ...common, kind: 'map', mapName: '方案流程', mapFile: 'review.json', managerSource: 'default',
  managerTaskId: 'manager', managerTaskName: '评审管理者',
  inputs: [
    { id: 'source', mode: 'file', required: true },
    { id: 'evidence', mode: 'file', required: false, default: { path: 'audit/evidence.pdf' } },
    { id: 'attachment', mode: 'file', required: false },
    { id: 'language', mode: 'text', required: false, default: { text: '中文' } },
    { id: 'notes', mode: 'text', required: false, default: { text: '初始建议' } },
    { id: 'request', mode: 'text', required: true },
    { id: 'optional', mode: 'text', required: false },
  ],
  parameters: { notes: '' },
}

function mapApproval() {
  const user = userEvent.setup()
  const onApprove = vi.fn()
  const onReject = vi.fn()
  const form = { inputs: delegation.inputs.filter(input => input.mode === 'text'), parameters: delegation.parameters }
  render(<NativeMapApproval title="确认委派" message="原始操作内容" delegation={delegation} form={form}
    busy={false} error={null} onDismiss={vi.fn()} onDraft={vi.fn()} onApprove={onApprove} onReject={onReject} />)
  return { user, onApprove, onReject }
}

it('reviews all Map public inputs without turning defaults or missing inputs into overrides', async () => {
  const { user, onApprove } = mapApproval()
  expect(screen.getByText(common.botName, { selector: 'strong' })).toBeVisible()
  expect(screen.getByText(common.userInput)).toBeVisible()
  expect(screen.getByText('原始操作内容')).not.toBeVisible()
  expect(screen.getByText('评审管理者（默认）')).not.toBeVisible()
  const source = screen.getByRole('group', { name: '参数 source' })
  expect(within(source).getByText('Dock · docs')).toBeVisible()
  expect(within(source).getByText(common.files[0].path)).not.toBeVisible()
  await user.click(within(source).getByText('brief.md'))
  expect(within(source).getByText(common.files[0].path)).toBeVisible()
  const evidence = screen.getByRole('group', { name: '参数 evidence' })
  expect(within(evidence).getByText('Map 默认值')).toBeVisible()
  expect(within(evidence).getByText('Dock · work')).toBeVisible()
  expect(within(evidence).queryByRole('button')).toBeNull()
  expect(screen.getByRole('group', { name: '参数 attachment' })).toHaveTextContent('未提供')
  expect(screen.getByRole('group', { name: '参数 optional' })).toHaveTextContent('未提供')
  const language = screen.getByRole('group', { name: '参数 language' })
  expect(within(language).getByText('Map 默认值')).toBeVisible()
  expect(within(language).getByText('中文')).toBeVisible()
  expect(screen.getByRole('group', { name: '参数 notes' })).toHaveTextContent('空文本')
  expect(screen.queryByText('初始建议')).toBeNull()
  expect(screen.getByText(/管理者可稍后补交/)).toBeVisible()
  expect(screen.getByRole('textbox', { name: '文本输入 request' })).toBeEnabled()
  await user.click(screen.getByRole('button', { name: '批准本次操作' }))
  expect(onApprove).toHaveBeenCalledWith({ notes: '' })
})

it('restores omitted and explicit empty values independently without losing the current draft', async () => {
  const { user, onApprove } = mapApproval()
  await user.click(screen.getByRole('button', { name: '编辑 language' }))
  expect(screen.getByRole('textbox', { name: '文本输入 language' })).toHaveValue('中文')
  await user.click(screen.getByRole('button', { name: '提供空文本 language' }))
  await user.click(screen.getByRole('button', { name: '编辑 notes' }))
  await user.click(screen.getByRole('button', { name: '使用默认值 notes' }))
  expect(screen.getByRole('textbox', { name: '文本输入 notes' })).toHaveValue('初始建议')
  expect(screen.getByText('已修改 2 项')).toBeVisible()
  await user.click(screen.getByRole('button', { name: '恢复原值 language' }))
  expect(screen.getByText('中文')).toBeVisible()
  await user.click(screen.getByRole('button', { name: '恢复原值 notes' }))
  expect(screen.getByText('空文本')).toBeVisible()
  expect(screen.queryByText(/已修改/)).toBeNull()
  await user.type(screen.getByRole('textbox', { name: '文本输入 request' }), '新内容')
  await user.click(screen.getByRole('button', { name: '恢复原值 request' }))
  await user.type(screen.getByRole('textbox', { name: '文本输入 request' }), ' 测试{Enter}保留空格 ')
  await user.click(screen.getByRole('button', { name: '拒绝本次操作' }))
  expect(screen.getByRole('textbox', { name: '文本输入 request' })).toBeDisabled()
  await user.click(screen.getByRole('button', { name: '返回' }))
  expect(screen.getByText('已修改 1 项')).toBeVisible()
  await user.click(screen.getByRole('button', { name: '批准本次操作' }))
  expect(onApprove).toHaveBeenCalledWith({ notes: '', request: ' 测试\n保留空格 ' })
})

it('keeps Task delegation read-only with the exact target and a direct rejection', async () => {
  const user = userEvent.setup()
  const onReject = vi.fn()
  render(<OperationConfirmation title="确认委派" message="原始操作内容" expiresAt={null} busy={false} error={null}
    delegation={{ ...common, kind: 'task', taskId: 'worker', taskName: '文档审阅' }}
    onApprove={vi.fn()} onDismiss={vi.fn()} onReject={onReject} />)
  expect(screen.getByText('Task', { selector: 'span' })).toBeVisible()
  expect(screen.getByText('brief.md')).toBeVisible()
  expect(screen.queryByRole('textbox')).toBeNull()
  await user.click(screen.getByText('执行信息'))
  expect(screen.getByText('文档审阅')).toBeVisible()
  expect(screen.getByText('report')).toBeVisible()
  await user.click(screen.getByRole('button', { name: '拒绝本次操作' }))
  expect(onReject).toHaveBeenCalledOnce()
})
