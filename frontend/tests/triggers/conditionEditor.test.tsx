import { useState } from 'react'
import { fireEvent, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it } from 'vitest'
import { ConditionEditor } from '../../src/triggers/ConditionEditor'
import type { TriggerCondition } from '../../src/triggers/triggerModel'

function edit(initial: TriggerCondition) {
  let condition = initial
  function Form() {
    const [value, setValue] = useState(initial)
    return <form aria-label="编辑规则">
      <ConditionEditor value={value} onChange={next => { condition = next; setValue(next) }} />
    </form>
  }
  render(<Form />)
  return { user: userEvent.setup(), current: () => condition, form: screen.getByRole('form', { name: '编辑规则' }) }
}

describe('Trigger 定时触发', () => {
  it('保留手动规则的原文与时区，只有能准确还原时才显示自然语言', async () => {
    const expression = '  */7\t* * * *  '
    const { user, current, form } = edit({ type: 'cron', expression, time_zone: 'Asia/Kathmandu' })
    const cron = screen.getByLabelText('Cron 表达式')
    expect(cron).toHaveValue(expression)
    expect(screen.getByLabelText('IANA 时区')).toHaveValue('Asia/Kathmandu')
    fireEvent.change(screen.getByLabelText('IANA 时区'), { target: { value: 'UTC' } })
    expect(current()).toEqual({ type: 'cron', expression, time_zone: 'UTC' })
    expect(form).toBeValid()
    fireEvent.change(cron, { target: { value: '60 9 * * *' } })
    expect(form).toBeInvalid()
    fireEvent.change(cron, { target: { value: '05 09 * * MON-FRI' } })
    expect(screen.getByText('每周一至周五 09:05')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: '返回可视化编辑' }))
    expect(screen.getByLabelText('周五')).toBeChecked()
    expect(current()).toMatchObject({ expression: '05 09 * * MON-FRI' })
    await user.click(screen.getByLabelText('周三'))
    expect(current()).toMatchObject({ expression: '5 9 * * 1,2,4,5' })
  })

  it('多时段共用分钟，星期日为 0 时不会重复加入 7', async () => {
    const { user, current } = edit({ type: 'cron', expression: '15 18 * * 0', time_zone: 'UTC' })
    expect(screen.getByLabelText('周日')).toBeChecked()
    await user.click(screen.getByLabelText('周一'))
    expect(current()).toMatchObject({ expression: '15 18 * * 0-1' })
    await user.selectOptions(screen.getByLabelText('触发频率'), 'daily')
    await user.click(screen.getByLabelText('09 时'))
    await user.selectOptions(screen.getByLabelText('分钟'), '5')
    expect(current()).toMatchObject({ expression: '5 9,18 * * *' })
    expect(screen.getByText('每天 09:05、18:05')).toBeInTheDocument()
    await user.click(screen.getByLabelText('18 时'))
    expect(screen.getByLabelText('09 时')).toBeDisabled()
  })

  it('跨字段边界只提供均匀的间隔，手动表达式除外', async () => {
    const { user, current } = edit({ type: 'cron', expression: '20 * * * *', time_zone: 'UTC' })
    expect(screen.getByLabelText('分钟')).toHaveValue('20')
    const frequency = screen.getByLabelText('触发频率')
    await user.selectOptions(frequency, 'minuteInterval')
    const minutes = screen.getByLabelText('间隔分钟')
    expect(within(minutes).queryByRole('option', { name: '07' })).not.toBeInTheDocument()
    await user.selectOptions(minutes, '20')
    expect(current()).toMatchObject({ expression: '*/20 * * * *' })
    await user.selectOptions(frequency, 'hourInterval')
    const hours = screen.getByLabelText('间隔小时')
    expect(within(hours).queryByRole('option', { name: '05' })).not.toBeInTheDocument()
    await user.selectOptions(hours, '8')
    expect(current()).toMatchObject({ expression: '0 */8 * * *' })
    await user.click(screen.getByRole('button', { name: '手动编辑' }))
    expect(screen.getByLabelText('Cron 表达式')).toHaveValue('0 */8 * * *')
  })

  it('每年可选择闰日，缩短月份时不生成无效日期', async () => {
    const { user, current, form } = edit({ type: 'cron', expression: '5 6 31 * *', time_zone: 'UTC' })
    await user.selectOptions(screen.getByLabelText('触发频率'), 'yearly')
    await user.selectOptions(screen.getByLabelText('几月'), '2')
    expect(current()).toMatchObject({ expression: '5 6 29 2 *' })
    const zone = screen.getByLabelText('IANA 时区')
    fireEvent.change(zone, { target: { value: '+08:00' } })
    expect(form).toBeInvalid()
    fireEvent.change(zone, { target: { value: 'Asia/Shanghai' } })
    expect(form).toBeValid()
  })
})

describe('Trigger 单次触发', () => {
  it('编辑日期和偏移不会换算墙上时间或截断秒的小数部分', () => {
    const { current, form } = edit({ type: 'once', at: '2001-10-03T23:59:07.123456-03:30' })
    expect(screen.getByText('已过期')).toBeInTheDocument()
    expect(screen.getByLabelText('触发时间')).toHaveValue('23:59:07')
    expect(screen.getByLabelText('UTC 偏移')).toHaveValue('-03:30')
    fireEvent.change(screen.getByLabelText('触发日期'), { target: { value: '2099-10-04' } })
    expect(current()).toEqual({ type: 'once', at: '2099-10-04T23:59:07.123456-03:30' })
    expect(screen.queryByText('已过期')).not.toBeInTheDocument()
    const offset = screen.getByLabelText('UTC 偏移')
    fireEvent.change(offset, { target: { value: '+24:00' } })
    expect(form).toBeInvalid()
    fireEvent.change(offset, { target: { value: 'Z' } })
    expect(form).toBeValid()
    expect(current()).toEqual({ type: 'once', at: '2099-10-04T23:59:07.123456Z' })
    fireEvent.change(screen.getByLabelText('触发时间'), { target: { value: '09:30' } })
    expect(current()).toEqual({ type: 'once', at: '2099-10-04T09:30:00Z' })
  })
})
