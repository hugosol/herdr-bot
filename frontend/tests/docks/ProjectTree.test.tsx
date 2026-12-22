import { useRef, useState, type ComponentProps } from 'react'
import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import type { BrowseEntry } from '../../src/controllers/dockBrowserController'
import type { GitChange } from '../../src/controllers/dockGitController'
import { ChangeTree } from '../../src/docks/browser/ChangeTree'
import { ProjectTree } from '../../src/docks/browser/ProjectTree'

const entries = new Map<string, BrowseEntry[]>([
  ['', [
    { kind: 'directory', path: 'src', name: 'src' },
    { kind: 'directory', path: 'old', name: 'old' },
    { kind: 'directory', path: 'older', name: 'older' },
    { kind: 'directory', path: 'deleted', name: 'deleted' },
    { kind: 'file', path: 'ReadDoc.md', name: 'ReadDoc.md' },
    { kind: 'link', path: 'rd-link', name: 'rd-link' },
  ]],
  ['src', [{ kind: 'directory', path: 'src/ui', name: 'ui' }]],
  ['src/ui', [
    { kind: 'file', path: 'src/ui/Rd.ts', name: 'Rd.ts' },
    { kind: 'file', path: 'src/ui/Reader.ts', name: 'Reader.ts' },
  ]],
  ['old', []],
  ['older', []],
  ['deleted', []],
])

function Tree({ onSelect, onPin, changes = [] }: Partial<ComponentProps<typeof ProjectTree>>) {
  const [expanded, setExpanded] = useState(new Set<string>())
  const [selectedPath, setSelectedPath] = useState<string | null>(null)
  return <ProjectTree entries={entries} directoryErrors={new Map()} ignoredHidden={false} expanded={expanded}
    onExpanded={setExpanded} selectedPath={selectedPath} changes={changes} narrow={false} reveal={0}
    onCollapse={vi.fn()} onPin={onPin ?? vi.fn()} onSelect={path => { setSelectedPath(path); onSelect?.(path) }} />
}

describe('文件浏览视图的 Project 树', () => {
  it('按文件名匹配，连续匹配优先；键盘选择模糊结果后展开祖先，折叠不清除选中', async () => {
    const user = userEvent.setup()
    const onSelect = vi.fn()
    render(<Tree onSelect={onSelect} />)
    await user.click(screen.getByRole('button', { name: '搜索文件' }))
    const search = screen.getByRole('combobox', { name: '搜索文件名' })
    expect(search).toHaveFocus()
    await user.type(search, 'SRC')
    expect(screen.queryByRole('option')).toBeNull()
    await user.clear(search)
    await user.type(search, 'rD')
    expect(screen.getByRole('option', { selected: true })).toHaveTextContent('src/ui/Rd.ts')
    expect(screen.queryByRole('option', { name: 'rd-link' })).toBeNull()
    await user.keyboard('{ArrowDown}{ArrowDown}{Enter}')
    expect(screen.getByTestId('entry:src/ui/Reader.ts')).toHaveAttribute('aria-current', 'true')
    await user.click(screen.getByRole('button', { name: '折叠全部' }))
    expect(screen.queryByTestId('entry:src/ui/Reader.ts')).toBeNull()
    await user.click(screen.getByRole('button', { name: '定位当前文件' }))
    expect(screen.getByTestId('entry:src/ui/Reader.ts')).toHaveAttribute('aria-current', 'true')
    expect(onSelect).toHaveBeenCalledExactlyOnceWith('src/ui/Reader.ts')
  })

  it('取消搜索后保留已展开的目录，双击文件只发起一次选择并固定一次', async () => {
    const user = userEvent.setup()
    const onSelect = vi.fn()
    const onPin = vi.fn()
    render(<Tree onPin={onPin} onSelect={onSelect} />)
    await user.click(screen.getByTestId('entry:src'))
    const search = screen.getByRole('button', { name: '搜索文件' })
    await user.click(search)
    await user.keyboard('doc{Escape}')
    expect(search).toHaveFocus()
    await user.click(screen.getByTestId('entry:src/ui'))
    await user.dblClick(screen.getByTestId('entry:src/ui/Rd.ts'))
    expect(onSelect).toHaveBeenCalledExactlyOnceWith('src/ui/Rd.ts')
    expect(onPin).toHaveBeenCalledExactlyOnceWith('src/ui/Rd.ts')
  })

  it('重命名旧路径与已删除文件只上溯真实祖先，同路径重新新增时优先显示新增', async () => {
    const user = userEvent.setup()
    render(<Tree changes={[
      { kind: 'renamed', oldPath: 'old/docs/read.md', path: 'ReadDoc.md' },
      { kind: 'deleted', path: 'src/ui/gone.ts' },
      { kind: 'deleted', path: 'deleted/gone.txt' },
      { kind: 'added', path: 'src/ui/Rd.ts' },
      { kind: 'deleted', path: 'src/ui/Rd.ts' },
    ]} />)
    expect(screen.getByTestId('entry:old')).toHaveAttribute('data-change', 'directory')
    expect(screen.getByTestId('entry:older')).not.toHaveAttribute('data-change')
    expect(screen.getByTestId('entry:deleted')).toHaveAttribute('data-change', 'directory')
    await user.click(screen.getByTestId('entry:src'))
    expect(screen.getByTestId('entry:src/ui')).toHaveAttribute('data-change', 'directory')
    await user.click(screen.getByTestId('entry:src/ui'))
    expect(screen.queryByTestId('entry:src/ui/gone.ts')).toBeNull()
    expect(screen.getByTestId('entry:src/ui/Rd.ts')).toHaveAccessibleName('Rd.ts：新增')
  })
})

