import { useEffect, useState, type ReactNode } from 'react'
import { GroupOptions, useGroupRefresh } from '../../app/entityGroups'
import type { MapFileInput } from '../../controllers/schedulerController'
import { fetchTasks, type Task } from '../../controllers/taskController'
import type { RunPreflightInput } from '../../controllers/workflowController'
import { fetchZones, type ZoneRegistration } from '../../controllers/zoneController'
import { MapInputRequirements } from '../../scheduler/maps/MapInputRequirements'

const GITHUB_EXPLORATION_MAP = 'github-repository-exploration.json'
const EMPTY_GITHUB_EXPLORATION = { githubUrl: '', parentDirectory: '' }

export function runLaunchDefaults(file: string) {
  return file === GITHUB_EXPLORATION_MAP ? EMPTY_GITHUB_EXPLORATION : undefined
}

export function runWorkspaceName(path: string) {
  return path.replace(/[\\/]+$/, '').split(/[\\/]/).at(-1) ?? ''
}

export function useRunLaunchCatalog(active: boolean, revision: number) {
  const groups = useGroupRefresh()
  const [catalog, setCatalog] = useState<{ tasks: Task[]; zones: ZoneRegistration[]; loading: boolean; error: string | null }>({ tasks: [], zones: [], loading: true, error: null })
  useEffect(() => {
    if (!active) return
    let valid = true
    setCatalog(previous => ({ ...previous, loading: true, error: null }))
    void Promise.all([fetchTasks(), fetchZones()]).then(([tasks, zones]) => {
      if (!valid) return
      const message = [tasks, zones].flatMap(result => result.kind === 'ok' ? [] : [result.kind === 'rejected' ? result.message : '启动选项读取失败。'])
      setCatalog({
        tasks: tasks.kind === 'ok' ? tasks.tasks.filter(task => task.taskType === 'manager' && task.agent !== 'pi-durable') : [],
        zones: zones.kind === 'ok' ? zones.zones : [],
        loading: false, error: message.length ? message.join('；') : null,
      })
    })
    return () => { valid = false }
  }, [active, revision, groups])
  return catalog
}

type RunLaunchValues = Omit<RunPreflightInput, 'fileInputs'>

export function RunLaunchFields({ input, onChange, tasks, zones, loading = false, busy, requirements, prefix, manageTasks, manageZones }: {
  input: RunLaunchValues; onChange: (patch: Partial<RunLaunchValues>) => void; tasks: Task[]; zones: ZoneRegistration[];
  loading?: boolean; busy: boolean; requirements: string; prefix: string;
  manageTasks?: () => void; manageZones?: () => void;
}) {
  const workspaceName = runWorkspaceName(zones.find(zone => zone.id === input.zone)?.path ?? '')
  const github = input.githubExploration
  return <>
    <label>管理者 Task<select aria-label="管理者 Task" value={input.managerTaskId} disabled={loading || busy} onChange={event => onChange({ managerTaskId: event.target.value })}>
      <option value="">请选择管理者 Task</option>
      {input.managerTaskId && !tasks.some(task => task.id === input.managerTaskId) && <option value={input.managerTaskId} disabled>{input.managerTaskId}（不可用）</option>}
      <GroupOptions items={tasks} groupOf={task => task.group}>{task => <option key={task.id} value={task.id}>{task.name}</option>}</GroupOptions>
    </select></label>
    {!loading && tasks.length === 0 && <p>没有可选的 manager 类型 Task。{manageTasks && <button type="button" onClick={manageTasks}>管理 Task</button>}</p>}
    <label>管理者 zone<select aria-label="管理者 zone" value={input.zone} disabled={loading || busy} onChange={event => onChange({ zone: event.target.value })}>
      <option value="">请选择已登记 zone</option>
      {input.zone && !zones.some(zone => zone.id === input.zone) && <option value={input.zone} disabled>{input.zone}（不可用）</option>}
      {zones.map(zone => <option key={zone.id} value={zone.id}>{zone.id} · {zone.path}</option>)}
    </select></label>
    {!loading && zones.length === 0 && <p>尚未登记 zone。{manageZones && <button type="button" onClick={manageZones}>管理 zone 登记</button>}</p>}
    <label>Workspace<input value={workspaceName} readOnly /></label>
    <p>Workspace 从管理者 zone 目录名推导；不选择当前或默认 Workspace。实际目标可用性在启动时确认。</p>
    {github && <>
      <div className="scheduler-github-fields">
        <label>GitHub 仓库链接<input id={`${prefix}-github-field-github_url`} required value={github.githubUrl} disabled={busy} onChange={event => onChange({ githubExploration: { ...github, githubUrl: event.target.value } })} placeholder="例如 https://github.com/owner/repo" /></label>
        <label>克隆父目录<input id={`${prefix}-github-field-parent_directory`} required value={github.parentDirectory} disabled={busy} onChange={event => onChange({ githubExploration: { ...github, parentDirectory: event.target.value } })} placeholder={'服务器已有目录，例如 D:\\repos'} /></label>
      </div>
      <p>GitHub 仓库链接和克隆父目录均为必填项。</p>
    </>}
    <label>本次要求<textarea value={input.userInput} disabled={busy} onChange={event => onChange({ userInput: event.target.value })} placeholder="可空，支持 Markdown；不改写 node 输入或 Task 固定指示。" /></label>
    {requirements.trim() && <MapInputRequirements content={requirements} />}
  </>
}

export function RunFileFields({ declarations, pathFor, onPath, renderZone, disabled, prefix }: {
  declarations: MapFileInput[]; pathFor: (id: string) => string; onPath: (id: string, value: string) => void;
  renderZone?: (id: string) => ReactNode; disabled: boolean; prefix: string;
}) {
  return <fieldset disabled={disabled} aria-label="Run 文件输入绑定"><legend>本次文件输入</legend>
    {declarations.length === 0 && <p>此 Map 无文件输入声明，无需绑定文件。</p>}
    {declarations.map(declaration => <div key={declaration.id}>
      <label>{declaration.description?.trim() || `文件输入 ${declaration.id}`}（{declaration.required ? '必需' : '可选'}）<input
        id={`${prefix}-file-input-${declaration.id}`} value={pathFor(declaration.id)} onChange={event => onPath(declaration.id, event.target.value)}
        placeholder={renderZone ? '相对于文件 zone 的路径' : '服务器已有文件的绝对路径'} /></label>
      {renderZone?.(declaration.id)}
    </div>)}
  </fieldset>
}
