import { useId, useMemo, useState } from 'react'
import { NierButton } from '../app/NierButton'
import { describeCron, formatCron, parseCron, type CronSchedule } from './cronSchedule'
import { Segments } from './Segments'
import { OnceTime } from './TriggerCatalog'
import type { TriggerCondition } from './triggerModel'
import './conditionEditor.css'

type Schedule = Exclude<CronSchedule, { kind: 'raw' }>
type Cron = Extract<TriggerCondition, { type: 'cron' }>
const frequencies = {
  minuteInterval: '每隔 N 分钟', hourly: '每小时', hourInterval: '每隔 N 小时',
  daily: '每天', weekly: '每周', monthly: '每月', yearly: '每年',
} satisfies Record<Schedule['kind'], string>
const hours = Array.from({ length: 24 }, (_, i) => i)
const minutes = Array.from({ length: 60 }, (_, i) => i)
const hourIntervals = hours.filter(n => n > 0 && 24 % n === 0)
const minuteIntervals = minutes.filter(n => n > 0 && 60 % n === 0)
const days = Array.from({ length: 31 }, (_, i) => i + 1)
const months = days.slice(0, 12)
// A yearly rule can select February 29 even when the next year is not a leap year.
const monthDays = months.map(month => days.slice(0, new Date(Date.UTC(2000, month, 0)).getUTCDate()))
const weekdays = ['周一', '周二', '周三', '周四', '周五', '周六', '周日']
const daily: Schedule = { kind: 'daily', hours: [9], minute: 0 }

function changeFrequency(kind: Schedule['kind'], current: Schedule): Schedule {
  const hour = 'hour' in current ? current.hour : current.kind === 'daily' ? current.hours[0] : 9
  const minute = 'minute' in current ? current.minute : 0
  const day = 'day' in current ? current.day : 1
  switch (kind) {
    case 'minuteInterval': return { kind, every: 15 }
    case 'hourInterval': return { kind, every: 2 }
    case 'hourly': return { kind, minute }
    case 'daily': return { kind, hours: [hour], minute }
    case 'weekly': return { kind, weekdays: [1], hour, minute }
    case 'monthly': return { kind, day, hour, minute }
    case 'yearly': return { kind, month: 1, day, hour, minute }
  }
}

function NumberSelect({ label, value, options, onChange }: {
  label: string; value: number; options: readonly number[]; onChange: (n: number) => void
}) {
  return <label className="trigger-editor-field trigger-cron-number">{label}
    <select className="dock-form__input dock-form__select" value={value} onChange={event => onChange(Number(event.target.value))}>
      {options.map(n => <option key={n} value={n}>{String(n).padStart(2, '0')}</option>)}
    </select>
  </label>
}

function ScheduleFields({ schedule, onChange }: { schedule: Schedule; onChange: (value: Schedule) => void }) {
  return <>
    <label className="trigger-editor-field trigger-cron-frequency">触发频率
      <select className="dock-form__input dock-form__select" value={schedule.kind}
        onChange={event => onChange(changeFrequency(event.target.value as Schedule['kind'], schedule))}>
        {Object.entries(frequencies).map(([kind, label]) => <option key={kind} value={kind}>{label}</option>)}
      </select>
    </label>
    {schedule.kind === 'minuteInterval' && <NumberSelect label="间隔分钟" value={schedule.every} options={minuteIntervals}
      onChange={every => onChange({ ...schedule, every })} />}
    {schedule.kind === 'hourInterval' && <NumberSelect label="间隔小时" value={schedule.every} options={hourIntervals}
      onChange={every => onChange({ ...schedule, every })} />}
    {schedule.kind === 'yearly' && <NumberSelect label="几月" value={schedule.month} options={months}
      onChange={month => onChange({ ...schedule, month, day: Math.min(schedule.day, monthDays[month - 1].length) })} />}
    {'day' in schedule && <NumberSelect label="几日" value={schedule.day} options={schedule.kind === 'yearly' ? monthDays[schedule.month - 1] : days}
      onChange={day => onChange({ ...schedule, day })} />}
    {'hour' in schedule && <NumberSelect label="小时" value={schedule.hour} options={hours}
      onChange={hour => onChange({ ...schedule, hour })} />}
    {'minute' in schedule && <NumberSelect label="分钟" value={schedule.minute} options={minutes}
      onChange={minute => onChange({ ...schedule, minute })} />}
  </>
}

