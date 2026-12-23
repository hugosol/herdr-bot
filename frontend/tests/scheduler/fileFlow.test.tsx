import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import type { MapNode, WorkflowMap } from '../../src/controllers/schedulerController'
import { SchedulerPanel } from '../../src/scheduler/SchedulerPanel'

const parseError = '文件流转关系解析错误，请检查 Map 定义。'
const node = (title: string, bot_id = 'worker'): MapNode => ({ title, bot_id, dock: '', input_message: '', blocked_by: [] })
const map = (title: string, ids: string[], nodes: WorkflowMap['nodes'] = {}): WorkflowMap => ({
  title, description: '', variables: ids.map(id => ({ id })), nodes,
})
const graph = () => screen.getByRole('group', { name: '文件流转图' })
const details = () => screen.getByRole('complementary', { name: '文件详情' })
const path = () => screen.getByRole('navigation', { name: '文件流转路径' })
const button = (name: string) => screen.getByRole('button', { name })
const clickGraph = (name: string) => fireEvent.click(within(graph()).getByRole('button', { name }))
const nodesTab = () => screen.getByRole('tab', { name: '节点视图' })

async function enter(title: string) {
  await waitFor(() => expect(within(graph()).getByRole('button', { name: `进入 ${title}` })).toBeEnabled())
  clickGraph(`进入 ${title}`)
}

async function showFlow() {
  const tab = await screen.findByRole('tab', { name: '文件流转' })
  if (tab.getAttribute('aria-selected') !== 'true') fireEvent.click(tab)
  expect(tab).toHaveAttribute('aria-selected', 'true')
}

afterEach(() => vi.unstubAllGlobals())

type Definition = WorkflowMap | (() => Response | Promise<Response>)
async function open(root: WorkflowMap, others: Record<string, Definition> = {}) {
  const base = '/api/scheduler/maps'
  const files = ['root', ...Object.keys(others)]
  const bot = { visible: true, when: '', description: '', input_rule: '', output_rule: '' }
  const bots = [
    { ...bot, id: 'worker', name: 'Worker', script: 'worker.ts' },
    ...files.map(id => ({ ...bot, id, name: id, map_file: `${id}.json` })),
  ]
  const effects: unknown[] = []
  vi.stubGlobal('matchMedia', () => ({ matches: false }))
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    const method = init?.method ?? 'GET'
    if (method === 'GET') {
      if (url === base) return Response.json({ files: files.map(id => `${id}.json`) })
      if (url === '/api/scheduler/bots') return Response.json({ bots })
      if (url === '/api/tasks') return Response.json({ tasks: [], options: { harnesses: [], models: [], skills: [], thinking: {} } })
      if (url === `${base}/root.json`) return Response.json(root)
      const id = files.find(key => url === `${base}/${key}.json`)
      const source = id && others[id]
      if (source) return typeof source === 'function' ? source() : Response.json(source)
    }
    if (method === 'POST' && url === `${base}/root.json/nodes/edit`) {
      const { id } = JSON.parse(String(init?.body))
      return Response.json({ id, content: root.nodes[id], revision: { file: 'root.json', original: JSON.stringify(root) } })
    }
    if (method === 'POST' && url === `${base}/root.json/nodes/save`) {
      const { id, content } = JSON.parse(String(init?.body))
      const saved = JSON.parse(content)
      effects.push({ id, saved })
      root = { ...root, nodes: { ...root.nodes, [id]: saved } }
      return Response.json(root)
    }
    effects.push(`${method} ${url}`)
    throw new Error(`Unexpected request ${method} ${url}`)
  })
  render(<SchedulerPanel onConsoleLaunched={vi.fn()} active view="map" onViewChange={vi.fn()} onTask={vi.fn()} onDocks={vi.fn()} />)
  fireEvent.click(await screen.findByRole('button', { name: 'root.json' }))
  await screen.findByRole('tab', { name: '节点视图', selected: true })
  return effects
}

