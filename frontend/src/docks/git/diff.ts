/** 只比较后端已判定可读的文本，不解析 HTML。 */
export type DiffLineKind = 'context' | 'removed' | 'added'

/** 行号从完整文本开始计数，null 表示该侧没有这一行。 */
export type DiffRow = {
  kind: DiffLineKind
  oldNumber: number | null
  newNumber: number | null
  text: string
  change?: { start: number; end: number }
}

/** Windows 工作树的 CRLF 与 Git 对象的 LF 等价；末尾换行不额外产生一行。 */
export function splitLines(text: string): string[] {
  if (text === '') return []
  const lines = text.replace(/\r\n/g, '\n').split('\n')
  if (lines[lines.length - 1] === '') lines.pop()
  return lines
}

const MAX_LCS_CELLS = 4_000_000

/** 去掉公共前后缀，再求中间的最长公共子序列。大范围重写保留两侧全部行。 */
export function diffRows(oldText: string, newText: string): DiffRow[] {
  const oldLines = splitLines(oldText)
  const newLines = splitLines(newText)
  const result: DiffRow[] = []
  let left = 0
  let right = 0
  function emit(kind: DiffLineKind) {
    result.push({
      kind,
      text: kind === 'added' ? newLines[right] : oldLines[left],
      oldNumber: kind === 'added' ? null : ++left,
      newNumber: kind === 'removed' ? null : ++right,
    })
  }

  while (left < oldLines.length && oldLines[left] === newLines[right]) emit('context')
  const start = left
  let oldEnd = oldLines.length
  let newEnd = newLines.length
  while (oldEnd > start && newEnd > start && oldLines[oldEnd - 1] === newLines[newEnd - 1]) {
    oldEnd--
    newEnd--
  }

  const rows = oldEnd - start
  const columns = newEnd - start
  if (rows && columns && rows * columns <= MAX_LCS_CELLS) {
    const width = columns + 1
    const table = new Uint32Array((rows + 1) * width)
    for (let row = rows - 1; row >= 0; row--) {
      for (let column = columns - 1; column >= 0; column--) {
        const cell = row * width + column
        table[cell] = oldLines[start + row] === newLines[start + column]
          ? table[cell + width + 1] + 1 : Math.max(table[cell + width], table[cell + 1])
      }
    }
    while (left < oldEnd && right < newEnd) {
      const cell = (left - start) * width + right - start
      if (oldLines[left] === newLines[right]) emit('context')
      else emit(table[cell + width] >= table[cell + 1] ? 'removed' : 'added')
    }
  }
  // 不把整份新文件作为展开参数传递：短行很多时会超出 JS 参数上限。
  while (left < oldEnd) emit('removed')
  while (right < newEnd) emit('added')
  while (left < oldLines.length) emit('context')
  return result
}

type Segment =
  | { start: number; kind: 'context'; hidden: boolean; rows: DiffRow[] }
  | { start: number; kind: 'change'; removed: DiffRow[]; added: DiffRow[] }

/** 只扫描共同前后缀，不再对每对修改行建立字符级 LCS 表。边界不拆开代理对。 */
function markChange(old: DiffRow, next: DiffRow) {
  const a = old.text
  const b = next.text
  let start = 0
  let endA = a.length
  let endB = b.length
  while (start < endA && a[start] === b[start]) start++
  if (start && /[\uD800-\uDBFF]/.test(a[start - 1])) start--
  while (endA > start && endB > start && a[endA - 1] === b[endB - 1]) {
    endA--
    endB--
  }
  if (endA < a.length && /[\uDC00-\uDFFF]/.test(a[endA])) {
    endA++
    endB++
  }
  if (start === 0 && endA === a.length) return
  if (endA > start) old.change = { start, end: endA }
  if (endB > start) next.change = { start, end: endB }
}

export type Review = {
  segments: Segment[]
  changes: number
  addedCount: number
  removedCount: number
  digits: number
}

/** 并排、统一、行内标记和导航共用同一批连续差异；折叠只影响上下文。 */
export function diffReview(oldText: string, newText: string): Review {
  const rows = diffRows(oldText, newText)
  const segments: Segment[] = []
  let addedCount = 0
  let removedCount = 0
  let changes = 0
  function context(start: number, end: number, hidden: boolean) {
    if (end > start) segments.push({ kind: 'context', start, hidden, rows: rows.slice(start, end) })
  }
  for (let i = 0; i < rows.length;) {
    const start = i
    if (rows[i].kind === 'context') {
      while (i < rows.length && rows[i].kind === 'context') i++
      if (i - start === rows.length) break
      const from = start === 0 ? start : start + 3
      const to = i === rows.length ? i : i - 3
      if (from < to) {
        context(start, from, false)
        context(from, to, true)
        context(to, i, false)
      } else context(start, i, false)
      continue
    }
    const removed: DiffRow[] = []
    const added: DiffRow[] = []
    while (i < rows.length && rows[i].kind !== 'context') {
      const row = rows[i++]
      if (row.kind === 'removed') removed.push(row)
      else added.push(row)
    }
    for (let j = 0; j < removed.length && j < added.length; j++) markChange(removed[j], added[j])
    segments.push({ kind: 'change', start, removed, added })
    addedCount += added.length
    removedCount += removed.length
    changes++
  }
  const longestSide = rows.length - Math.min(addedCount, removedCount)
  return { segments, changes, addedCount, removedCount, digits: String(longestSide).length }
}
