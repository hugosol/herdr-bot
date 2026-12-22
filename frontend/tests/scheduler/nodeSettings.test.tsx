import { useState } from 'react'
import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import { NodeSettings, type NodeSettingsValue } from '../../src/scheduler/maps/NodeSettings'

function Editor() {
  const [value, setValue] = useState<NodeSettingsValue>({ dock: 'team/preset', auto_approved: false, auto_close: true })
  return <><NodeSettings value={value} disabled={false} onChange={patch => setValue(current => ({ ...current, ...patch }))} /><output aria-label="settings payload">{JSON.stringify(value)}</output></>
}

describe('node dock editor', () => {
  it('switches to a preset-free dynamic declaration and never restores a discarded fixed ID', () => {
    render(<Editor />)
    expect(screen.getByRole('radio', { name: '固定 Dock' })).toBeChecked()
    expect(screen.getByRole('textbox', { name: 'Dock' })).toHaveValue('team/preset')
    fireEvent.click(screen.getByRole('radio', { name: '手动动态 Dock' }))
    expect(screen.queryByRole('textbox', { name: 'Dock' })).not.toBeInTheDocument()
    expect(JSON.parse(screen.getByLabelText('settings payload').textContent!)).toEqual({ dock: { type: 'dynamic' }, auto_approved: false, auto_close: true })
    fireEvent.click(screen.getByRole('radio', { name: '固定 Dock' }))
    expect(screen.getByRole('textbox', { name: 'Dock' })).toHaveValue('')
    fireEvent.change(screen.getByRole('textbox', { name: 'Dock' }), { target: { value: 'other/location' } })
    expect(JSON.parse(screen.getByLabelText('settings payload').textContent!).dock).toBe('other/location')
  })

  it('writes only the explicitly selected input ID and removes it when switching to manual', () => {
    render(<Editor />)
    const inputDriven = screen.getByRole('radio', { name: '输入驱动的动态 Dock' })
    const manual = screen.getByRole('radio', { name: '手动动态 Dock' })
    fireEvent.click(inputDriven)
    const source = screen.getByRole('textbox', { name: '节点输入 ID' })
    expect(source).toHaveValue('')
    expect(manual).not.toBeChecked()
    fireEvent.change(source, { target: { value: 'registered-repo' } })
    expect(JSON.parse(screen.getByLabelText('settings payload').textContent!).dock).toEqual({ type: 'dynamic', input_id: 'registered-repo' })
    fireEvent.click(manual)
    expect(screen.queryByRole('textbox', { name: '节点输入 ID' })).not.toBeInTheDocument()
    expect(JSON.parse(screen.getByLabelText('settings payload').textContent!).dock).toEqual({ type: 'dynamic' })
  })

  it('preserves ordinary policies while enabling and disabling the end node', () => {
    render(<Editor />)
    fireEvent.click(screen.getByRole('checkbox', { name: 'end_node' }))
    expect(screen.queryByRole('checkbox', { name: 'auto_close' })).not.toBeInTheDocument()
    expect(screen.queryByRole('radio', { name: 'manual' })).not.toBeInTheDocument()
    expect(JSON.parse(screen.getByLabelText('settings payload').textContent!)).toEqual({ dock: 'team/preset', auto_approved: false, auto_close: true, end_node: true })
    fireEvent.click(screen.getByRole('checkbox', { name: 'end_node' }))
    expect(screen.getByRole('checkbox', { name: 'auto_close' })).toBeChecked()
    expect(screen.getByRole('radio', { name: 'manual' })).toBeChecked()
  })

  it('disables an ineligible end-node choice but allows explicitly removing an invalid saved flag', () => {
    const onChange = () => {}
    const value = { dock: '', auto_approved: true as const, auto_close: false }
    const view = render(<NodeSettings value={value} disabled={false} endNodeProblem="不允许脚本" onChange={onChange} />)
    expect(screen.getByRole('checkbox', { name: 'end_node' })).toBeDisabled()
    view.rerender(<NodeSettings value={{ ...value, end_node: true }} disabled={false} endNodeProblem="不允许脚本" onChange={onChange} />)
    expect(screen.getByRole('checkbox', { name: 'end_node' })).toBeEnabled()
  })

  it('renders dynamic declarations read-only without treating them as a directory', () => {
    render(<NodeSettings readOnly value={{ dock: { type: 'dynamic' }, auto_approved: true, auto_close: false }} />)
    expect(screen.getByText('dynamic · 每次执行时指定，尚未指定 Dock')).toBeVisible()
    expect(screen.queryByRole('radio')).not.toBeInTheDocument()
    expect(screen.queryByRole('textbox')).not.toBeInTheDocument()
  })
})
