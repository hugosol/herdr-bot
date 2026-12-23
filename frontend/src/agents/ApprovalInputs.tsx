import { useLayoutEffect, useMemo, useRef, useState } from 'react'
import type { ConsoleDelegation, MapApprovalForm } from '../controllers/agentController'
import type { MapTextInputs } from '../controllers/workflowController'
import { GrowingText } from '../workflow/launch/LaunchParameters'

type MapInput = Extract<ConsoleDelegation, { kind: 'map' }>['inputs'][number]
type Input = Pick<MapInput, 'id' | 'description' | 'default'> & { required?: boolean; mode?: MapInput['mode'] }
type Editor = {
  form: MapApprovalForm
  original?: MapTextInputs
  values: MapTextInputs
  change: (id: string, value?: string) => void
  disabled: boolean
}

// An omitted override is not equivalent to an empty string, even with an empty default.
export function suppliedText(values: MapTextInputs | undefined, id: string) {
  return values && Object.hasOwn(values, id) ? values[id] : undefined
}

function TextPreview({ name, text }: { name: string; text: string }) {
  const paragraph = useRef<HTMLParagraphElement>(null)
  const [expanded, setExpanded] = useState(false)
  const [long, setLong] = useState(false)
  useLayoutEffect(() => {
    const element = paragraph.current
    if (!element || expanded) return
    const measure = () => setLong(element.scrollHeight > element.clientHeight)
    const observer = new ResizeObserver(measure)
    observer.observe(element)
    measure()
    return () => observer.disconnect()
  }, [expanded, text])

  if (text === '') return <span className="approval-note">空文本</span>
  const action = expanded ? '收起全文' : '展开全文'
  return <>
    <p className="approval-text" ref={paragraph} data-expanded={expanded || undefined}>{text}</p>
    {long && <button type="button" aria-label={`${action} ${name}`} aria-expanded={expanded}
      onClick={() => setExpanded(!expanded)}>{action}</button>}
  </>
}

function FilePreview({ path, dockId }: { path: string; dockId: string }) {
  const name = path.slice(Math.max(path.lastIndexOf('/'), path.lastIndexOf('\\')) + 1)
  return <details className="approval-file">
    <summary>{name} <span className="approval-note">Dock · {dockId}</span></summary>
    <p>{path}</p>
  </details>
}

function InputRow({ input, text, file, dockId, editor }: {
  input: Input
  text?: string
  file?: ConsoleDelegation['files'][number]
  dockId?: string
  editor?: Editor
}) {
  const { id, description, required, default: fallback } = input
  const original = suppliedText(editor?.original, id)
  const modified = editor && text !== original
  const fromDefault = !file && text === undefined && fallback !== undefined
  const source = file ?? (fromDefault && 'path' in fallback ? fallback : undefined)
  const value = text ?? (fromDefault && 'text' in fallback ? fallback.text : undefined)
  const missing = value === undefined && !source
  const [editing, setEditing] = useState(!!required && missing)
  const open = editor && (editing || (required && missing))
  const action = open ? '完成' : missing ? '填写' : '编辑'
  const omission = fallback ? '使用默认值' : '不提供'

  return <div className="approval-input" role="group" aria-label={`参数 ${id}`}>
    <div className="approval-row">
      <strong>{id}</strong>
      {required !== undefined && <span>{required ? '必需' : '可选'}</span>}
      {fromDefault && <span>Map 默认值</span>}
      {modified && <span className="approval-changed">已修改</span>}
      {editor && <div className="approval-edit">
        {modified && <button type="button" aria-label={`恢复原值 ${id}`} disabled={editor.disabled}
          onClick={() => { editor.change(id, original); setEditing(false) }}>恢复原值</button>}
        {!(required && missing) && <button type="button" aria-label={`${action} ${id}`} disabled={editor.disabled}
          onClick={() => setEditing(!open)}>{action}</button>}
      </div>}
    </div>
    {description && <p className="approval-note">{description}</p>}
    {source && <FilePreview path={source.path} dockId={source.dockId ?? dockId!} />}
    {missing && <span className="approval-note">未提供{required && '，管理者可稍后补交'}</span>}
    {editor && open ? <>
      <GrowingText aria-label={`文本输入 ${id}`} disabled={editor.disabled} value={value ?? ''}
        autoFocus={!missing || !required} placeholder={text === '' ? '将提供空文本' : value === '' ? '默认值为空文本' : '输入文本…'}
        onChange={event => { setEditing(true); editor.change(id, event.target.value) }} />
      {text === undefined
        ? <button type="button" disabled={editor.disabled} aria-label={`提供空文本 ${id}`}
            onClick={() => editor.change(id, '')}>提供空文本</button>
        : <button type="button" disabled={editor.disabled} aria-label={`${omission} ${id}`}
            onClick={() => editor.change(id)}>{omission}</button>}
    </> : value !== undefined && <TextPreview name={id} text={value} />}
  </div>
}

export function ApprovalInputs({ delegation, editor }: { delegation?: ConsoleDelegation; editor?: Editor }) {
  const map = delegation?.kind === 'map' ? delegation : undefined
  const inputs: Input[] = map?.inputs ?? editor?.form.inputs ?? delegation?.files ?? []
  const values = editor?.values ?? map?.parameters
  const files = useMemo(() => delegation && new Map(delegation.files.map(file => [file.id, file])), [delegation])
  // Only the native form authorizes edits; a display projection alone never does.
  const fields = editor?.form.inputs
  const editable = useMemo(() => fields && new Set(fields.map(input => input.id)), [fields])
  if (!delegation && !inputs.length) return null

  return <section className="approval-inputs" aria-label="本次输入">
    <h3>本次输入</h3>
    {delegation && <div className="approval-input">
      <strong>本次要求</strong>
      <TextPreview name="本次要求" text={delegation.userInput} />
    </div>}
    {inputs.map(input => <InputRow key={input.id} input={input} text={suppliedText(values, input.id)}
      file={files?.get(input.id)} dockId={delegation?.dockId}
      editor={input.mode !== 'file' && editable?.has(input.id) ? editor : undefined} />)}
  </section>
}