const report = map('Parent', ['document', 'spare'], {
  write: { ...node('Write'), outputs: { report: 'document' } },
  inspect: node('Inspect', 'child'),
})
const child = map('Child', ['internal', 'private_note'])

async function renameOutput() {
  fireEvent.click(within(screen.getByRole('region', { name: '节点列表' })).getByRole('button', { name: 'Write write' }))
  fireEvent.click(button('修改 node'))
  fireEvent.click(await screen.findByRole('button', { name: 'JSON 编辑' }))
  const field = screen.getByRole<HTMLTextAreaElement>('textbox', { name: 'node 内容 JSON' })
  const draft = JSON.stringify({ ...JSON.parse(field.value), outputs: { summary: 'document' } })
  fireEvent.change(field, { target: { value: draft } })
  return { field, draft }
}

it('keeps the node draft on cancellation, then shows only the saved handoff after discard', async () => {
  const confirm = vi.fn().mockReturnValueOnce(false).mockReturnValueOnce(true)
  vi.stubGlobal('confirm', confirm)
  const effects = await open(report, { child })
  const { field, draft } = await renameOutput()
  fireEvent.click(screen.getByRole('tab', { name: '文件流转' }))
  expect(nodesTab()).toHaveAttribute('aria-selected', 'true')
  expect(field).toHaveValue(draft)
  await showFlow()
  clickGraph('文件 document')
  expect(details()).toHaveTextContent('report')
  expect(details()).not.toHaveTextContent('summary')
  fireEvent.click(nodesTab())
  expect(screen.queryByRole('form', { name: 'node 编辑' })).toBeNull()
  expect(screen.queryByRole('region', { name: 'outputs' })).toBeNull()
  fireEvent.click(button('修改 node'))
  await screen.findByRole('form', { name: 'node 编辑' })
  fireEvent.click(button('JSON 编辑'))
  const restored = screen.getByRole<HTMLTextAreaElement>('textbox', { name: 'node 内容 JSON' })
  expect(JSON.parse(restored.value).outputs).toEqual({ report: 'document' })
  await showFlow()
  expect(confirm).toHaveBeenCalledTimes(2)
  expect(effects).toEqual([])
})

it('focuses the requested root handoff again after navigating into a child', async () => {
  await open(report, { child })
  fireEvent.click(within(screen.getByRole('region', { name: '节点列表' })).getByRole('button', { name: 'Write write' }))
  fireEvent.click(button('查看文件流转'))
  expect(within(graph()).getByRole('button', { name: '交接 Write', pressed: true })).toBeInTheDocument()
  await enter('Inspect')
  clickGraph('文件 private_note')
  fireEvent.click(nodesTab())
  fireEvent.click(button('查看文件流转'))
  expect(path()).not.toHaveTextContent('Child')
  expect(within(graph()).getByRole('button', { name: '交接 Write', pressed: true })).toBeInTheDocument()
  expect(details()).not.toHaveTextContent('private_note')
})

it.each(['save', 'refresh'])('resets the path and both levels of selection on %s', async action => {
  const effects = await open(report, { child })
  await showFlow()
  clickGraph('文件 spare')
  expect(details()).toHaveTextContent('spare')
  await enter('Inspect')
  clickGraph('文件 private_note')
  expect(details()).toHaveTextContent('private_note')
  if (action === 'save') {
    fireEvent.click(nodesTab())
    await renameOutput()
    expect(effects).toEqual([])
    fireEvent.click(button('保存 node'))
    await screen.findByRole('button', { name: '修改 node' })
    expect(effects).toEqual([{ id: 'write', saved: expect.objectContaining({ outputs: { summary: 'document' } }) }])
  } else {
    fireEvent.click(button('刷新全部'))
  }
  await showFlow()
  await within(graph()).findByRole('button', { name: '文件 private_note' })
  expect(path()).toHaveTextContent('Parent')
  expect(path()).not.toHaveTextContent('Child')
  expect(details()).not.toHaveTextContent(/private_note|spare/)
  clickGraph('文件 document')
  expect(details()).toHaveTextContent(action === 'save' ? 'summary' : 'report')
  if (action === 'refresh') expect(effects).toEqual([])
})

