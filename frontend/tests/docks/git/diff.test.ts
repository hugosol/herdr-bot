// @vitest-environment node
import { describe, expect, it } from 'vitest'

import { diffReview, diffRows, splitLines } from '../../../src/docks/git/diff'

describe('diff 行结束符', () => {
  it('CRLF 与 LF 的相同内容不产生行级差异', () => {
    expect(splitLines('alpha\r\nbeta\r\n')).toEqual(['alpha', 'beta'])
    expect(diffRows('alpha\r\nbeta\r\n', 'alpha\nbeta\n')).toEqual([
      { kind: 'context', text: 'alpha', oldNumber: 1, newNumber: 1 },
      { kind: 'context', text: 'beta', oldNumber: 2, newNumber: 2 },
    ])
  })

  it('CRLF 文件中真实的局部修改仍只标记该处', () => {
    expect(diffRows('alpha\r\nold\r\nomega\r\n', 'alpha\r\nnew\r\nomega\r\n')).toEqual([
      { kind: 'context', text: 'alpha', oldNumber: 1, newNumber: 1 },
      { kind: 'removed', text: 'old', oldNumber: 2, newNumber: null },
      { kind: 'added', text: 'new', oldNumber: null, newNumber: 2 },
      { kind: 'context', text: 'omega', oldNumber: 3, newNumber: 3 },
    ])
  })
})

it('整篇新增的短行数量超过函数参数上限时仍保留全部行号', () => {
  const rows = diffRows('', 'a\n'.repeat(140_000))
  expect(rows.at(-1)).toEqual({ kind: 'added', text: 'a', oldNumber: null, newNumber: 140_000 })
})

it('行内标记不拆开共享高位或低位代理的 Unicode 字符', () => {
  const { segments } = diffReview('x\u{20000}y\nx\u{20000}y', 'x\u{20001}y\nx\u{20400}y')
  expect(segments[0]).toMatchObject({
    kind: 'change',
    removed: [{ change: { start: 1, end: 3 } }, { change: { start: 1, end: 3 } }],
    added: [{ change: { start: 1, end: 3 } }, { change: { start: 1, end: 3 } }],
  })
})
