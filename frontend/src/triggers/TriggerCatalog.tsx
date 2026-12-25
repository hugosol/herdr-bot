import { useEffect, useState } from 'react'
import { describeCron, parseCron } from './cronSchedule'
import type { Trigger, TriggerCondition } from './triggerModel'

type Group = TriggerCondition['type'] | 'invalid'
const groups = [
  { type: 'startup', name: '服务启动', icon: 'M12 2v10M6 5a9 9 0 1 0 12 0' },
  { type: 'cron', name: '定时触发', icon: 'M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0M12 7v5l4 2' },
  { type: 'once', name: '单次触发', icon: 'M5 5h14a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2M3 10h18M8 3v4m8-4v4' },
  { type: 'invalid', name: '配置无效', icon: 'M12 3 2 21h20L12 3Zm0 6v5m0 3v.1' },
] as const

// Keep the wall time as configured. Only expiry compares absolute instants.
export function OnceTime({ at }: { at: string }) {
  const deadline = Date.parse(at)
  const [now, setNow] = useState(Date.now)
  const expired = deadline <= now
  useEffect(() => {
    if (expired || !Number.isFinite(deadline)) return
    const timer = window.setTimeout(() => setNow(Date.now()), Math.min(deadline - Date.now(), 2_147_483_647))
    return () => window.clearTimeout(timer)
  }, [deadline, expired, now])

  const fields = at.match(/^(\d{4})-(\d\d)-(\d\d)[Tt ](\d\d:\d\d):(\d\d(?:\.\d+)?)/)
  if (!fields) return at
  const [, year, month, day, time, seconds] = fields
  return <><time dateTime={at}>{year}年{Number(month)}月{Number(day)}日 {time}{Number(seconds) !== 0 && `:${seconds}`}</time>
    {expired && <span className="trigger-expired">已过期</span>}</>
}

type Props = {
  id: string
  triggers: Trigger[]
  busy: boolean
  toggling?: number
  error: { index?: number; text: string } | null
  onOpen: (trigger: Trigger) => void
  onToggle: (trigger: Trigger) => void
}

export function TriggerCatalog({ id, triggers, busy, toggling, error, onOpen, onToggle }: Props) {
  const byType: Record<Group, Trigger[]> = { startup: [], cron: [], once: [], invalid: [] }
  for (const rule of triggers) {
    const type = rule.invalid ? 'invalid' : rule.condition?.type ?? 'invalid'
    byType[type].push(rule)
  }
  return <section className="trigger-catalog" aria-label="Trigger 列表">
    {groups.map(({ type, name, icon }) => {
      const rules = byType[type]
      if (!rules.length) return null
      return <div className="trigger-group" data-type={type} key={type}>
        <h2 id={`${id}-${type}`}>
          <svg aria-hidden="true" viewBox="0 0 24 24"><path d={icon} /></svg>
          {name}<span aria-hidden="true">{rules.length}</span>
        </h2>
        <ul className="trigger-list" aria-labelledby={`${id}-${type}`}>
          {rules.map(rule => {
            const key = `${id}-${rule.index}`
            const enabled = rule.status === 'enabled'
            const pending = toggling === rule.index
            const condition = rule.condition
            return <li key={rule.index} className="trigger-card" data-status={rule.status}>
              <button type="button" id={key} className="trigger-open" disabled={busy} onClick={() => onOpen(rule)}
                aria-labelledby={`${key}-title`} aria-describedby={type === 'startup' ? undefined : `${key}-time`}>
                <strong id={`${key}-title`}>{rule.title}</strong>
                {type !== 'startup' && <span id={`${key}-time`} className="trigger-summary">
                  {type === 'invalid' ? '配置无效' : condition?.type === 'cron' ? describeCron(parseCron(condition.expression))
                    : condition?.type === 'once' && <OnceTime key={condition.at} at={condition.at} />}
                </span>}
              </button>
              {type !== 'invalid' && <button type="button" role="switch" className="trigger-switch" disabled={busy}
                aria-labelledby={`${key}-title`} aria-checked={enabled} aria-busy={pending}
                title={pending ? '正在保存……' : enabled ? '停用规则' : '启用规则'} onClick={() => onToggle(rule)} />}
              {error?.index === rule.index && <p className="trigger-toggle-error" role="alert">{error.text}</p>}
            </li>
          })}
        </ul>
      </div>
    })}
  </section>
}
