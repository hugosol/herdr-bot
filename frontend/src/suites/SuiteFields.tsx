import { lazy, Suspense } from 'react'
import { NierButton } from '../app/NierButton'
import { harnessLabels, type SuiteFile } from '../controllers/suiteController'
import { updateFile, visibleNativeFiles, type Editor } from './suiteDraft'

const JsonEditor = lazy(() => import('./SuiteDocuments').then(module => ({ default: module.JsonEditor })))
export type EditProps = { editor: Editor; onChange: (editor: Editor) => void }

export function SuiteIdentity({ editor, onChange }: EditProps) {
  const fields = editor.fields!
  return <div className="suite-identity">
    <label>Suite ID<input className="suite-input" value={editor.id} required pattern="[a-zA-Z0-9_\-]+"
      aria-describedby="suite-id-note" onChange={event => onChange({ ...editor, id: event.target.value })} /></label>
    <label>Suite 名称<input className="suite-input" value={fields.name} required pattern=".*\S.*"
      onChange={event => onChange({ ...editor, fields: { ...fields, name: event.target.value } })} /></label>
    <div><label htmlFor="suite-harness">适用宿主</label>
    <select id="suite-harness" className="suite-input" value={fields.harness} onChange={event => {
      const harness = event.target.value
      if (harness === 'omp' || harness === 'pi') onChange({ ...editor, fields: { ...fields, harness } })
    }}><option value="omp">OMP</option><option value="pi">Pi</option></select></div>
    <p id="suite-id-note">ID 只能包含英文字母、数字、连字符和下划线。保存后 ID 和宿主不可更改，名称可以修改、重复。</p>
  </div>
}

export function FileEditor({ editor, onChange, name }: EditProps & { name: SuiteFile }) {
  const original = editor.source?.files[name]
  const value = editor.edits[name] ?? original?.text ?? ''
  const optional = name !== 'suite.json'
  const deleting = original && optional && editor.edits[name] !== undefined && !value.trim()
  return <div className="suite-file">
    {(name === 'lsp.json' || name === 'dap.json') && <p>LSP、DAP 仅适用于 OMP，配置不表示服务已安装或可用。</p>}
    {optional && <div className="suite-file-actions">
      {deleting ? <strong>保存时删除</strong> : <span>{original ? '清空后保存会删除此文件。' : '可选，留空不创建文件。'}</span>}
      {original && <NierButton variant={deleting ? 'secondary' : 'danger'}
        onClick={() => onChange(updateFile(editor, name, deleting ? original.text : ''))}>
        {deleting ? '恢复' : '删除'} {name}</NierButton>}
    </div>}
    <Suspense fallback={<p role="status">正在加载编辑器…</p>}>
      <JsonEditor name={name} value={value} onChange={text => onChange(updateFile(editor, name, text))} />
    </Suspense>
  </div>
}

export function RepairFields(props: EditProps) {
  return <section aria-label="原文修复" className="suite-repair">
    <p>请修复原文。目录名就是 ID，不要在 suite.json 中填写 ID。Pi 还需设置 codemode 为 on 或 only。</p>
    <FileEditor {...props} name="suite.json" />
    {visibleNativeFiles(props.editor).map(name => <FileEditor key={name} {...props} name={name} />)}
  </section>
}

const pathLabels = { skills: 'skill 路径', extensions: 'extension 路径', prompts: 'Prompt templates' }
export function ResourceEditor({ editor, onChange, kind }: EditProps & { kind: keyof typeof pathLabels | 'codemode' }) {
  const fields = editor.fields!
  if (kind === 'codemode') return <label className="suite-choice">
    <input type="checkbox" checked={fields.codemode === 'only'} onChange={event => onChange({ ...editor,
      fields: { ...fields, codemode: event.target.checked ? 'only' : 'on' } })} />Codemode only
  </label>
  return <>
    <p id="suite-path-note">每行一个路径。相对路径基于当前 Suite 目录，也可使用本机配置变量。
      {kind === 'skills' && <>可填目录或 SKILL.md；Pi 递归查找，OMP 只检查当前目录和直接子目录。留空不加载 skill。
        仅技能来源可用 <code>{'${cwd}'}</code> 表示本次发起或恢复的工作目录，入口不存在时跳过。</>}
      {kind === 'extensions' && <>{harnessLabels[fields.harness]} extension 填写源入口文件{fields.harness === 'omp' && '或原生 extension 目录'}。</>}
    </p>
    <label>{pathLabels[kind]}<textarea className="suite-input" rows={9} spellCheck={false} aria-describedby="suite-path-note"
      value={fields[kind]} onChange={event => onChange({ ...editor, fields: { ...fields, [kind]: event.target.value } })} /></label>
  </>
}
