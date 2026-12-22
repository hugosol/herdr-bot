import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it, vi } from 'vitest'
import { LaunchPicker, rememberLaunch } from '../../src/agents/LaunchPicker'
import type { Task } from '../../src/controllers/taskController'

const task: Task = {
  id: 'review', name: '审查', harness: 'omp', taskType: 'normal', model: 'default', thinking: 'default', skill: null, prompt: '',
}
const tasks: Task[] = [
  task,
  { ...task, id: 'test', name: '测试', harness: 'pi', group: 'Dev' },
  { ...task, id: 'plan', name: '规划', group: 'Analysis' },
  { ...task, id: 'fix', name: '修复', group: 'Dev' },
]
const zones = ['team/one', 'team/two', 'three', 'four'].map(id => ({ id, path: `C:\\private\\${id}` }))
const enabled = { disabled: false, prefilled: false }

function choices(group: string) {
  return within(screen.getByRole('group', { name: group })).getAllByRole('option')
}

afterEach(() => {
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
  localStorage.clear()
})

it('发起记录按 Task 和 zone 分别去重、限三项并过滤不可选项，不移动原分组或改变默认选择', async () => {
  const user = userEvent.setup()
  rememberLaunch('review', 'team/one')
  rememberLaunch('plan', 'team/two')
  rememberLaunch('test', 'three')
  rememberLaunch('fix', 'four')
  rememberLaunch('test', 'team/two')
  rememberLaunch('removed', 'team/two')
  const change = vi.fn()
  render(<>
    <LaunchPicker {...enabled} kind="task" items={tasks} value="review" onChange={change} />
    <LaunchPicker {...enabled} kind="zone" items={zones} value="team/one" onChange={change} />
  </>)
  await user.click(screen.getByRole('combobox', { name: 'Task' }))
  expect(screen.getAllByRole('group').map(group => group.getAttribute('aria-label'))).toEqual(['最近使用', 'Analysis', 'Dev', '未分组'])
  expect(choices('最近使用')).toEqual([expect.objectContaining({ textContent: '测试pi' }), expect.objectContaining({ textContent: '修复omp' })])
  expect(choices('Dev').map(entry => entry.dataset.value)).toEqual(['test', 'fix'])
  expect(choices('未分组')[0]).toHaveAttribute('aria-selected', 'true')
  await user.click(screen.getByRole('combobox', { name: 'zone' }))
  expect(screen.getAllByRole('listbox')).toHaveLength(1)
  expect(choices('最近使用').map(option => option.textContent)).toEqual(['team/two', 'four', 'three'])
  expect(choices('全部 zone').map(option => option.textContent)).toEqual(zones.map(zone => zone.id))
  expect(change).not.toHaveBeenCalled()
  await user.click(choices('最近使用')[0])
  expect(change).toHaveBeenCalledWith('team/two')
})

it('键盘浏览不改选项；Escape 取消，Enter 确认，不误提交发起表单', async () => {
  const user = userEvent.setup()
  const change = vi.fn()
  const submit = vi.fn(event => event.preventDefault())
  render(<form onSubmit={submit}><LaunchPicker {...enabled} kind="task" items={tasks} value="plan" onChange={change} /></form>)
  const trigger = screen.getByRole('combobox', { name: 'Task' })
  await user.tab()
  await user.keyboard('{Enter}{ArrowDown}')
  expect(trigger).toHaveAttribute('aria-activedescendant', choices('Dev')[0].id)
  expect(choices('Analysis')[0]).toHaveAttribute('aria-selected', 'true')
  await user.keyboard('{Escape}')
  expect(screen.queryByRole('listbox')).not.toBeInTheDocument()
  expect(trigger).toHaveFocus()
  expect(change).not.toHaveBeenCalled()
  await user.keyboard('{ArrowDown}{ArrowDown}{ArrowDown}{ArrowUp}{Enter}')
  expect(change).toHaveBeenCalledExactlyOnceWith('test')
  expect(trigger).toHaveValue('plan')
  expect(submit).not.toHaveBeenCalled()
})

it('载入和空列表不允许误选；保留失效的入口 zone ID，允许手动清除', async () => {
  const user = userEvent.setup()
  const change = vi.fn()
  const field = <LaunchPicker {...enabled} kind="zone" items={null} value="removed/zone" prefilled onChange={change} />
  const { rerender } = render(field)
  const trigger = screen.getByRole('combobox', { name: 'zone' })
  expect(trigger).toBeDisabled()
  expect(trigger).toHaveAttribute('data-prefilled', 'true')
  rerender(<LaunchPicker {...enabled} kind="zone" items={zones} value="removed/zone" prefilled onChange={change} />)
  expect(trigger).toHaveTextContent('removed/zone')
  expect(trigger).toHaveAttribute('aria-invalid', 'true')
  await user.click(trigger)
  await user.click(screen.getByRole('option', { name: '清除选择' }))
  expect(change).toHaveBeenCalledExactlyOnceWith('')
  rerender(<LaunchPicker {...enabled} kind="zone" items={[]} value="" onChange={change} />)
  expect(trigger).toBeDisabled()
  expect(trigger).toHaveTextContent('尚未登记 zone')
})

it('禁用浏览器存储时仍能正常选择并发起', async () => {
  const user = userEvent.setup()
  const blocked = () => { throw new DOMException('Storage denied', 'SecurityError') }
  vi.spyOn(Storage.prototype, 'getItem').mockImplementation(blocked)
  vi.spyOn(Storage.prototype, 'setItem').mockImplementation(blocked)
  rememberLaunch('review', 'team/two')
  const change = vi.fn()
  render(<LaunchPicker {...enabled} kind="zone" items={zones} value="" onChange={change} />)
  await user.click(screen.getByRole('combobox', { name: 'zone' }))
  expect(screen.queryByRole('group', { name: '最近使用' })).not.toBeInTheDocument()
  await user.click(choices('全部 zone')[0])
  expect(change).toHaveBeenCalledWith('team/one')
})

it('手机面板的取消只收起选择器，保留当前选择', async () => {
  vi.stubGlobal('matchMedia', () => ({ matches: true, addEventListener: vi.fn(), removeEventListener: vi.fn() }))
  const user = userEvent.setup()
  const change = vi.fn()
  render(<LaunchPicker {...enabled} kind="task" items={tasks} value="review" onChange={change} />)
  const trigger = screen.getByRole('combobox', { name: 'Task' })
  await user.click(trigger)
  const panel = within(screen.getByRole('dialog', { name: '选择 Task' }))
  await user.keyboard('{ArrowUp}')
  await user.click(panel.getByRole('button', { name: '取消' }))
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  expect(trigger).toHaveValue('review')
  expect(change).not.toHaveBeenCalled()
})
