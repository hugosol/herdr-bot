import { useLayoutEffect, useRef, type RefObject } from 'react'
import { FileIcon } from './ProjectTree'
import type { FileTabs } from './fileTabs'

const icons = {
  back: 'M20 12H4m7-7-7 7 7 7',
  branch: 'M6 3v12m0 0c0-6 12-1 12-9M6 15a3 3 0 1 0 .01 0M18 2a2 2 0 1 0 .01 0',
  folder: 'M3 19V5h7l2 3h8v3M3 19l3-8h16l-3 8H3Z',
  refresh: 'M20 11a8 8 0 1 0-2 6M20 4v7h-7',
  tree: 'M3 4h18v16H3zM9 4v16M5.5 8h1M5.5 12h1',
  pin: 'm15 3 6 6-3 1-5 5-1 5-8-8 5-1 5-5 1-3ZM8 16l-5 5',
  close: 'M6 6l12 12M18 6 6 18',
  expand: 'M9 4H4v5m11-5h5v5M4 15v5h5m6 0h5v-5',
}

export function Icon({ name }: { name: keyof typeof icons }) {
  return <svg width="17" height="17" viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor"
    strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round"><path d={icons[name]} /></svg>
}

export function SidebarSplitter({ sidebar, width, onWidth, label }: {
  sidebar: RefObject<HTMLElement | null>
  width: number
  onWidth: (width: number) => void
  label: string
}) {
  function resize(pixels: number, commit: boolean) {
    const pane = sidebar.current!
    const available = pane.parentElement!.clientWidth
    const width = Math.max(220, Math.min(Math.round(pixels), Math.floor(available * .65)))
    pane.style.width = `${width}px`
    if (commit) onWidth(width)
  }

  return <div className="explorer-splitter" role="separator" aria-orientation="vertical" aria-label={label}
  tabIndex={0} aria-valuenow={width} aria-valuemin={220} aria-valuemax={Math.max(width, Math.round(window.innerWidth * .65))}
  onPointerDown={event => {
    if (event.button === 0) {
      event.preventDefault()
      event.currentTarget.setPointerCapture(event.pointerId)
    }
  }}
  onPointerMove={event => {
    if (event.currentTarget.hasPointerCapture(event.pointerId)) resize(event.clientX - sidebar.current!.getBoundingClientRect().left, false)
  }}
  onLostPointerCapture={() => resize(sidebar.current!.offsetWidth, true)}
  onKeyDown={event => {
    if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return
    event.preventDefault()
    resize(sidebar.current!.offsetWidth + (event.key === 'ArrowRight' ? 20 : -20), true)
  }} />
}

/** 文件使用路径作键，差异标签则用包含变更类别和旧路径的身份。 */
export function EditorTabs({ tabs, label, pathFor = key => key, onSelect, onClose }: {
  tabs: FileTabs
  label: string
  pathFor?: (key: string) => string
  onSelect: (key: string, pin?: boolean) => void
  onClose: (key: string) => void
}) {
  const { selected, temporary } = tabs
  const current = useRef<HTMLButtonElement>(null)
  useLayoutEffect(() => {
    current.current?.scrollIntoView?.({ block: 'nearest', inline: 'nearest' })
  }, [selected])

  return <div className="file-tabs" role="tablist" aria-label={label}>
    {tabs.paths.map((key, index) => {
    const path = pathFor(key)
    return <div key={key} className="file-tab" data-current={selected === key} data-temporary={temporary === key}>
      <button type="button" role="tab" title={path} aria-label={path} aria-selected={selected === key}
        ref={selected === key ? current : undefined} tabIndex={selected === key ? 0 : -1}
        onClick={() => onSelect(key)} onDoubleClick={() => onSelect(key, true)}
        onKeyDown={event => {
          if (event.key !== 'ArrowRight' && event.key !== 'ArrowLeft') return
          event.preventDefault()
          const count = tabs.paths.length
          const next = (index + (event.key === 'ArrowRight' ? 1 : -1) + count) % count
          onSelect(tabs.paths[next])
          event.currentTarget.closest('.file-tabs')?.querySelectorAll<HTMLButtonElement>('[role=tab]')[next].focus()
        }}>
        <FileIcon path={path} /><span>{path.slice(path.lastIndexOf('/') + 1)}</span>
      </button>
      {temporary === key && <button type="button" aria-label={`固定 ${path}`} title="固定标签" onClick={() => onSelect(key, true)}><Icon name="pin" /></button>}
      <button type="button" title="关闭标签" aria-label={`关闭 ${path}`} onClick={() => onClose(key)}><Icon name="close" /></button>
    </div>
  })}
  </div>
}