it('traces aliases in both directions without merging unrelated names or treating unused files as errors', async () => {
  const root: WorkflowMap = {
    ...map('Parent', [], { send: { ...node('Send', 'child'), inputs: { request: 'customer_requirement' }, outputs: { result: 'delivery' } } }),
    variables: [{ id: 'customer_requirement' }, { id: 'delivery' }, { id: 'notes', default: { path: 'notes.md' } }],
    inputs: { brief: { variable: 'customer_requirement', mode: 'file', required: true } }, outputs: { final: 'delivery' },
  }
  const effects = await open(root, { child: {
    ...map('Child', ['source_document', 'artifact', 'extra', 'notes'], {
      read: { ...node('Read'), inputs: { original: 'source_document' } },
      build: { ...node('Build'), inputs: { material: 'source_document' }, outputs: { product: 'artifact', log: 'notes', appendix: 'extra' } },
    }),
    inputs: { request: { variable: 'source_document', mode: 'file', required: true } },
    outputs: { result: 'artifact', appendix: 'extra', returned: 'source_document' },
  } })
  await showFlow()
  const canvas = within(graph())
  await canvas.findByRole('button', { name: '文件 extra' })
  const notes = canvas.getAllByRole('button', { name: '文件 notes' })
  expect(notes).toHaveLength(2)
  expect(notes.map(card => card.textContent)).toEqual(expect.arrayContaining([expect.stringContaining('未引用'), expect.stringContaining('无下游引用')]))
  expect(canvas.queryByRole('button', { name: /^文件 (source_document|artifact)$/ })).toBeNull()
  expect(canvas.getByRole('button', { name: '文件 extra' })).toHaveTextContent('父级未接收')
  expect(canvas.getByRole('button', { name: '文件 delivery' })).not.toHaveTextContent('无下游引用')
  expect(graph()).not.toHaveTextContent(parseError)
  const list = screen.getByRole('region', { name: '文件变量列表' })
  fireEvent.click(within(list).getByRole('button', { name: /^customer_requirement/ }))
  expect(canvas.getByRole('button', { name: '文件 customer_requirement', pressed: true })).toBeInTheDocument()
  for (const name of ['文件来源', '流程输入 brief', 'request', 'source_document', '使用此文件的节点']) expect(details()).toHaveTextContent(name)
  expect(within(details()).getByRole('button', { name: 'Send / Read（输入名：original）' })).toBeInTheDocument()
  clickGraph('交接 Build')
  expect(details()).toHaveTextContent('customer_requirement')
  clickGraph('文件 delivery')
  for (const name of ['流程交付 final', 'result', 'artifact']) expect(details()).toHaveTextContent(name)
  expect(within(details()).getByRole('button', { name: 'Send / Build（输出名：product）' })).toBeInTheDocument()
  clickGraph('进入 Send')
  clickGraph('文件 source_document')
  for (const name of ['customer_requirement', 'request', 'returned', 'Read', 'original', 'Build', 'material']) expect(details()).toHaveTextContent(name)
  fireEvent.click(within(path()).getByRole('button', { name: 'Parent' }))
  expect(details()).toHaveTextContent('delivery')
  expect(effects).toEqual([])
})

