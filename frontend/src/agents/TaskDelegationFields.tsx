import type { DockRegistration } from '../controllers/dockController'
import type { RunFileInput } from '../controllers/workflowController'
import { DockFilePicker } from '../workflow/launch/DockFilePicker'
import type { DelegationReview } from './DelegationReview'

type NamedRow = { key: number; id: string }
type TaskHandoff = { files: (NamedRow & RunFileInput)[]; outputs: NamedRow[] }

export function originalHandoff(original?: DelegationReview<'task'>['delegation']): TaskHandoff {
  return {
    files: original?.files.map(({ id, path }, key) => ({ key, id, path })) ?? [],
    outputs: original?.outputRule.map(({ id }, key) => ({ key, id })) ?? [],
  }
}

function nameIssue(rows: NamedRow[], label: string) {
  const names = new Set<string>()
  for (const row of rows) {
    const name = row.id.trim()
    if (!name) return `请填写${label}名称。`
    if (names.has(name)) return `${label}名称「${name}」重复。`
    names.add(name)
  }
  return null
}

export function handoffIssue({ files, outputs }: TaskHandoff) {
  const invalid = files.find(file => !/^(?:[A-Za-z]:[\\/]|\\\\|\/)/.test(file.path))
  return nameIssue(files, '材料') ?? (invalid ? `请填写材料「${invalid.id}」的服务端绝对路径。` : null)
    ?? nameIssue(outputs, '交付')
}

export function TaskDelegationFields({ value, onChange, dock, docks, disabled, issue }: {
  value: TaskHandoff
  onChange: (value: TaskHandoff) => void
  dock: string
  docks: DockRegistration[] | null
  disabled: boolean
  issue: string | null
}) {
  const { files, outputs } = value
  function editFile(row: NamedRow, patch: Partial<RunFileInput>) {
    onChange({ files: files.map(file => file === row ? { ...file, ...patch } : file), outputs })
  }
  return <>
    <fieldset className="agent-handoff" disabled={disabled}>
      <legend>委派材料</legend>
      <p className="dock-dialog__hint">填写服务端的文件绝对路径，或从已登记的 Dock 选择文件。文件可以在 Dock 之外。</p>
      {files.map((file, index) => <div key={file.key} className="agent-handoff__row">
        <label>材料名称 {index + 1}<input className="dock-form__input" value={file.id}
          onChange={event => editFile(file, { id: event.target.value })} /></label>
        <label>绝对路径 {index + 1}<input className="dock-form__input" value={file.path} spellCheck={false}
          onChange={event => editFile(file, { path: event.target.value })} /></label>
        <button type="button" className="nier-button" aria-label={`移除材料 ${index + 1}`}
          onClick={() => onChange({ files: files.filter(row => row !== file), outputs })}>移除</button>
        <DockFilePicker key={dock} docks={docks ?? []} dockId={dock} relative={false} id={file.id || String(index + 1)}
          onSelect={path => editFile(file, { path })} />
      </div>)}
      <button type="button" className="nier-button" onClick={() => onChange({
        files: [...files, { key: (files.at(-1)?.key ?? -1) + 1, id: '', path: '' }], outputs,
      })}>添加材料</button>
    </fieldset>
    <fieldset className="agent-handoff" disabled={disabled}>
      <legend>交付要求</legend>
      {outputs.map((output, index) => <div key={output.key} className="agent-handoff__row">
        <label>交付名称 {index + 1}<input className="dock-form__input" value={output.id} onChange={event => onChange({
          files, outputs: outputs.map(row => row === output ? { ...row, id: event.target.value } : row),
        })} /></label>
        <button type="button" className="nier-button" aria-label={`移除交付 ${index + 1}`}
          onClick={() => onChange({ files, outputs: outputs.filter(row => row !== output) })}>移除</button>
      </div>)}
      <button type="button" className="nier-button" onClick={() => onChange({
        files, outputs: [...outputs, { key: (outputs.at(-1)?.key ?? -1) + 1, id: '' }],
      })}>添加交付</button>
    </fieldset>
    {issue && <p className="dock-feedback" role="alert">{issue}</p>}
  </>
}
