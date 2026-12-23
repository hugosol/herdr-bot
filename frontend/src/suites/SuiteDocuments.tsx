import { useId, useMemo, useRef, useState } from 'react'
import Markdown, { type Components } from 'react-markdown'
import remarkGfm from 'remark-gfm'
import { NierButton } from '../app/NierButton'
import { CodePreview } from '../docks/browser/CodePreview'
import './suiteDocuments.css'

// 保留原始字面量，格式化不能改变大整数、转义、重复键或键的顺序。末项捕获非法字符。
const jsonTokens = /("(?:[^"\\\x00-\x1f]|\\(?:["\\/bfnrt]|u[\da-fA-F]{4}))*"|-?(?:0|[1-9]\d*)(?:\.\d+)?(?:[eE][+-]?\d+)?|true|false|null|[{}[\],:])|[^ \t\r\n]/g

// 不依赖各浏览器 SyntaxError 的语言和位置格式。只做语法定位，不解释宿主字段。
function jsonProblem(text: string) {
  if (!text) return
  function problem(offset: number, reason: string) {
    const before = text.slice(0, offset)
    return { offset, reason, line: before.split('\n').length, column: offset - before.lastIndexOf('\n') }
  }

  const closers: string[] = []
  let expect: 'key' | 'colon' | 'value' | 'separator' = 'value'
  let justOpened = false
  for (const match of text.matchAll(jsonTokens)) {
    const token = match[1]
    const close = closers.at(-1)
    if (!token) return problem(match.index, '请检查字符或字符串转义')
    if (token === close && (justOpened || expect === 'separator')) {
      closers.pop()
      expect = 'separator'
    } else if (expect === 'separator') {
      if (!close) return problem(match.index, '根值之后有多余内容')
      if (token !== ',') return problem(match.index, `应为 , 或 ${close}`)
      expect = close === '}' ? 'key' : 'value'
    } else if (expect === 'key') {
      if (token[0] !== '"') return problem(match.index, '属性名应使用双引号')
      expect = 'colon'
    } else if (expect === 'colon') {
      if (token !== ':') return problem(match.index, '属性名后应为 :')
      expect = 'value'
    } else if (token === '{' || token === '[') {
      closers.push(token === '{' ? '}' : ']')
      expect = token === '{' ? 'key' : 'value'
    } else {
      if ('}],:'.includes(token)) return problem(match.index, '此处缺少值')
      expect = 'separator'
    }
    justOpened = token === '{' || token === '['
  }
  if (closers.length || expect !== 'separator') return problem(text.length, '内容不完整')
}

function formatJson(text: string, newline: string) {
  let output = ''
  let depth = 0
  let previous = ''
  for (const [token] of text.matchAll(jsonTokens)) {
    const closing = token === '}' || token === ']'
    const opened = previous === '{' || previous === '['
    if (closing) depth--
    if (previous === ',' || opened !== closing) output += newline + '  '.repeat(depth)
    if (previous === ':') output += ' '
    output += token
    if (token === '{' || token === '[') depth++
    previous = token
  }
  return text.endsWith('\n') ? output + newline : output
}

type EditorProps = { name: string; value: string; onChange: (text: string) => void }

export function JsonEditor({ name, value, onChange }: EditorProps) {
  const id = useId()
  const input = useRef<HTMLTextAreaElement>(null)
  const mirror = useRef<HTMLDivElement>(null)
  // textarea 的选区和换行始终按 LF 计数，回写时沿用原文件的换行符。
  const newline = value.match(/\r\n?|\n/)?.[0] ?? '\n'
  const text = value.includes('\r') ? value.replace(/\r\n?/g, '\n') : value
  const issue = useMemo(() => jsonProblem(text), [text])

  function locate() {
    const field = input.current!
    if (!issue) return
    field.setSelectionRange(issue.offset, issue.offset + 1)
    field.focus()
    const height = parseFloat(getComputedStyle(field).lineHeight)
    field.scrollTop = (issue.line - 0.5) * height - field.clientHeight / 2
  }

  return <div className="suite-json">
    <div className="suite-json__tools">
      <label htmlFor={id}>{name}</label>
      <NierButton variant="quiet" disabled={!text || !!issue} onClick={() => onChange(formatJson(text, newline))}>
        格式化 JSON
      </NierButton>
    </div>
    <div className="suite-json__field">
      <div className="suite-json__mirror" aria-hidden="true" ref={mirror}>
        <CodePreview path={name} content={text} />
      </div>
      <textarea ref={input} id={id} value={text} wrap="off" spellCheck={false} autoCapitalize="off" autoCorrect="off"
        autoComplete="off" aria-invalid={!!issue} aria-describedby={issue ? `${id}-issue` : undefined}
        onChange={event => onChange(newline === '\n' ? event.currentTarget.value : event.currentTarget.value.replaceAll('\n', newline))}
        onScroll={({ currentTarget }) => {
          mirror.current!.style.setProperty('--source-left', `${-currentTarget.scrollLeft}px`)
          mirror.current!.style.setProperty('--source-top', `${-currentTarget.scrollTop}px`)
        }} />
    </div>
    {issue && <div className="suite-json__issue">
      <span id={`${id}-issue`} role="status">JSON 语法错误：第 {issue.line} 行，第 {issue.column} 列，{issue.reason}。</span>
      <NierButton variant="danger" onClick={locate}>定位错误</NierButton>
    </div>}
  </div>
}

const markdownComponents: Components = {
  h1: 'h3', h2: 'h4', h3: 'h5', h4: 'h6',
  table: ({ children }) => <div className="suite-setup__table"><table>{children}</table></div>,
  img: ({ alt }) => alt,
  a: ({ href, children }) => href && /^https?:\/\//i.test(href)
    ? <a href={href} target="_blank" rel="noopener noreferrer">{children}</a>
    : children,
}

const setupNames = ['setup.toml', 'setup.md'] as const
type SetupName = typeof setupNames[number]

export function SetupDocuments({ files }: { files: Partial<Record<SetupName, string>> }) {
  const id = useId()
  const [selected, select] = useState<SetupName>('setup.toml')
  const names = setupNames.filter(name => files[name] !== undefined)
  if (!names.length) return <p className="suite-setup__empty">此 Suite 未提供 setup.toml 或 setup.md。</p>
  const current = names.includes(selected) ? selected : names[0]
  const text = files[current]!

  return <div className="suite-setup">
    <div className="suite-setup__bar">
      <div role="tablist" aria-label="配置说明文件">
        {names.map((name, index) => <NierButton key={name} variant="quiet" role="tab" id={`${id}-${name}`}
          aria-selected={name === current} aria-controls={`${id}-panel`} tabIndex={name === current ? 0 : -1}
          onClick={() => select(name)} onKeyDown={event => {
            const next = event.key === 'Home' ? 0 : event.key === 'End' ? names.length - 1
              : event.key === 'ArrowRight' ? (index + 1) % names.length
              : event.key === 'ArrowLeft' ? (index + names.length - 1) % names.length : undefined
            if (next === undefined) return
            event.preventDefault()
            select(names[next])
            document.getElementById(`${id}-${names[next]}`)?.focus()
          }}>{name}</NierButton>)}
      </div>
      <span>只读</span>
    </div>
    <div key={current} id={`${id}-panel`} role="tabpanel" aria-labelledby={`${id}-${current}`} tabIndex={0}>
      {!text ? <p className="suite-setup__empty">{current} 为空。</p>
        : current === 'setup.toml' ? <CodePreview path={current} content={text} />
        : <article className="suite-setup__markdown"><Markdown skipHtml remarkPlugins={[remarkGfm]} components={markdownComponents}>{text}</Markdown></article>}
    </div>
  </div>
}
