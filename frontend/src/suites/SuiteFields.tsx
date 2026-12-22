import { harnessLabels, type SuiteFile } from '../controllers/suiteController'
import { updateFile, visibleNativeFiles, type Editor } from './suiteDraft'

const examples = {
  'suite.json': '{"name":"工具集","harness":"omp","skills":[],"extensions":[]}',
  'mcp.json': '{"mcpServers":{}}',
  'lsp.json': '{"servers":{}}',
  'dap.json': '{"adapters":{}}',
}

export function SuiteFields({ editor, onChange }: { editor: Editor; onChange: (editor: Editor) => void }) {
  const { source, fields, edits } = editor
  const editing = source !== null
  const harness = fields?.harness ?? editor.original?.harness

  function jsonEditor(name: SuiteFile) {
    const original = source?.files[name]
    const value = edits[name] ?? original?.text ?? ''
    const deleting = original && name !== 'suite.json' && edits[name] !== undefined && !value.trim()
    return <div className="suites-file" key={name}>
      <div className="suites-toolbar">
        <label htmlFor={`suite-${name}`}>{name}</label>
        {deleting && <span className="suites-deleting">保存时删除</span>}
        {original && name !== 'suite.json' && <button type="button" onClick={() => {
          const next = { ...edits }
          if (deleting) delete next[name]
          else next[name] = ''
          onChange({ ...editor, edits: next })
        }}>{deleting ? '恢复' : '删除'} {name}</button>}
      </div>
      <textarea className="dock-form__input" id={`suite-${name}`} value={value} rows={name === 'suite.json' ? 10 : 6}
        spellCheck={false} autoCapitalize="off" autoCorrect="off" placeholder={examples[name]}
        required={name === 'suite.json'} onChange={event => onChange(updateFile(editor, name, event.target.value))} />
    </div>
  }

  return <>
    <section className="suites-section" aria-label="基本信息">
      <h3>基本信息</h3>
      <div className="suites-field-grid">
        <label>Suite ID<input className="dock-form__input" value={editor.id} disabled={editing} required
          pattern="[a-zA-Z0-9_\-]+" aria-describedby="suite-harness-note"
          onChange={event => onChange({ ...editor, id: event.target.value })} /></label>
        {fields && <label>Suite 名称<input className="dock-form__input" value={fields.name} required
          onChange={event => onChange({ ...editor, fields: { ...fields, name: event.target.value } })} /></label>}
        {harness && <div>
          <label htmlFor="suite-harness">适用宿主</label>
          <select id="suite-harness" className="dock-form__input" disabled={editing} value={harness}
            aria-describedby="suite-harness-note" onChange={event => {
              const next = event.target.value
              if (fields && (next === 'omp' || next === 'pi')) onChange({ ...editor, fields: { ...fields, harness: next } })
            }}>
            <option value="omp">OMP</option><option value="pi">Pi</option>
          </select>
        </div>}
      </div>
      <p className="suites-guidance" id="suite-harness-note">ID 只能包含英文字母、数字、连字符和下划线。保存后不可更改 ID 和宿主，名称可修改、可重复。</p>
      {fields?.harness === 'pi' && <label className="suites-choice">
        <input type="checkbox" checked={fields.codemode === 'only'} onChange={event => onChange({ ...editor,
          fields: { ...fields, codemode: event.target.checked ? 'only' : 'on' } })} />Codemode only
      </label>}
      {!fields && <>
        <p className="scope-note">请修复原文。目录名就是 ID，不要在 suite.json 中填写 ID。Pi 还需设置 codemode 为 on 或 only。</p>
        {jsonEditor('suite.json')}
      </>}
    </section>
    {fields && <section className="suites-section" aria-label="资源路径">
      <h3>资源路径</h3>
      <p className="suites-guidance" id="suite-path-note">每行一个路径。相对路径基于当前 Suite 目录，也可使用本机配置变量。仅 skill 路径可用 <code>{'${cwd}'}</code> 表示本次发起或恢复的工作目录，入口不存在时跳过。skill 可填目录或 SKILL.md；Pi 递归查找，OMP 只检查当前目录和直接子目录。留空不加载 skill。</p>
      <div className="suites-path-grid">
        <label>skill 路径<textarea className="dock-form__input" rows={4} spellCheck={false} aria-describedby="suite-path-note"
          value={fields.skills} onChange={event => onChange({ ...editor, fields: { ...fields, skills: event.target.value } })} /></label>
        <label>extension 路径<textarea className="dock-form__input" rows={4} spellCheck={false} aria-describedby="suite-path-note suite-extension-note"
          value={fields.extensions} onChange={event => onChange({ ...editor, fields: { ...fields, extensions: event.target.value } })} /></label>
      </div>
      <p className="scope-note" id="suite-extension-note">{harnessLabels[fields.harness]} extension 填写源入口文件{fields.harness === 'omp' && '或原生 extension 目录'}。</p>
      {fields.harness === 'pi' && <label>Prompt templates<textarea className="dock-form__input" rows={3} spellCheck={false} aria-describedby="suite-path-note"
        value={fields.prompts} onChange={event => onChange({ ...editor, fields: { ...fields, prompts: event.target.value } })} /></label>}
    </section>}
    <section className="suites-section" aria-label="原生配置">
      <h3>原生配置</h3>
      <p className="suites-guidance">可选，填写完整 JSON。保存时保留原文，清空后保存会删除对应文件。{harness !== 'pi' && 'LSP、DAP 仅适用于 OMP，配置不表示服务已安装或可用。'}</p>
      {visibleNativeFiles(editor).map(jsonEditor)}
    </section>
  </>
}
