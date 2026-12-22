import { useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from 'react'
import { groupItems } from '../app/entityGroups'
import { NierButton } from '../app/NierButton'
import { useIsMobile } from '../app/viewport'
import type { Task } from '../controllers/taskController'
import type { DockRegistration } from '../controllers/dockController'
import './launch-picker.css'

type PickerProps = {
  value: string
  onChange: (value: string) => void
  disabled: boolean
  prefilled: boolean
} & (
  | { kind: 'task'; items: readonly Task[] | null }
  | { kind: 'dock'; items: readonly DockRegistration[] | null }
)

type Entry = Task | DockRegistration
type Section = { name: string; items: readonly Entry[] }
const recentKeys = { task: 'pi-argonauts:launch:tasks', dock: 'pi-argonauts:launch:docks' }

function recentIds(key: string): string[] {
  try {
    const ids: unknown = JSON.parse(localStorage.getItem(key) ?? '[]')
    if (Array.isArray(ids)) {
      return [...new Set(ids.filter((id): id is string => typeof id === 'string' && id !== ''))].slice(0, 3)
    }
  } catch { /* Local preferences may be unavailable or damaged. */ }
  return []
}

export function rememberLaunch(taskId: string, dockId: string) {
  for (const [key, id] of [[recentKeys.task, taskId], [recentKeys.dock, dockId]]) {
    if (!id) continue
    const previous = recentIds(key)
    if (previous[0] === id) continue
    try {
      localStorage.setItem(key, JSON.stringify([id, ...previous.filter(item => item !== id)].slice(0, 3)))
    } catch { /* Storage restrictions must not affect a successful launch. */ }
  }
}

function sectionsFor(props: PickerProps, recent: readonly string[]): Section[] {
  const groups: Section[] = props.kind === 'task'
    ? groupItems(props.items ?? [], task => task.group).map(({ name, items }) => ({ name: name ?? '未分组', items }))
    : [{ name: '全部 Dock', items: props.items ?? [] }]
  const available = recent.map(id => props.items?.find(entry => entry.id === id)).filter(entry => entry !== undefined)
  if (available.length) groups.unshift({ name: '最近使用', items: available })
  return groups
}

function EntryLabel({ entry }: { entry: Entry }) {
  return 'harness' in entry
    ? <><span>{entry.name}</span><small>{entry.harness}</small></>
    : <span>{entry.id}</span>
}

function anchorList(trigger: HTMLButtonElement, list: HTMLDivElement) {
  const rect = trigger.getBoundingClientRect()
  const below = window.innerHeight - rect.bottom
  const above = below < 240 && rect.top > below
  list.style.width = `${rect.width}px`
  list.style.left = `${rect.left}px`
  list.style.top = above ? 'auto' : `${rect.bottom + 4}px`
  list.style.bottom = above ? `${window.innerHeight - rect.top + 4}px` : 'auto'
  list.style.maxHeight = `min(27rem, ${(above ? rect.top : below) - 16}px)`
}

export function LaunchPicker(props: PickerProps) {
  const { kind, items, value, onChange, prefilled } = props
  const id = kind === 'task' ? 'task' : 'agent-dock'
  const label = kind === 'task' ? 'Task' : 'Dock'
  const selected = items?.find(item => item.id === value)
  const invalid = items !== null && !!value && !selected
  const disabled = props.disabled || items === null || (!items.length && !value)
  const placeholder = items === null ? `正在读取 ${label}……`
    : items.length === 0 ? (kind === 'task' ? '没有可用的 Task' : '尚未登记 Dock')
    : kind === 'task' ? '请选择 Task' : '请选择已登记 Dock'
  const mobile = useIsMobile()
  const trigger = useRef<HTMLButtonElement>(null)
  const panel = useRef<HTMLDialogElement>(null)
  const list = useRef<HTMLDivElement>(null)
  const [recent, setRecent] = useState<string[] | null>(null)
  const [cursor, setCursor] = useState<number | null>(null)
  const open = recent !== null && !disabled
  const groups = useMemo(() => recent === null ? [] : sectionsFor(props, recent), [kind, items, recent])
  const entries = useMemo(() => groups.flatMap(group => group.items), [groups])
  const selectedIndex = entries.findIndex(entry => entry.id === value)
  const active = cursor === null ? selectedIndex : Math.min(cursor, entries.length)
  const listId = `${id}-options`
  const activeId = open && active >= 0 ? `${listId}-${active}` : undefined

  function show() {
    setCursor(null)
    setRecent(recentIds(recentKeys[kind]))
  }

  function dismiss() {
    setRecent(null)
    trigger.current?.focus({ preventScroll: true })
  }

  function choose(next: string) {
    dismiss()
    if (next !== value) onChange(next)
  }

  useLayoutEffect(() => {
    if (disabled) setRecent(null)
    if (!open) return
    const button = trigger.current!
    const menu = list.current!
    if (mobile) {
      const dialog = panel.current!
      dialog.showModal()
      menu.focus({ preventScroll: true })
      return () => dialog.close()
    }

    button.focus({ preventScroll: true })
    function position() { anchorList(button, menu) }
    function outside(event: Event) {
      const target = event.target as Node
      if (!menu.contains(target) && !button.contains(target)) setRecent(null)
    }
    position()
    window.addEventListener('resize', position)
    document.addEventListener('scroll', outside, true)
    document.addEventListener('pointerdown', outside, true)
    document.addEventListener('focusin', outside, true)
    return () => {
      window.removeEventListener('resize', position)
      document.removeEventListener('scroll', outside, true)
      document.removeEventListener('pointerdown', outside, true)
      document.removeEventListener('focusin', outside, true)
    }
  }, [disabled, open, mobile])

  useLayoutEffect(() => {
    if (activeId) document.getElementById(activeId)?.scrollIntoView?.({ block: 'nearest' })
  }, [activeId, mobile])

  function navigate(event: KeyboardEvent) {
    const key = event.key
    if (key === 'Escape' && open) dismiss()
    else if (key === 'Enter' || key === ' ') {
      if (!open) show()
      else if (active >= 0) choose(entries[active]?.id ?? '')
    } else if (key === 'Home' || key === 'End') {
      if (!open) show()
      setCursor(key === 'Home' ? 0 : Number.MAX_SAFE_INTEGER)
    } else if (key === 'ArrowDown' || key === 'ArrowUp' || key === 'ArrowLeft' || key === 'ArrowRight') {
      const forward = key === 'ArrowDown' || key === 'ArrowRight'
      if (!open) {
        show()
        if (!selected) setCursor(forward ? 0 : Number.MAX_SAFE_INTEGER)
      } else {
        setCursor(Math.max(0, Math.min(entries.length, active + (forward ? 1 : -1))))
      }
    } else return
    event.preventDefault()
    event.stopPropagation()
  }

  let index = 0
  const options = open && <div ref={list} className="launch-picker__list" id={listId} role="listbox" aria-label={label}
    data-kind={kind} tabIndex={mobile ? 0 : -1} aria-activedescendant={mobile ? activeId : undefined}
    onKeyDown={navigate} onMouseDown={event => event.preventDefault()}>
    {groups.map((group, groupIndex) => <div role="group" key={groupIndex} aria-label={group.name} className="launch-picker__group">
      <div className="launch-picker__heading" aria-hidden="true">{group.name}</div>
      {group.items.map(entry => {
        const option = index++
        return <div role="option" key={entry.id} data-value={entry.id} id={`${listId}-${option}`}
          aria-selected={option === selectedIndex} data-active={cursor !== null && option === active || undefined}
          onClick={() => choose(entry.id)}><EntryLabel entry={entry} /></div>
      })}
    </div>)}
    <div role="option" id={`${listId}-${entries.length}`} data-value="" aria-selected={!value}
      data-active={active === entries.length || undefined} onClick={() => choose('')}>清除选择</div>
  </div>

  return <>
    <label className="dock-form__label" htmlFor={id}>{label}</label>
    <button type="button" ref={trigger} role="combobox" id={id} data-testid={id} className="launch-picker"
      value={value} disabled={disabled} data-prefilled={prefilled && !!value || undefined} aria-invalid={invalid}
      aria-expanded={open} aria-controls={open ? listId : undefined} aria-activedescendant={!mobile ? activeId : undefined}
      onClick={open ? dismiss : show} onKeyDown={navigate}>
      {selected ? <EntryLabel entry={selected} /> : <span>{value || placeholder}</span>}
      <svg width="16" height="16" viewBox="0 0 16 16" fill="none" aria-hidden="true">
        <path d="m3 6 5 5 5-5" stroke="currentColor" strokeWidth="1.6" />
      </svg>
    </button>
    {mobile && open ? <dialog ref={panel} className="launch-picker__panel" aria-label={`选择 ${label}`}
      onCancel={event => { event.preventDefault(); dismiss() }}>
      <strong>选择 {label}</strong>
      {options}
      <NierButton onClick={dismiss}>取消</NierButton>
    </dialog> : options}
  </>
}
