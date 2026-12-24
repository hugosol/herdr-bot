import { act, render, screen, waitFor } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'

import { CodePreview } from '../../src/docks/browser/CodePreview'

describe('Dock 文件浏览视图的只读源码', () => {
  it('按扩展名高亮 TSX，行号不混入可复制的原文，标签不会变成网页元素', async () => {
    const content = 'const Label = () => (\r\n\t<strong>标题</strong>\r\n)\r\n'
    const { container } = render(<CodePreview path="src/Label.TSX" content={content} />)
    const text = screen.getByTestId('file-text')
    expect(text.textContent).toBe(content)
    await act(() => vi.dynamicImportSettled())
    await waitFor(() => expect(text.querySelector('.token.keyword')).toHaveTextContent('const'))
    expect(text.querySelector('.token.tag')).toBeInTheDocument()
    expect(text.querySelector('strong')).toBeNull()
    expect(text.textContent).toBe(content)
    expect(container.querySelector('[aria-hidden="true"]')?.textContent).toBe('1\n2\n3\n4')
  })

  it('HTML 作为源码高亮时不会实例化原文中的元素', async () => {
    const content = '<iframe srcdoc="<script>alert(1)</script>"></iframe>'
    render(<CodePreview path="document.html" content={content} />)
    const text = screen.getByTestId('file-text')
    await act(() => vi.dynamicImportSettled())
    await waitFor(() => expect(text.querySelector('.token.tag')).toBeInTheDocument())
    expect(text.querySelector('iframe, script')).toBeNull()
    expect(text.textContent).toBe(content)
  })

  it('从 Rust 切到无扩展名文件时不沿用高亮，空行仍计入行号', async () => {
    const { container, rerender } = render(<CodePreview path="main.rs" content="fn main() {}" />)
    const text = screen.getByTestId('file-text')
    await act(() => vi.dynamicImportSettled())
    await waitFor(() => expect(text.querySelector('.token.keyword')).toHaveTextContent('fn'))
    const content = 'fn example() {}\n\n<script>alert(1)</script>'
    rerender(<CodePreview path="src.rs/README" content={content} />)
    expect(text.textContent).toBe(content)
    expect(text.querySelector('script, .token')).toBeNull()
    expect(container.querySelector('[aria-hidden="true"]')?.textContent).toBe('1\n2\n3')
  })

  it('大文件和单行压缩代码不分词，仍完整展示原文和行号', async () => {
    const { container, rerender } = render(<CodePreview path="app.js" content="const x = 1" />)
    const text = screen.getByTestId('file-text')
    await act(() => vi.dynamicImportSettled())
    await waitFor(() => expect(text.querySelector('.token.keyword')).toHaveTextContent('const'))
    const files = [
      { content: `const s = "${'x'.repeat(5000)}"`, lastLine: '1' },
      { content: 'const n = 1;\n'.repeat(3000), lastLine: '3001' },
      { content: `const s = "${'x'.repeat(100)}";\n`.repeat(800), lastLine: '801' },
    ]
    for (const { content, lastLine } of files) {
      rerender(<CodePreview path="app.js" content={content} />)
      expect(text.querySelector('.token')).toBeNull()
      expect(text.textContent).toBe(content)
      expect(container.querySelector('[aria-hidden="true"]')?.textContent?.split('\n').at(-1)).toBe(lastLine)
    }
  })
})