function Changes({ changes, onSelect }: Pick<ComponentProps<typeof ChangeTree>, 'changes' | 'onSelect'>) {
  const [collapsed, setCollapsed] = useState(new Set<string>())
  const [selected, setSelected] = useState<GitChange | null>(null)
  const [display, setDisplay] = useState<'tree' | 'list'>('tree')
  const scrollRef = useRef<HTMLDivElement>(null)
  return <ChangeTree changes={changes} selected={selected} display={display} onDisplay={setDisplay}
    collapsed={collapsed} onCollapsed={setCollapsed} scrollRef={scrollRef} onScroll={vi.fn()} conflict={false}
    onSelect={(change, pin) => { setSelected(change); onSelect(change, pin) }} />
}

describe('变更视图的文件树', () => {
  it('从比较结果搜索同路径的删除项，定位只展开命中祖先，不会再次选择或切换到新增项', async () => {
    const user = userEvent.setup()
    const onSelect = vi.fn()
    const deleted: GitChange = { kind: 'deleted', path: 'src/ui/gone.ts' }
    render(<Changes onSelect={onSelect} changes={[
      { kind: 'added', path: deleted.path }, deleted, { kind: 'modified', path: 'docs/read.md' },
    ]} />)
    await user.click(screen.getByRole('button', { name: '折叠全部' }))
    await user.click(screen.getByRole('button', { name: '搜索文件' }))
    await user.keyboard('gone')
    await user.click(screen.getByRole('option', { name: 'src/ui/gone.ts：删除' }))
    const deletedRow = () => screen.getByRole('button', { name: 'src/ui/gone.ts：删除' })
    expect(deletedRow()).toHaveFocus()
    expect(deletedRow()).toHaveAttribute('aria-current', 'true')
    expect(screen.getByRole('button', { name: 'src/ui/gone.ts：新增' })).not.toHaveAttribute('aria-current')
    expect(screen.getByRole('button', { name: '目录 docs' })).toHaveAttribute('aria-expanded', 'false')
    await user.click(screen.getByRole('button', { name: '折叠全部' }))
    await user.click(screen.getByRole('button', { name: '定位当前文件' }))
    expect(deletedRow()).toHaveFocus()
    expect(onSelect).toHaveBeenCalledExactlyOnceWith(deleted, undefined)
    await user.click(screen.getByRole('button', { name: '展开全部' }))
    expect(screen.getByTestId('change:docs/read.md')).toBeVisible()
  })

  it('用旧文件名区分同路径重命名，列表双击只临时选择一次再常驻对应项', async () => {
    const user = userEvent.setup()
    const onSelect = vi.fn()
    const renamed: GitChange = { kind: 'renamed', path: 'lib/new.ts', oldPath: 'old/legacy.ts' }
    render(<Changes onSelect={onSelect} changes={[{ ...renamed, oldPath: 'old/other.ts' }, renamed]} />)
    await user.click(screen.getByRole('button', { name: '搜索文件' }))
    await user.keyboard('legacy{Enter}')
    expect(onSelect).toHaveBeenCalledExactlyOnceWith(renamed, undefined)
    await user.click(screen.getByRole('button', { name: '列表' }))
    const [other, target] = screen.getAllByRole('button', { name: 'lib/new.ts：重命名' })
    expect(other).not.toHaveAttribute('aria-current')
    expect(target).toHaveAttribute('aria-current', 'true')
    expect(target).toHaveTextContent('old/legacy.ts')
    onSelect.mockClear()
    await user.dblClick(target)
    expect(onSelect.mock.calls).toEqual([[renamed, undefined], [renamed, true]])
  })
})