it('distinguishes missing, unreadable and ambiguous children, retaining parent handoffs and a usable sibling', async () => {
  const ambiguous = map('Ambiguous', ['duplicate', 'duplicate'], { use: { ...node('Use'), inputs: { doc: 'duplicate' } } })
  const effects = await open(map('Parent', ['source'], {
    missing: { ...node('Missing', 'missing'), inputs: { first: 'source' } },
    broken: { ...node('Broken', 'broken'), inputs: { second: 'source' } },
    ambiguous: node('Conflict', 'ambiguous'), inspect: node('Inspect', 'child'),
  }), {
    missing: () => Response.json({ message: 'Map 不存在' }, { status: 404 }),
    broken: () => Response.json({ title: 'Broken', nodes: [] }), ambiguous,
    child: map('Child', ['internal'], { deep: { ...node('Deep', 'broken'), inputs: { data: 'internal' } } }),
  })
  await showFlow()
  await waitFor(() => expect(graph()).toHaveTextContent(parseError))
  expect(within(graph()).getByRole('button', { name: '交接 Missing' })).toHaveTextContent(/缺失|不存在|未找到|404/)
  expect(within(graph()).getByRole('button', { name: '交接 Broken' })).toHaveTextContent(/不可读|无法读取|读取失败|无效|损坏/)
  expect(graph()).not.toHaveTextContent('未声明文件变量')
  clickGraph('文件 source')
  for (const title of ['Missing', 'Broken']) {
    clickGraph(`交接 ${title}`)
    expect(details()).toHaveTextContent(title)
  }
  await enter('Inspect')
  expect(path()).toHaveTextContent('Child')
  await within(graph()).findByRole('button', { name: '交接 Deep' })
  clickGraph('文件 internal')
  expect(details()).toHaveTextContent('Deep')
  fireEvent.click(button('ambiguous.json'))
  await showFlow()
  expect(screen.getByRole('region', { name: 'Map 预览' })).toHaveTextContent(parseError)
  expect(screen.queryByRole('button', { name: '文件 duplicate' })).toBeNull()
  expect(effects).toEqual([])
})

it('cannot enter an empty child even with a nonempty grandchild, but can open it as a root', async () => {
  const effects = await open(map('Parent', ['original'], { call: node('Call', 'empty') }), {
    empty: map('Empty', [], { inspect: node('Inspect', 'child') }), child,
    plain: map('Plain', [], { hidden: node('No files') }),
  })
  await showFlow()
  await waitFor(() => expect(graph()).toHaveTextContent('未声明文件变量'))
  clickGraph('文件 original')
  clickGraph('进入 Call')
  expect(screen.getByText(/该子 Map 没有文件变量/)).toBeInTheDocument()
  expect(details()).toHaveTextContent('original')
  expect(path()).not.toHaveTextContent('Empty')
  expect(graph()).not.toHaveTextContent('private_note')
  fireEvent.click(button('empty.json'))
  await showFlow()
  await within(graph()).findByRole('button', { name: '文件 private_note' })
  expect(path()).toHaveTextContent('Empty')
  fireEvent.click(button('plain.json'))
  await showFlow()
  expect(screen.getByRole('region', { name: 'Map 预览' })).toHaveTextContent(/未声明文件变量|没有文件变量/)
  expect(screen.queryByRole('button', { name: '交接 No files' })).toBeNull()
  expect(effects).toEqual([])
})

it('keeps a returned input and its downstream alias on one file, including an empty text default', async () => {
  const effects = await open({
    ...map('Parent', [], {
      check: { ...node('Check', 'child'), inputs: { draft: 'original' }, outputs: { approved: 'returned' } },
      use: { ...node('Publish'), inputs: { content: 'returned' } },
      silent: node('No files'),
    }),
    variables: [{ id: 'original', default: { text: '' } }, { id: 'returned' }],
    inputs: { text: { variable: 'original', mode: 'text', required: false } }, outputs: { final: 'returned' },
  }, { child: {
    ...map('Child', ['local']), inputs: { draft: { variable: 'local', mode: 'file', required: true } },
    outputs: { approved: 'local' },
  } })
  await showFlow()
  await waitFor(() => expect(button('进入 Check')).toBeEnabled())
  const canvas = within(graph())
  expect(canvas.getAllByRole('button', { name: /^文件 / })).toHaveLength(1)
  expect(canvas.queryByRole('button', { name: '交接 No files' })).toBeNull()
  expect(button('文件 original')).toHaveTextContent('流程输入 · 流程交付')
  expect(button('文件 original')).not.toHaveTextContent('可选')
  clickGraph('文件 original')
  expect(details()).toHaveTextContent('流程输入 text（可选 · 文本）')
  for (const text of ['默认文本：""', '交回原文件', 'approved', 'returned', 'final', 'Publish', 'content']) expect(details()).toHaveTextContent(text)
  expect(effects).toEqual([])
})

