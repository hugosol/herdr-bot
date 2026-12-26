/// <reference types="react-syntax-highlighter" />
/// <reference types="vite/client" />

import { lazy, memo, Suspense, type ComponentType, type ReactNode } from 'react'

import './codePreview.css'

export type CodeRows = rendererNode[] | undefined
type RenderLines = (rows: CodeRows) => ReactNode
type Source = { content: string; renderLines?: RenderLines }

function PlainCode({ content, renderLines }: Source) {
  return renderLines ? renderLines(undefined) : <pre><code>{content}</code></pre>
}

function ChildrenOnly({ children }: { children: ReactNode }) {
  return children
}

const languages = new Map<string, ComponentType<Source>>()

// 仅在首次打开对应源码时加载 PrismLight 和这一门语法，不引入全量语言索引。
function language(name: string, extensions: string[], load: () => Promise<{ default: unknown }>) {
  const Highlight = lazy(() => Promise.all([
    import('react-syntax-highlighter/dist/esm/prism-light'),
    load(),
  ]).then(([{ default: PrismLight }, grammar]) => {
    PrismLight.registerLanguage(name, grammar.default)
    return {
      default: ({ content, renderLines }: Source) => renderLines ? (
        <PrismLight language={name} useInlineStyles={false} wrapLines PreTag={ChildrenOnly} CodeTag={ChildrenOnly}
          renderer={({ rows }) => renderLines(rows)}>{content}</PrismLight>
      ) : (
        <PrismLight language={name} useInlineStyles={false}>{content}</PrismLight>
      ),
    }
  }, () => ({ default: PlainCode })))
  languages.set(name, Highlight)
  for (const extension of extensions) languages.set(extension, Highlight)
}

language('rust', ['rs'], () => import('react-syntax-highlighter/dist/esm/languages/prism/rust'))
language('typescript', ['ts', 'mts', 'cts'], () => import('react-syntax-highlighter/dist/esm/languages/prism/typescript'))
language('tsx', ['tsx'], () => import('react-syntax-highlighter/dist/esm/languages/prism/tsx'))
language('javascript', ['js', 'mjs', 'cjs'], () => import('react-syntax-highlighter/dist/esm/languages/prism/javascript'))
language('jsx', ['jsx'], () => import('react-syntax-highlighter/dist/esm/languages/prism/jsx'))
language('python', ['py', 'pyi', 'pyw'], () => import('react-syntax-highlighter/dist/esm/languages/prism/python'))
language('css', ['css'], () => import('react-syntax-highlighter/dist/esm/languages/prism/css'))
language('json', ['json', 'jsonc', 'jsonl'], () => import('react-syntax-highlighter/dist/esm/languages/prism/json'))
language('yaml', ['yaml', 'yml'], () => import('react-syntax-highlighter/dist/esm/languages/prism/yaml'))
language('toml', ['toml'], () => import('react-syntax-highlighter/dist/esm/languages/prism/toml'))
language('markdown', ['md', 'markdown'], () => import('react-syntax-highlighter/dist/esm/languages/prism/markdown'))
language('bash', ['sh', 'bash', 'bashrc', 'zsh', 'zshrc'], () => import('react-syntax-highlighter/dist/esm/languages/prism/bash'))
language('powershell', ['ps1', 'psm1', 'psd1'], () => import('react-syntax-highlighter/dist/esm/languages/prism/powershell'))
language('batch', ['bat', 'cmd'], () => import('react-syntax-highlighter/dist/esm/languages/prism/batch'))
language('markup', ['xml', 'svg', 'html', 'htm'], () => import('react-syntax-highlighter/dist/esm/languages/prism/markup'))
language('sql', ['sql'], () => import('react-syntax-highlighter/dist/esm/languages/prism/sql'))
language('go', ['go'], () => import('react-syntax-highlighter/dist/esm/languages/prism/go'))
language('java', ['java'], () => import('react-syntax-highlighter/dist/esm/languages/prism/java'))
language('c', ['c', 'h'], () => import('react-syntax-highlighter/dist/esm/languages/prism/c'))
language('cpp', ['cpp', 'cc', 'cxx', 'hpp'], () => import('react-syntax-highlighter/dist/esm/languages/prism/cpp'))

// 限制同步分词与 token 节点的成本；压缩后的单行文件也可能很昂贵。
const MAX_HIGHLIGHT_CHARS = 64 * 1024
const MAX_HIGHLIGHT_LINES = 2000
const MAX_LINE_CHARS = 2048

function fileExtension(path: string) {
  return /\.([^.\\/]+)$/.exec(path)?.[1]
}

function sourceLanguage(language: string | undefined, content: string, numbers?: number[]) {
  const Highlight = language && content.length <= MAX_HIGHLIGHT_CHARS && languages.get(language.toLowerCase())
  if (!numbers && !Highlight) return
  let lines = 1
  let start = 0
  let longest = 0
  for (let i = 0; i < content.length; i++) {
    if (content[i] !== '\n' && content[i] !== '\r') continue
    lines++
    numbers?.push(lines)
    longest = Math.max(longest, i - start)
    if (content[i] === '\r' && content[i + 1] === '\n') i++
    start = i + 1
  }
  longest = Math.max(longest, content.length - start)
  if (lines <= MAX_HIGHLIGHT_LINES && longest <= MAX_LINE_CHARS) return Highlight
}

export function HighlightedCode({ language, content }: { language: string; content: string }) {
  const Highlight = sourceLanguage(language, content)
  const plain = <PlainCode content={content} />
  return Highlight ? <Suspense fallback={plain}><Highlight content={content} /></Suspense> : plain
}

type CodeFile = { path: string; content: string }

/** 按完整源文件分词，以便折叠后的代码仍具有正确的多行注释等语境。 */
export function HighlightedLines({ path, content, children }: CodeFile & { children: RenderLines }) {
  const Highlight = content && sourceLanguage(fileExtension(path), content)
  if (!Highlight) return children(undefined)
  return (
    <Suspense key={path} fallback={<PlainCode content={content} renderLines={children} />}>
      <Highlight content={content} renderLines={children} />
    </Suspense>
  )
}

export const CodePreview = memo(function CodePreview({ path, content }: CodeFile) {
  const numbers = [1]
  const Highlight = sourceLanguage(fileExtension(path), content, numbers)

  // 行号独占一个不可选的文本节点，避免分割原文或给大文件逐行创建 DOM。
  const plain = <PlainCode content={content} />
  return (
    <div className="dock-code dock-syntax">
      <span className="dock-code__gutter" aria-hidden="true">{numbers.join('\n')}</span>
      <div data-testid="file-text">
        {Highlight ? (
          <Suspense key={path} fallback={plain}>
            <Highlight content={content} />
          </Suspense>
        ) : plain}
      </div>
    </div>
  )
})
