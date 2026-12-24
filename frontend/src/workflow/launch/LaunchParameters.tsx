import { useEffect, useRef, type ComponentProps } from 'react'
import type { DockRegistration } from '../../controllers/dockController'
import { mapFileInputs, type MapFileInput, type WorkflowMap } from '../../controllers/schedulerController'
import type { RunPreflightInput } from '../../controllers/workflowController'
import { DockFilePicker, dockFilePath } from './DockFilePicker'

export function launchControl(mode: MapFileInput['mode'], id: string) {
  return `run-${mode}-input-${id}`
}

export function launchFields(map: WorkflowMap, docks: DockRegistration[], managerDock: string) {
  const defaults = new Map(map.variables.map(variable => [variable.id, variable.default]))
  return mapFileInputs(map).map(input => {
    const initial = defaults.get(input.variable)
    const file = initial && 'path' in initial ? initial : undefined
    const dock = file?.dock_id ?? managerDock
    const root = file && docks.find(item => item.id === dock)?.path
    const fallback = file ? (root ? dockFilePath(root, file.path) : file.path) : initial && 'text' in initial ? initial.text : undefined
    return { ...input, control: launchControl(input.mode, input.id), dock, fallback }
  })
}

export type LaunchField = MapFileInput & { control: string; dock: string; fallback?: string }

// Only overrides belong in the request. In particular, a relative file default must
// still be resolved and checked by the server within its declared Dock.
export function launchOverrides(fields: LaunchField[], edits: Map<string, string>) {
  const input: Pick<RunPreflightInput, 'fileInputs' | 'parameters'> = {}
  for (const { control, id, mode } of fields) {
    const value = edits.get(control)
    if (value === undefined) continue
    if (mode === 'text') (input.parameters ??= Object.create(null))[id] = value
    else if (value !== '') (input.fileInputs ??= []).push({ id, path: value })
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

export function LaunchParameter({ field, edit, docks, invalid, onChange }: {
  field: LaunchField; edit?: string; docks: DockRegistration[]; invalid: boolean; onChange: (value?: string) => void
}) {
  const { id, description, control, mode, required, fallback, dock } = field
  const text = mode === 'text'
  const kind = text ? '文本' : '文件'
  const common = {
    id: control, required, value: edit ?? fallback ?? '', 'aria-label': `${kind}输入 ${id}`,
    'aria-invalid': invalid, 'aria-describedby': description ? `${control}-help` : undefined,
  }
  return <div className="launch-parameter">
    <div className="launch-row">
      <label htmlFor={control}>{id}</label>
      <span>{kind} · {required ? '必需' : '可选'}</span>
      {text && (!required || fallback !== undefined) && <details className="launch-more" onBlur={event => {
        if (!event.currentTarget.contains(event.relatedTarget)) event.currentTarget.open = false
      }}>
        <summary aria-label={`更多操作 ${id}`} title="更多操作">···</summary>
        <div onClick={() => document.getElementById(control)?.focus()}>
          {!required && <button type="button" onClick={() => onChange('')}>提供空文本 {id}</button>}
          <button type="button" disabled={edit === undefined} onClick={() => onChange()}>{fallback !== undefined ? '恢复默认值' : '不提供'} {id}</button>
        </div>
      </details>}
    </div>
    {description && <p id={`${control}-help`}>{description}</p>}
    {text ? <GrowingText {...common} placeholder={(edit ?? fallback) === '' ? '将提供空文本' : '输入文本…'}
      onChange={event => onChange(event.target.value)} /> : <div className="launch-file">
      <input {...common} placeholder="输入文件绝对路径" onChange={event => onChange(event.target.value)} />
      <DockFilePicker key={dock} id={id} docks={docks} dockId={dock} relative={false} onSelect={onChange} />
    </div>}
    {!text && fallback !== undefined && edit !== undefined && <button className="launch-quiet" type="button" onClick={() => onChange()}>恢复默认文件：{fallback}</button>}
  </div>
}