it('tracks reused calls by path and stops only the recursive call', async () => {
  const effects = await open({
    ...map('Parent', ['left', 'right'], {
      first: { ...node('First', 'child'), inputs: { request: 'left' } },
      second: { ...node('Second', 'child'), inputs: { request: 'right' } },
    }),
    inputs: { original: { variable: 'left', mode: 'file', required: true } },
  }, { child: {
    ...map('Child', ['document'], { loop: { ...node('Loop', 'root'), inputs: { original: 'document' } } }),
    inputs: { request: { variable: 'document', mode: 'file', required: true } },
  } })
  await showFlow()
  for (const [call, source, other] of [['First', 'left', 'right'], ['Second', 'right', 'left']]) {
    clickGraph(`文件 ${source}`)
    await enter(call)
    clickGraph('文件 document')
    expect(details()).toHaveTextContent(source)
    expect(details()).not.toHaveTextContent(other)
    expect(graph()).toHaveTextContent('循环')
    const loop = within(graph()).queryByRole('button', { name: '进入 Loop' })
    if (loop) fireEvent.click(loop)
    expect(path()).toHaveTextContent('Child')
    fireEvent.click(within(path()).getByRole('button', { name: 'Parent' }))
    expect(details()).toHaveTextContent(source)
  }
  expect(effects).toEqual([])
})

for (const outcome of ['success', 'failure']) {
  it.each(['new root', 'ancestor', 'refresh'])(`ignores late child ${outcome} after %s`, async action => {
    const late = Promise.withResolvers<Response>()
    const read = vi.fn(() => late.promise)
    const issue = node('Issue', 'unavailable')
    const effects = await open(map('Parent', ['original'], { inspect: node('Inspect', 'child'), issue }), {
      child: map('Child', ['local'], { deep: { ...node('Deep', 'deep'), inputs: { request: 'local' } } }),
      deep: read, next: map('Next', ['current'], { issue }),
      unavailable: () => Response.json({ message: 'current_diagnostic' }, { status: 500 }),
    })
    await showFlow()
    await within(graph()).findByRole('button', { name: '交接 Deep' })
    clickGraph('进入 Inspect')
    await waitFor(() => expect(read).toHaveBeenCalled())
    if (action === 'ancestor') fireEvent.click(within(path()).getByRole('button', { name: 'Parent' }))
    else fireEvent.click(button(action === 'refresh' ? '刷新全部' : 'next.json'))
    await showFlow()
    const selected = action === 'new root' ? 'current' : 'original'
    fireEvent.click(await within(graph()).findByRole('button', { name: `文件 ${selected}` }))
    expect(details()).toHaveTextContent(selected)
    await waitFor(() => expect(graph()).toHaveTextContent('current_diagnostic'))
    await act(async () => late.resolve(outcome === 'success'
      ? Response.json({ ...map('Late', ['input', 'stale_file']), inputs: { request: { variable: 'input', mode: 'file', required: true } } })
      : Response.json({ message: 'stale_failure' }, { status: 500 })))
    expect(path()).toHaveTextContent(action === 'new root' ? 'Next' : 'Parent')
    expect(path()).not.toHaveTextContent('Child')
    expect(details()).toHaveTextContent(selected)
    expect(graph()).toHaveTextContent('current_diagnostic')
    expect(graph()).not.toHaveTextContent(/stale_file|stale_failure|解析错误/)
    expect(effects).toEqual([])
  })
}
