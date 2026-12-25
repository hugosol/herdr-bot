import { describe, expect, it } from 'vitest'
import { describeCron, formatCron, parseCron, type CronSchedule } from '../../src/triggers/cronSchedule'

describe('Cron 定时规则', () => {
  it.each([
    ['* * * * *', '每分钟'],
    ['*/15 * * * *', '每 15 分钟'],
    ['0 * * * *', '每小时整点'],
    ['30 * * * *', '每小时第 30 分钟'],
    ['0 */2 * * *', '每 2 小时整点'],
    ['30 9 * * *', '每天 09:30'],
    ['0 9,18 * * *', '每天 09:00、18:00'],
    ['5 0,12,23 * * *', '每天 00:05、12:05、23:05'],
    ['0 17 * * 5', '每周五 17:00'],
    ['0 9 * * 1,3,5', '每周一、三、五 09:00'],
    ['0 9 * * 1-5', '每周一至周五 09:00'],
    ['0 2 * * 0', '每周日 02:00'],
    ['0 2 * * 7', '每周日 02:00'],
    ['59 23 * * 6-7', '每周六至周日 23:59'],
    ['0 9 1 * *', '每月 1 日 09:00'],
    ['0 9 1 1 *', '每年 1 月 1 日 09:00'],
    ['0 0 29 2 *', '每年 2 月 29 日 00:00'],
  ])('描述并重新生成 %s', (expression, description) => {
    const schedule = parseCron(expression)
    expect(describeCron(schedule)).toBe(description)
    expect(formatCron(schedule)).toBe(expression)
  })

  it.each([
    ['15 6 * * MON', '每周一 06:15', '15 6 * * 1'],
    ['15 6 * * TUE,THU,SAT', '每周二、四、六 06:15', '15 6 * * 2,4,6'],
    ['15 6 * * WED-FRI', '每周三至周五 06:15', '15 6 * * 3-5'],
    ['15 6 * * SUN', '每周日 06:15', '15 6 * * 7'],
    ['  05\t09  * * * ', '每天 09:05', '5 9 * * *'],
    ['*/1 * * * *', '每分钟', '* * * * *'],
  ])('规范化 %s 而不改变时间或星期', (expression, description, canonical) => {
    const schedule = parseCron(expression)
    expect(describeCron(schedule)).toBe(description)
    expect(formatCron(schedule)).toBe(canonical)
    expect(parseCron(canonical)).toEqual(schedule)
  })

  it('从选择的星期、小时和分钟生成表达式，支持修改解析结果', () => {
    const weekly: CronSchedule = { kind: 'weekly', weekdays: [1, 2, 3, 4, 5], hour: 9, minute: 30 }
    expect(formatCron(weekly)).toBe('30 9 * * 1-5')
    expect(parseCron('30 9 * * 1-5')).toEqual(weekly)
    expect(formatCron({ ...weekly, weekdays: [1, 3, 5], hour: 14 })).toBe('30 14 * * 1,3,5')
    expect(formatCron({ kind: 'daily', hours: [8, 16], minute: 5 })).toBe('5 8,16 * * *')
    expect(formatCron({ kind: 'minuteInterval', every: 20 })).toBe('*/20 * * * *')
  })

  it.each([
    '', '@daily', '0 9 * *', '0 0 9 * * *', '0 0 9 * * * 2026',
    '  */7  * * * *\t', '0 */5 * * *', '*/0 * * * *', '0 */0 * * *', '*/60 * * * *', '0 */24 * * *',
    '*/15 9 * * *', '30 */2 * * *', '0,30 9,18 * * *', '0 9-18 * * *', '0 9 1 * 1', '0 9 * 1 *',
    '0 9 * * 1-5/2', '0 9 * * 1,3-5', '0 9 * * MON#2', '0 9 L * *', '0 9 * * UNKNOWN',
    '60 9 * * *', '0 24 * * *', '0 9 0 * *', '0 9 32 * *', '0 9 1 13 *', '0 9 31 4 *', '0 9 30 2 *',
    '-1 9 * * *', '+5 9 * * *', '1e1 9 * * *', '0 9.5 * * *', '0 9, * * *', '0 9,24 * * *',
    '0 9 * * 8', '0 9 * * 5-1', '0 9 * * 1-8', '0 9 * * 0,7', '0 9 * * 1,,3', '0 9 * * 1-2-3',
  ])('不猜测复杂、无效或间隔不均匀的规则，完整保留 %s', expression => {
    const schedule = parseCron(expression)
    expect(schedule).toEqual({ kind: 'raw', expression })
    expect(describeCron(schedule)).toBe(expression)
    expect(formatCron(schedule)).toBe(expression)
  })

  it('不从无法准确表示的编辑值生成误导性的 Cron', () => {
    expect(() => formatCron({ kind: 'minuteInterval', every: 7 })).toThrow(RangeError)
    expect(() => formatCron({ kind: 'hourInterval', every: 1.5 })).toThrow(RangeError)
    expect(() => formatCron({ kind: 'daily', hours: [], minute: 0 })).toThrow(RangeError)
    expect(() => formatCron({ kind: 'weekly', weekdays: [8], hour: 9, minute: 30 })).toThrow(RangeError)
    expect(() => formatCron({ kind: 'yearly', month: 2, day: 31, hour: 9, minute: 0 })).toThrow(RangeError)
  })
})