function ScheduleChoices({ schedule, onChange }: {
  schedule: Extract<Schedule, { kind: 'daily' | 'weekly' }>; onChange: (value: Schedule) => void
}) {
  const weekly = schedule.kind === 'weekly'
  const selected = weekly ? schedule.weekdays : schedule.hours
  // Sunday can be either 0 or 7. Keep the original spelling when selecting other days.
  const options = weekly ? [1, 2, 3, 4, 5, 6, selected.includes(0) ? 0 : 7] : hours
  return <fieldset className="trigger-cron-choices">
    <legend>{weekly ? '星期' : '小时'}（至少选一项）</legend>
    <div data-frequency={schedule.kind}>
      {options.map((n, i) => {
        const checked = selected.includes(n)
        const text = weekly ? weekdays[i] : String(n).padStart(2, '0')
        return <label key={n}>
          <input type="checkbox" checked={checked} disabled={checked && selected.length === 1}
            aria-label={weekly ? text : `${text} 时`} onChange={() => {
              const next = checked ? selected.filter(v => v !== n) : [...selected, n].sort((a, b) => a - b)
              onChange(weekly ? { ...schedule, weekdays: next } : { ...schedule, hours: next })
            }} />
          <span>{text}</span>
        </label>
      })}
    </div>
  </fieldset>
}

