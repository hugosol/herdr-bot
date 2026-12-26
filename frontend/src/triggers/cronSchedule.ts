type Time = { hour: number; minute: number }

export type CronSchedule =
  | { kind: 'minuteInterval'; every: number }
  | { kind: 'hourly'; minute: number }
  | { kind: 'hourInterval'; every: number }
  | { kind: 'daily'; hours: readonly number[]; minute: number }
  | ({ kind: 'weekly'; weekdays: readonly number[] } & Time)
  | ({ kind: 'monthly'; day: number } & Time)
  | ({ kind: 'yearly'; month: number; day: number } & Time)
  | { kind: 'raw'; expression: string }

const weekdayNames = ['MON', 'TUE', 'WED', 'THU', 'FRI', 'SAT', 'SUN']
const weekdayLabels = '日一二三四五六日'
const monthLengths = [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]

function numberField(field: string): number {
  return /^\d{1,2}$/.test(field) ? Number(field) : NaN
}

function weekday(field: string): number {
  const index = weekdayNames.indexOf(field)
  return index === -1 ? numberField(field) : index + 1
}

function parseWeekdays(field: string): number[] {
  if (!field.includes('-')) return field.split(',').map(weekday)
  const bounds = field.split('-')
  if (bounds.length !== 2) return []
  const first = weekday(bounds[0])
  const last = weekday(bounds[1])
  if (!(first < last && last <= 7)) return []
  return Array.from({ length: last - first + 1 }, (_, i) => first + i)
}

function inRange(value: number, min: number, max: number): boolean {
  return Number.isInteger(value) && value >= min && value <= max
}

// Cron steps restart at each field boundary. Only exact divisors give a uniform interval.
function valid(schedule: CronSchedule): boolean {
  if ('minute' in schedule && !inRange(schedule.minute, 0, 59)) return false
  if ('hour' in schedule && !inRange(schedule.hour, 0, 23)) return false
  switch (schedule.kind) {
    case 'minuteInterval': return inRange(schedule.every, 1, 59) && 60 % schedule.every === 0
    case 'hourInterval': return inRange(schedule.every, 1, 23) && 24 % schedule.every === 0
    case 'daily': {
      const { hours } = schedule
      return hours.length > 0 && hours.every(hour => inRange(hour, 0, 23)) && new Set(hours).size === hours.length
    }
    case 'weekly': {
      const { weekdays } = schedule
      return weekdays.length > 0 && weekdays.every(day => inRange(day, 0, 7))
        && new Set(weekdays.map(day => day % 7)).size === weekdays.length
    }
    case 'monthly': return inRange(schedule.day, 1, 31)
    case 'yearly': return inRange(schedule.month, 1, 12) && inRange(schedule.day, 1, monthLengths[schedule.month - 1])
    case 'hourly':
    case 'raw': return true
  }
}

function parseFields(fields: string[]): CronSchedule | undefined {
  if (fields.length !== 5) return
  const [minutes, hours, day, month, weekdays] = fields
  const minute = numberField(minutes)
  if (day === '*' && month === '*') {
    if (weekdays !== '*') return { kind: 'weekly', weekdays: parseWeekdays(weekdays), hour: numberField(hours), minute }
    if (hours === '*') {
      if (minutes === '*') return { kind: 'minuteInterval', every: 1 }
      if (minutes.startsWith('*/')) return { kind: 'minuteInterval', every: numberField(minutes.slice(2)) }
      return { kind: 'hourly', minute }
    }
    if (minute === 0 && hours.startsWith('*/')) return { kind: 'hourInterval', every: numberField(hours.slice(2)) }
    return { kind: 'daily', hours: hours.split(',').map(numberField), minute }
  }
  // A restricted day of month together with a weekday is not a simple weekly rule.
  if (weekdays !== '*') return
  const date = { day: numberField(day), hour: numberField(hours), minute }
  return month === '*' ? { kind: 'monthly', ...date } : { kind: 'yearly', month: numberField(month), ...date }
}

export function parseCron(expression: string): CronSchedule {
  const schedule = parseFields(expression.trim().split(/\s+/))
  return schedule && valid(schedule) ? schedule : { kind: 'raw', expression }
}

function consecutive(days: readonly number[]): boolean {
  return days.length > 1 && days.every((day, i) => day === days[0] + i)
}

/** Generate canonical five-field Cron, or preserve unsupported input byte for byte. */
export function formatCron(schedule: CronSchedule): string {
  if (!valid(schedule)) throw new RangeError('无效的 Cron 定时规则')
  switch (schedule.kind) {
    case 'raw': return schedule.expression
    case 'minuteInterval': return schedule.every === 1 ? '* * * * *' : `*/${schedule.every} * * * *`
    case 'hourly': return `${schedule.minute} * * * *`
    case 'hourInterval': return `0 */${schedule.every} * * *`
    case 'daily': return `${schedule.minute} ${schedule.hours.join(',')} * * *`
    case 'weekly': {
      const days = schedule.weekdays
      const field = consecutive(days) ? `${days[0]}-${days[days.length - 1]}` : days.join(',')
      return `${schedule.minute} ${schedule.hour} * * ${field}`
    }
    case 'monthly': return `${schedule.minute} ${schedule.hour} ${schedule.day} * *`
    case 'yearly': return `${schedule.minute} ${schedule.hour} ${schedule.day} ${schedule.month} *`
  }
}

function time(hour: number, minute: number): string {
  return `${String(hour).padStart(2, '0')}:${String(minute).padStart(2, '0')}`
}

export function describeCron(schedule: CronSchedule): string {
  switch (schedule.kind) {
    case 'raw': return schedule.expression
    case 'minuteInterval': return schedule.every === 1 ? '每分钟' : `每 ${schedule.every} 分钟`
    case 'hourly': return schedule.minute === 0 ? '每小时整点' : `每小时第 ${schedule.minute} 分钟`
    case 'hourInterval': return schedule.every === 1 ? '每小时整点' : `每 ${schedule.every} 小时整点`
    case 'daily': return `每天 ${schedule.hours.map(hour => time(hour, schedule.minute)).join('、')}`
    case 'weekly': {
      const days = schedule.weekdays
      const label = consecutive(days)
        ? `${weekdayLabels[days[0]]}至周${weekdayLabels[days[days.length - 1]]}`
        : days.map(day => weekdayLabels[day]).join('、')
      return `每周${label} ${time(schedule.hour, schedule.minute)}`
    }
    case 'monthly': return `每月 ${schedule.day} 日 ${time(schedule.hour, schedule.minute)}`
    case 'yearly': return `每年 ${schedule.month} 月 ${schedule.day} 日 ${time(schedule.hour, schedule.minute)}`
  }
}
