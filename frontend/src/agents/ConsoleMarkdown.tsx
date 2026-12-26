import { createContext, memo, type ReactNode, useContext, useEffect, useId, useRef, useState } from 'react'
import Markdown, { type Components, type ExtraProps } from 'react-markdown'
import remarkGfm from 'remark-gfm'
import { copy } from '../app/copy'
import { NierButton } from '../app/NierButton'
import { HighlightedCode } from '../docks/browser/CodePreview'

const Source = createContext('')

function CopyBlock({ label, read }: { label: string; read: () => string }) {
  const [result, setResult] = useState('')
  const timer = useRef<number | undefined>(undefined)
  useEffect(() => () => window.clearTimeout(timer.current), [])
  async function onCopy() {
    try {
      await copy(read())
      setResult('已复制')
    } catch {
      setResult('复制失败')
    }
    window.clearTimeout(timer.current)
    timer.current = window.setTimeout(() => setResult(''), 1800)
  }
  return <NierButton variant="quiet" className="console-block-copy" onClick={onCopy} aria-label={label}>
    <span role="status">{result || label}</span>
  </NierButton>
}

function Block({ node, children, code, language }: ExtraProps & { children: ReactNode; code?: string; language?: string }) {
  const source = useContext(Source)
  const start = node?.position?.start.offset
  const end = node?.position?.end.offset
  const outer = source && start !== undefined && end !== undefined
  if (!outer && code === undefined) return children
  return <div className="console-block" data-kind={node?.tagName}>
    <div className="console-block-bar">
      {code !== undefined && <span>{language || 'text'}</span>}
      {outer && <CopyBlock label={code === undefined ? '复制 Markdown' : '复制代码'}
        read={() => code ?? source.slice(start, end)} />}
    </div>
    <Source value="">{children}</Source>
  </div>
}

const components: Components = {
  h1: 'h3', h2: 'h3',
  a: ({ node, href, ...props }) => /^(?:https?:)?\/\//i.test(href ?? '')
    ? <a {...props} href={href} target="_blank" rel="noopener noreferrer" />
    : <a {...props} href={href} />,
  ul: ({ node, ...props }) => <Block node={node}><ul {...props} /></Block>,
  ol: ({ node, ...props }) => <Block node={node}><ol {...props} /></Block>,
  blockquote: ({ node, ...props }) => <Block node={node}><blockquote {...props} /></Block>,
  table: ({ node, ...props }) => <Block node={node}>
    <div className="console-table-scroll"><table {...props} /></div>
  </Block>,
  pre: ({ node, children }) => {
    const code = node?.children[0]
    if (code?.type !== 'element') return <pre>{children}</pre>
    const text = code.children[0]
    const language = String(code.properties.className ?? '').replace(/^language-/, '')
    const content = text?.type === 'text' ? text.value.replace(/\n$/, '') : ''
    return <Block node={node} code={content} language={language}>
      <HighlightedCode language={language} content={content} />
    </Block>
  },
}

export const ConsoleMarkdown = memo(function ConsoleMarkdown({ text }: { text: string }) {
  const id = useId()
  return <div className="console-markdown dock-syntax">
    <Source value={text}>
      <Markdown skipHtml remarkPlugins={[remarkGfm]} components={components}
        remarkRehypeOptions={{ clobberPrefix: `${id}-`, footnoteLabel: '脚注', footnoteBackLabel: '返回正文' }}>
        {text}
      </Markdown>
    </Source>
  </div>
})