// Catch common input errors without treating the visual editor's limited grammar as Croner's.
function cronError(expression: string): string {
  const fields = expression.trim().split(/\s+/)
  if (fields.length !== 5) return '请输入五段 Cron 表达式：分 时 日 月 星期。'
  const bounds = [[0, 59], [0, 23], [1, 31], [1, 12], [0, 7]]
  for (const [i, field] of fields.entries()) {
    const [min, max] = bounds[i]
    for (const part of field.split(',')) {
      const numeric = i === 3 ? part.replace(/JAN|FEB|MAR|APR|MAY|JUN|JUL|AUG|SEP|OCT|NOV|DEC/gi, '1')
        : i === 4 ? part.replace(/SUN|MON|TUE|WED|THU|FRI|SAT/gi, '1') : part
      const syntax = i === 2 || i === 4 ? /^[\d*?LW#+-]+(?:\/\d+)?$/i : /^[\d*?-]+(?:\/\d+)?$/
      if (!syntax.test(numeric) || /\/0+$/.test(numeric)) return `Cron 第 ${i + 1} 段格式无效。`
      const range = part.split('/')[0]
      if (/^\d+(?:-\d+)?$/.test(range) && range.split('-').some(n => Number(n) < min || Number(n) > max)) {
        return `Cron 第 ${i + 1} 段的取值范围是 ${min} 至 ${max}。`
      }
    }
  }
  return ''
}

function ZoneField({ value, onChange }: { value: string; onChange: (zone: string) => void }) {
  const id = useId()
  const options = useMemo(() => ['UTC', ...Intl.supportedValuesOf('timeZone')].map(zone => <option key={zone} value={zone} />), [])
  const error = useMemo(() => {
    const invalid = '请输入 IANA 时区，例如 Asia/Shanghai。'
    if (!value || /^[+-]/.test(value)) return invalid
    try {
      new Intl.DateTimeFormat(undefined, { timeZone: value })
      return ''
    } catch (error) {
      if (error instanceof RangeError) return invalid
      throw error
    }
  }, [value])
  return <div className="trigger-editor-field trigger-cron-zone">
    <label htmlFor={id}>IANA 时区</label>
    <input id={id} className="dock-form__input" list={`${id}-zones`} value={value} required autoComplete="off" spellCheck={false}
      ref={field => field?.setCustomValidity(error)} aria-invalid={!!error} aria-describedby={error ? `${id}-error` : undefined}
      onChange={event => onChange(event.target.value)} />
    <datalist id={`${id}-zones`}>{options}</datalist>
    {error && <span className="trigger-condition-error" id={`${id}-error`}>{error}</span>}
  </div>
}

function CronEditor({ value, onChange }: { value: Cron; onChange: (value: Cron) => void }) {
  const schedule = parseCron(value.expression)
  const [manual, setManual] = useState(schedule.kind === 'raw')
  const raw = schedule.kind === 'raw'
  const error = raw ? cronError(value.expression) : ''
  const id = useId()
  const update = (next: Schedule) => onChange({ ...value, expression: formatCron(next) })
  return <>
    <div className="trigger-fields-row trigger-cron-fields">
      {manual || raw ? <div className="trigger-editor-field trigger-cron-expression">
        <label htmlFor={id}>Cron 表达式</label>
        <input className="dock-form__input" id={id} required value={value.expression} spellCheck={false} placeholder="分 时 日 月 星期"
          ref={field => field?.setCustomValidity(error)} aria-invalid={!!error} aria-describedby={error ? `${id}-error` : undefined}
          onChange={event => onChange({ ...value, expression: event.target.value })} />
        {error && <span className="trigger-condition-error" id={`${id}-error`}>{error}</span>}
      </div> : <ScheduleFields schedule={schedule} onChange={update} />}
      <ZoneField value={value.time_zone} onChange={time_zone => onChange({ ...value, time_zone })} />
    </div>
    {!manual && (schedule.kind === 'daily' || schedule.kind === 'weekly') && <ScheduleChoices schedule={schedule} onChange={update} />}
    <div className="trigger-condition-preview">
      <span aria-live="polite">{raw ? !error && '无法转换为自然语言，将保留原表达式。' : describeCron(schedule)}</span>
      {!manual && !raw && <code>Cron: {value.expression}</code>}
      <NierButton variant="quiet" onClick={() => {
        if (raw) {
          if (value.expression && !window.confirm('无法转换为自然语言。改为每天 09:00 并清除当前表达式？')) return
          update(daily)
        }
        setManual(!manual && !raw)
      }}>{manual || raw ? '返回可视化编辑' : '手动编辑'}</NierButton>
    </div>
  </>
}

type OnceFields = { date: string; time: string; offset?: string }

function browserOffset({ date, time }: OnceFields): string {
  const local = date ? new Date(`${date}T${time || '12:00:00'}`) : new Date()
  const minutes = -local.getTimezoneOffset()
  const h = Math.floor(Math.abs(minutes) / 60)
  return `${minutes < 0 ? '-' : '+'}${String(h).padStart(2, '0')}:${String(Math.abs(minutes) % 60).padStart(2, '0')}`
}

function OnceEditor({ at, onChange }: { at: string; onChange: (value: TriggerCondition) => void }) {
  // Keep the wall clock and explicit offset separate, even while a field is incomplete.
  const [draft, setDraft] = useState<{ at: string; fields: OnceFields }>()
  let fields: OnceFields
  if (draft?.at === at) fields = draft.fields
  else {
    const [, date = '', time = '', offset] = at.match(/^(\d{4}-\d\d-\d\d)[Tt ](\d\d:\d\d:\d\d(?:\.\d+)?)([Zz]|[+-]\d\d:\d\d)$/) ?? []
    fields = { date, time, offset }
  }
  const offset = fields.offset ?? browserOffset(fields)
  const error = /^(?:[Zz]|[+-](?:[01]\d|2[0-3]):[0-5]\d)$/.test(offset) ? '' : '请输入 Z 或 UTC 偏移，例如 +08:00。'
  const errorId = useId()
  const [showMissing, setShowMissing] = useState(false)
  function change(next: OnceFields) {
    const at = `${next.date}T${next.time}${next.offset ?? browserOffset(next)}`
    setDraft({ at, fields: next })
    onChange({ type: 'once', at })
  }
  return <>
    <div className="trigger-fields-row trigger-once-fields" onInvalid={() => {
      if (!fields.date || !fields.time) setShowMissing(true)
    }}>
      <div className="trigger-editor-field">
        <label htmlFor={`${errorId}-date`}>触发日期</label>
        <input className="dock-form__input" type="date" required max="9999-12-31" value={fields.date} id={`${errorId}-date`}
          aria-describedby={showMissing && !fields.date ? `${errorId}-date-error` : undefined}
          onChange={event => change({ ...fields, date: event.target.value })} />
        {showMissing && !fields.date && <span className="trigger-condition-error" id={`${errorId}-date-error`}>请选择触发日期。</span>}
      </div>
      <div className="trigger-editor-field">
        <label htmlFor={`${errorId}-time`}>触发时间</label>
        <input className="dock-form__input" type="time" required step="1" value={fields.time.slice(0, 8)} id={`${errorId}-time`}
          aria-describedby={showMissing && !fields.time ? `${errorId}-time-error` : undefined} onChange={event => {
            const time = event.target.value
            change({ ...fields, time: time.length === 5 ? `${time}:00` : time })
          }} />
        {showMissing && !fields.time && <span className="trigger-condition-error" id={`${errorId}-time-error`}>请选择触发时间。</span>}
      </div>
      <label className="trigger-editor-field">UTC 偏移
        <input className="dock-form__input" required placeholder="+08:00" value={offset} aria-invalid={!!error}
          ref={field => field?.setCustomValidity(error)} aria-describedby={error ? errorId : undefined}
          onChange={event => change({ ...fields, offset: event.target.value })} />
      </label>
    </div>
    {error ? <span className="trigger-condition-error" id={errorId}>{error}</span> : fields.date && fields.time &&
      <div className="trigger-condition-preview" aria-live="polite">
        <span><OnceTime key={at} at={at} /> UTC{offset.toUpperCase() !== 'Z' && offset}</span>
      </div>}
  </>
}

export function ConditionEditor({ value, onChange }: { value: TriggerCondition; onChange: (value: TriggerCondition) => void }) {
  return <>
    <Segments<TriggerCondition['type']> label="触发条件" value={value.type} options={[
      { value: 'startup', label: '服务启动' }, { value: 'cron', label: '定时触发' }, { value: 'once', label: '单次触发' },
    ]} onChange={type => {
      switch (type) {
        case 'startup': onChange({ type }); break
        case 'cron': onChange({ type, expression: formatCron(daily), time_zone: Intl.DateTimeFormat().resolvedOptions().timeZone }); break
        case 'once': onChange({ type, at: '' }); break
      }
    }} />
    {value.type === 'cron' && <CronEditor value={value} onChange={onChange} />}
    {value.type === 'once' && <OnceEditor at={value.at} onChange={onChange} />}
  </>
}
