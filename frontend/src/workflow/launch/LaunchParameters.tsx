import { useEffect, useLayoutEffect, useRef, useState, type ComponentProps } from 'react'
import type { DockRegistration } from '../../controllers/dockController'
import { mapFileInputs, type MapFileInput, type WorkflowMap } from '../../controllers/schedulerController'
import type { RunPreflightInput } from '../../controllers/workflowController'
import { DockFilePicker, dockFilePath } from './DockFilePicker'

export type LaunchField = MapFileInput & {
  control: string
  dock: string
  fallback?: string
  fileDefault?: { path: string; dock_id?: string }
}

// Resolve each default once. A new declaration can change the default, but changing
// the manager's working directory must not move a file the operator already saw.
export function useLaunchFields(map: WorkflowMap | undefined, docks: DockRegistration[], managerDock: string) {
  const [fields, setFields] = useState<LaunchField[]>([])
  useLayoutEffect(() => {
    if (!map) return
    const defaults = new Map(map.variables.map(variable => [variable.id, variable.default]))
    setFields(previous => {
      const prior = new Map(previous.map(field => [field.id, field]))
      return mapFileInputs(map).map(input => {
        const initial = defaults.get(input.variable)
        const control = `${input.mode}:${input.id}`
        if (!initial || 'text' in initial) return { ...input, control, dock: managerDock, fallback: initial?.text }
        const last = prior.get(input.id)
        const frozen = last?.fallback && last.variable === input.variable && last.fileDefault?.path === initial.path &&
          last.fileDefault.dock_id === initial.dock_id
        const dock = frozen ? last.dock : initial.dock_id ?? managerDock
        const root = docks.find(item => item.id === dock)?.path
        const fallback = frozen ? last.fallback : root ? dockFilePath(root, initial.path) : undefined
        return { ...input, control, dock, fallback, fileDefault: initial }
      })
    })
  }, [map, docks, managerDock])
  return fields
}

// No entry means use the Map default, while an empty string is an explicit text input.
export function launchOverrides(fields: LaunchField[], values: Map<string, string>) {
  const input: Pick<RunPreflightInput, 'fileInputs' | 'parameters'> = {}
  for (const { control, id, mode, fallback } of fields) {
    const value = values.get(control)
    if (mode === 'text') {
      if (value !== undefined) (input.parameters ??= Object.create(null))[id] = value
    } else {
      const path = value || fallback
      if (path) (input.fileInputs ??= []).push({ id, path })
    }
  }
  return input
}

export function GrowingText(props: ComponentProps<'textarea'>) {
  const ref = useRef<HTMLTextAreaElement>(null)
  useEffect(() => {
    if (window.CSS?.supports?.('field-sizing', 'content')) return
    const field = ref.current!
    field.style.height = 'auto'
    if (field.scrollHeight) field.style.height = `${field.scrollHeight + field.offsetHeight - field.clientHeight}px`
  }, [props.value])
  return <textarea rows={1} {...props} ref={ref} />
}

export function LaunchParameter({ field, prefix, edit, original, source, docks, invalid, onChange }: {
  field: LaunchField; prefix: string; edit?: string; original?: string; source: string
  docks: DockRegistration[]; invalid: boolean; onChange: (value?: string) => void
}) {
  const { id, description, mode, required, fallback, dock } = field
  const control = prefix + field.control
  const text = mode === 'text'
  const kind = text ? '文本' : '文件'
  const modified = edit !== original
  const supplied = text ? edit : edit || undefined
  const missing = supplied === undefined && fallback === undefined
  const common = {
    id: control, value: edit ?? fallback ?? '', 'aria-label': `${kind}输入 ${id}`,
    'aria-invalid': invalid, 'aria-describedby': description ? `${control}-help` : undefined,
  }
  return <div className="launch-parameter" role="group" aria-label={`参数 ${id}`}>
    <div className="launch-row">
      <label htmlFor={control}>{id}</label>
      <span>{kind} · {required ? '派发前必需' : '可选'}</span>
      {modified && <button type="button" className="launch-quiet" aria-label={`恢复原值 ${id}`} onClick={() => onChange(original)}>恢复原值</button>}
      {(text || supplied !== undefined) && <details className="launch-more" onBlur={event => {
        if (!event.currentTarget.contains(event.relatedTarget)) event.currentTarget.open = false
      }}>
        <summary aria-label={`更多操作 ${id}`} title="更多操作">···</summary>
        <div onClick={() => document.getElementById(control)?.focus()}>
          {text && <button type="button" onClick={() => onChange('')}>提供空文本 {id}</button>}
          <button type="button" disabled={edit === undefined} onClick={() => onChange()}>{fallback !== undefined ? '使用默认值' : '不提供'} {id}</button>
        </div>
      </details>}
    </div>
    {description && <p id={`${control}-help`}>{description}</p>}
    <p>{modified && <strong>已修改 · </strong>}
      {missing ? field.fileDefault ? `默认文件待解析：${dock || '请选择管理者 Dock'} / ${field.fileDefault.path}`
        : required ? '未提供，管理者可稍后补交' : '未提供'
        : supplied === undefined ? 'Map 默认值' : modified ? '手动提供' : source}
      {text && (edit ?? fallback) === '' && ' · 空文本'}
      {!text && edit === '' && fallback && `：${fallback}`}
    </p>
    {text ? <GrowingText {...common} placeholder={(edit ?? fallback) === '' ? '将提供空文本' : '输入文本…'}
      onChange={event => onChange(event.target.value)} /> : <div className="launch-file">
      <input {...common} placeholder="输入服务端文件绝对路径" onChange={event => onChange(event.target.value)} />
      <DockFilePicker key={dock} id={id} docks={docks} dockId={dock} relative={false} onSelect={onChange} />
    </div>}
  </div>
}
