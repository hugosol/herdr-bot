/// <reference types="react-syntax-highlighter" />
/// <reference types="vite/client" />

import { lazy, memo, Suspense, type ComponentType } from 'react'

import './codePreview.css'

type Source = { content: string }

function PlainCode({ content }: Source) {
  return <pre><code>{content}</code></pre>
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
      default: ({ content }: Source) => (
        <PrismLight language={name} useInlineStyles={false}>{content}</PrismLight>
      ),
    }
  }, () => ({ default: PlainCode })))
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
language('markup', ['xml', 'svg'], () => import('react-syntax-highlighter/dist/esm/languages/prism/markup'))
language('sql', ['sql'], () => import('react-syntax-highlighter/dist/esm/languages/prism/sql'))
language('go', ['go'], () => import('react-syntax-highlighter/dist/esm/languages/prism/go'))
language('java', ['java'], () => import('react-syntax-highlighter/dist/esm/languages/prism/java'))
language('c', ['c', 'h'], () => import('react-syntax-highlighter/dist/esm/languages/prism/c'))
language('cpp', ['cpp', 'cc', 'cxx', 'hpp'], () => import('react-syntax-highlighter/dist/esm/languages/prism/cpp'))

// 限制同步分词与 token 节点的成本；压缩后的单行文件也可能很昂贵。
const MAX_HIGHLIGHT_CHARS = 64 * 1024
const MAX_HIGHLIGHT_LINES = 2000
const MAX_LINE_CHARS = 2048

export const CodePreview = memo(function CodePreview({ path, content }: Source & { path: string }) {
  const numbers = [1]
  let start = 0
  let longest = 0
  for (let i = 0; i < content.length; i++) {
    if (content[i] !== '\n' && content[i] !== '\r') continue
    numbers.push(numbers.length + 1)
    longest = Math.max(longest, i - start)
    if (content[i] === '\r' && content[i + 1] === '\n') i++
    start = i + 1
  }
  longest = Math.max(longest, content.length - start)
  const extension = /\.([^.\\/]+)$/.exec(path)?.[1].toLowerCase()
  const Highlight = extension && content.length <= MAX_HIGHLIGHT_CHARS &&
    numbers.length <= MAX_HIGHLIGHT_LINES && longest <= MAX_LINE_CHARS && languages.get(extension)

  // 行号独占一个不可选的文本节点，避免分割原文或给大文件逐行创建 DOM。
  const plain = <PlainCode content={content} />
  return (
    <div className="dock-code">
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
