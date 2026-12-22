import { useEffect, useState, type ReactNode } from 'react'
import { GroupOptions, useGroupRefresh } from '../../app/entityGroups'
import type { MapFileInput } from '../../controllers/schedulerController'
import { fetchTasks, type Task } from '../../controllers/taskController'
import type { RunPreflightInput } from '../../controllers/workflowController'
import { fetchDocks, type DockRegistration } from '../../controllers/dockController'
import { MapInputRequirements } from '../../scheduler/maps/MapInputRequirements'

export function useRunLaunchCatalog(active: boolean, revision: number) {
  const groups = useGroupRefresh()
  const [catalog, setCatalog] = useState<{ tasks: Task[]; docks: DockRegistration[]; loading: boolean; error: string | null }>({ tasks: [], docks: [], loading: true, error: null })
  useEffect(() => {
    if (!active) return
    let valid = true
    setCatalog(previous => ({ ...previous, loading: true, error: null }))
    void Promise.all([fetchTasks(), fetchDocks()]).then(([tasks, docks]) => {
      if (!valid) return
      const message = [tasks, docks].flatMap(result => result.kind === 'ok' ? [] : [result.kind === 'rejected' ? result.message : '启动选项读取失败。'])
      setCatalog({
        tasks: tasks.kind === 'ok' ? tasks.tasks.filter(task => task.taskType === 'manager' && task.harness === 'pi-durable') : [],
        docks: docks.kind === 'ok' ? docks.docks : [],
        loading: false, error: message.length ? message.join('；') : null,
      })
    })
    return () => { valid = false }
  }, [active, revision, groups])
  return catalog
}

type RunLaunchValues = Omit<RunPreflightInput, 'fileInputs'>
type ParameterValues = Record<string, Record<string, unknown>>

function parameterInputs(declarations: MapFileInput[]) {
  return declarations.filter(declaration => declaration.parameters === 'json' && declaration.schema)
}

function ParameterFields({ declarations, values, onChange, disabled, prefix }: {
  declarations: MapFileInput[]; values?: ParameterValues; onChange: (value: ParameterValues) => void; disabled: boolean; prefix: string;
}) {
  const inputs = parameterInputs(declarations)
  if (inputs.length === 0) return null
  const update = (id: string, key: string, value: unknown) => {
    const current = values?.[id] ?? {}
    onChange({ ...(values ?? {}), [id]: { ...current, [key]: value } })
  }
  return <>
    {inputs.map(declaration => {
      const schema = declaration.schema!
      return <fieldset key={declaration.id} className="scheduler-parameters" disabled={disabled} aria-label={`参数 ${declaration.id}`}>
        <legend>{declaration.description?.trim() || `参数 ${declaration.id}`}</legend>
        {Object.entries(schema.properties).map(([key, property]) => {
          const required = schema.required?.includes(key) ?? false
          const value = values?.[declaration.id]?.[key]
          const id = `${prefix}-parameter-${declaration.id}-${key}`
          const label = `${property.description?.trim() || key}${required ? '（必填）' : ''}`
          if (property.type === 'boolean') return <label key={key} className="scheduler-rule-toggle">
            <input id={id} type="checkbox" checked={value === true} onChange={event => update(declaration.id, key, event.target.checked)} />{label}
          </label>
          return <label key={key}>{label}<input id={id} type={property.type === 'number' || property.type === 'integer' ? 'number' : 'text'}
            required={required} minLength={property.minLength} step={property.type === 'integer' ? 1 : undefined}
            value={typeof value === 'number' || typeof value === 'string' ? String(value) : ''}
            onChange={event => update(declaration.id, key, property.type === 'number' || property.type === 'integer'
              ? (event.target.value === '' ? undefined : Number(event.target.value)) : event.target.value)} /></label>
        })}
      </fieldset>
    })}
  </>
}

export function RunLaunchFields({ input, onChange, declarations, tasks, docks, loading = false, busy, requirements, prefix, manageTasks, manageDocks }: {
  input: RunLaunchValues; onChange: (patch: Partial<RunLaunchValues>) => void; declarations: MapFileInput[]; tasks: Task[]; docks: DockRegistration[];
  loading?: boolean; busy: boolean; requirements: string; prefix: string;
  manageTasks?: () => void; manageDocks?: () => void;
}) {
  return <>
    <label>管理者 Task<select aria-label="管理者 Task" value={input.managerTaskId} disabled={loading || busy} onChange={event => onChange({ managerTaskId: event.target.value })}>
      <option value="">请选择管理者 Task</option>
      {input.managerTaskId && !tasks.some(task => task.id === input.managerTaskId) && <option value={input.managerTaskId} disabled>{input.managerTaskId}（不可用）</option>}
      <GroupOptions items={tasks} groupOf={task => task.group}>{task => <option key={task.id} value={task.id}>{task.name}</option>}</GroupOptions>
    </select></label>
    {!loading && tasks.length === 0 && <p>没有可选的 manager 类型 Task。{manageTasks && <button type="button" onClick={manageTasks}>管理 Task</button>}</p>}
    <label>管理者 Dock<select aria-label="管理者 Dock" value={input.dock} disabled={loading || busy} onChange={event => onChange({ dock: event.target.value })}>
      <option value="">请选择已登记 Dock</option>
      {input.dock && !docks.some(dock => dock.id === input.dock) && <option value={input.dock} disabled>{input.dock}（不可用）</option>}
      {docks.map(dock => <option key={dock.id} value={dock.id}>{dock.id} · {dock.path}</option>)}
    </select></label>
    {!loading && docks.length === 0 && <p>尚未登记 Dock。{manageDocks && <button type="button" onClick={manageDocks}>管理 Dock 登记</button>}</p>}
    <ParameterFields declarations={declarations} values={input.parameters} onChange={parameters => onChange({ parameters })} disabled={busy} prefix={prefix} />
    <label>本次要求<textarea value={input.userInput} disabled={busy} onChange={event => onChange({ userInput: event.target.value })} placeholder="可空，支持 Markdown；不改写 node 输入或 Task 固定指示。" /></label>
    {requirements.trim() && <MapInputRequirements content={requirements} />}
  </>
}

export function RunFileFields({ declarations, pathFor, onPath, renderDock, disabled, prefix }: {
  declarations: MapFileInput[]; pathFor: (id: string) => string; onPath: (id: string, value: string) => void;
  renderDock?: (id: string) => ReactNode; disabled: boolean; prefix: string;
}) {
  const files = declarations.filter(declaration => declaration.parameters !== 'json')
  return <fieldset disabled={disabled} aria-label="Run 文件输入绑定"><legend>本次文件输入</legend>
    {files.length === 0 && <p>此 Map 无文件输入声明，无需绑定文件。</p>}
    {files.map(declaration => <div key={declaration.id}>
      <label>{declaration.description?.trim() || `文件输入 ${declaration.id}`}（{declaration.required ? '必需' : '可选'}）<input
        id={`${prefix}-file-input-${declaration.id}`} value={pathFor(declaration.id)} onChange={event => onPath(declaration.id, event.target.value)}
        placeholder={renderDock ? '相对于文件 Dock 的路径' : '服务器已有文件的绝对路径'} /></label>
      {renderDock?.(declaration.id)}
    </div>)}
  </fieldset>
}
