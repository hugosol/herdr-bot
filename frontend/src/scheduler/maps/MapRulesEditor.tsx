import { useEffect, useImperativeHandle, useState, type Ref } from 'react'
import { GroupOptions } from '../../app/entityGroups'
import type { BotRevision } from '../../controllers/botController'
import { useRunLaunchCatalog } from '../../workflow/launch/RunLaunchFields'
import { groupOnlyRevision, loadMapRules, parseDefinitionJson, saveMapRules, type WorkflowMap } from '../../controllers/schedulerController'

const fields = [
  { name: 'variables', label: '文件变量', example: '[{"id":"document","description":"需求文档"}]', help: '每项填写 id，可加纯文本 description。默认值 default 可写 {"path":"docs/guide.md","dock_id":"team/docs"} 或 {"text":"原文"}。省略 dock_id 时使用管理者 Dock。' },
  { name: 'inputs', label: '公开输入', example: '{"source":{"variable":"document","mode":"file","required":true}}', help: '用公开名绑定变量。mode 选 file 或 text，required 选 true 或 false。说明来自变量。' },
  { name: 'outputs', label: '公开输出', example: '{"result":"document"}', help: '每个公开名都必须交付。原地修改时，输出可指向输入使用的同一变量。' },
] as const

const emptyRules = { variables: '', inputs: '', outputs: '', manager: '', dock: '' }

export function MapRulesEditor({ file, onClose, onSaved, draftState }: {
  file: string; onClose: () => void; onSaved: () => void; draftState?: Ref<{ dirty: boolean; busy: boolean }>
}) {
  const [initial, setInitial] = useState(emptyRules)
  const [text, setText] = useState(emptyRules)
  const [revision, setRevision] = useState<BotRevision | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const { manager, dock } = text
  useImperativeHandle(draftState, () => ({
    dirty: manager !== initial.manager || dock !== initial.dock || fields.some(({ name }) => text[name] !== initial[name]),
    busy,
  }), [text, initial, busy])
  const catalog = useRunLaunchCatalog(true, 0)
  useEffect(() => {
    let cancelled = false
    void loadMapRules(file).then(draft => {
      if (!cancelled) {
        const values = {
          variables: JSON.stringify(draft.variables, null, 2),
          inputs: JSON.stringify(draft.inputs ?? {}, null, 2),
          outputs: JSON.stringify(draft.outputs ?? {}, null, 2),
          manager: draft.default_manager_task_id ?? '',
          dock: draft.default_dock ?? '',
        }
        setInitial(values)
        setText(values)
        setRevision(draft.revision)
      }
    }, failure => { if (!cancelled) setError(failure instanceof Error ? failure.message : '公开规则读取失败。') })
    return () => { cancelled = true }
  }, [file])
  useEffect(() => {
    function updated(event: Event) { const { kind, id, revision } = (event as CustomEvent<{ kind: string; id: string; revision: BotRevision }>).detail; if (kind === 'maps' && id === file) setRevision(previous => groupOnlyRevision(previous, revision) ? revision : previous) }
    window.addEventListener('herdr-group-revision', updated)
    return () => window.removeEventListener('herdr-group-revision', updated)
  }, [file])
  async function save() {
    if (!revision || busy) return
    setBusy(true); setError(null)
    try {
      await saveMapRules(file, {
        variables: parseDefinitionJson(text.variables, 'variables'),
        inputs: parseDefinitionJson(text.inputs, 'inputs'),
        outputs: parseDefinitionJson(text.outputs, 'outputs'),
        default_manager_task_id: manager || undefined, default_dock: dock || undefined, revision,
      })
      onSaved()
    } catch (failure) { setError(failure instanceof Error ? failure.message : '公开规则保存失败。') }
    finally { setBusy(false) }
  }
  return <form className="scheduler-run-form" aria-label="Map 公开规则" onSubmit={event => { event.preventDefault(); void save() }}>
    <h3>Map 公开规则</h3>
    <p>每个变量只取一个来源：公开输入、默认值或节点成果。公开输入可以使用同种方式的默认值。保存后可用「检查」核对引用与依赖。</p>
    <fieldset className="scheduler-rule-fieldset" disabled={!revision || busy || catalog.loading}>
      <legend>Map 发起默认值</legend>
      <label>默认管理者 Task<select value={manager} onChange={event => setText({ ...text, manager: event.target.value })}>
        <option value="">无默认管理者 Task</option>
        {manager && !catalog.tasks.some(task => task.id === manager) && <option value={manager} disabled>{manager}（不可用）</option>}
        <GroupOptions items={catalog.tasks} groupOf={task => task.group}>{task => <option key={task.id} value={task.id}>{task.name}</option>}</GroupOptions>
      </select></label>
      <label>默认发起 Dock<select value={dock} onChange={event => setText({ ...text, dock: event.target.value })}>
        <option value="">无默认发起 Dock</option>
        {dock && !catalog.docks.some(item => item.id === dock) && <option value={dock} disabled>{dock}（不可用）</option>}
        {catalog.docks.map(item => <option key={item.id} value={item.id}>{item.id} · {item.path}</option>)}
      </select></label>
    </fieldset>
    {catalog.error && <p role="alert">{catalog.error}</p>}
    {fields.map(({ name, label, help, example }) => <fieldset key={name} className="scheduler-rule-fieldset" disabled={!revision || busy}>
      <legend>{label}</legend>
      <p>{help}</p><code>{example}</code>
      <label>{name} JSON<textarea rows={7} spellCheck={false} value={text[name]} onChange={event => setText({ ...text, [name]: event.target.value })} /></label>
    </fieldset>)}
    {error && <p role="alert">{error}</p>}
    <div className="scheduler-actions">
      <button type="submit" disabled={!revision || busy}>保存公开规则</button>
      <button type="button" disabled={busy} onClick={onClose}>放弃公开规则编辑</button>
    </div>
  </form>
}

export function MapRulesSummary({ map }: { map: WorkflowMap }) {
  const inputs = Object.entries(map.inputs ?? {})
  const outputs = Object.entries(map.outputs ?? {})
  if (!map.variables.length && !inputs.length && !outputs.length) return null
  return <div className="scheduler-map-rules">
    {!!map.variables.length && <section aria-label="文件变量" className="scheduler-details"><h4>文件变量</h4><ul>
      {map.variables.map(({ id, description, default: initial }, index) => <li className="scheduler-text" key={index}>
        <strong>{id}</strong>{description && `：${description}`}
        {initial && <div>{'text' in initial ? `默认文本：${JSON.stringify(initial.text)}` : `默认文件：${initial.dock_id ?? '管理者 Dock'} · ${initial.path}`}</div>}
      </li>)}
    </ul></section>}
    {!!inputs.length && <section aria-label="Map 输入规则" className="scheduler-details"><h4>公开输入</h4><ul>
      {inputs.map(([id, input]) => <li className="scheduler-text" key={id}><strong>{id}</strong>（{input.required ? '必需' : '可选'}）{input.mode === 'file' ? '文件' : '文本'} → {input.variable}</li>)}
    </ul></section>}
    {!!outputs.length && <section aria-label="Map 输出规则" className="scheduler-details"><h4>公开输出</h4><ul>
      {outputs.map(([id, variable]) => <li className="scheduler-text" key={id}><strong>{id}</strong> ← {variable}</li>)}
    </ul></section>}
  </div>
}
