import { render, screen, within } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import userEvent from '@testing-library/user-event'
import { ConfigPanel } from '../../src/config/ConfigPanel'
import { loadConfigMode } from '../../src/controllers/configController'

function mockConfig(...responses: Promise<Response>[]) {
  vi.stubGlobal('fetch', vi.fn((url: string, init?: RequestInit) => {
    if (url === '/api/config/environment' && (init?.method ?? 'GET') === 'GET') return Promise.resolve(Response.json({
      running: false, checkedAt: null, confirmation: null, dependencies: [], suites: [], errors: [],
    }))
    if (url === '/api/config/source' && (init?.method ?? 'GET') === 'GET' && responses.length) return responses.shift()
    throw new Error(`Unexpected request: ${init?.method ?? 'GET'} ${url}`)
  }))
}

afterEach(() => vi.unstubAllGlobals())

async function openFiles() {
  const user = userEvent.setup()
  await user.click(await screen.findByText('配置浏览'))
  return user
}

it.each([
  { body: 'normal', status: 200 },
  { body: { mode: 'unknown' }, status: 200 },
  { body: { mode: 'normal' }, status: 503 },
])('rejects an unconfirmed mode ($body, HTTP $status)', async ({ body, status }) => {
  vi.stubGlobal('fetch', async () => Response.json(body, { status }))
  await expect(loadConfigMode()).rejects.toThrow()
})

it('shows read-only key/value pairs under their file paths, including when another file fails', async () => {
  mockConfig(Promise.resolve(Response.json({ taskIssues: [], diagnostics: [], files: [
    { path: 'C:/bot/pi-argonauts.toml', entries: [{ key: 'mdns.enabled', value: false }, { key: 'tasks.limit', value: 0 }], error: null },
    { path: 'C:/bot/config.toml', entries: [{ key: 'core.roots.project', value: 'C:/work/project with spaces' }, { key: 'core.values.note', value: 'first line\nsecond line' }, { key: 'core.values.extra', value: ['one', { nested: true }] }, { key: 'core.values.empty', value: {} }], error: null },
    { path: 'C:/bot/task-options.toml', entries: [], error: 'Task 目录无法读取' },
  ] })))
  const { container } = render(<ConfigPanel />)
  expect(await screen.findByRole('group', { name: '配置浏览' })).not.toHaveAttribute('open')
  const user = await openFiles()
  const main = within(await screen.findByRole('region', { name: 'C:/bot/pi-argonauts.toml' }))
  expect(main.getAllByRole('term').map(term => term.textContent)).toEqual(['enabled', 'limit'])
  expect(main.getAllByRole('definition').map(value => value.textContent)).toEqual(['false', '0'])
  await user.click(screen.getByRole('button', { name: 'config.toml' }))
  expect(screen.queryByRole('region', { name: 'C:/bot/pi-argonauts.toml' })).not.toBeInTheDocument()
  const local = within(screen.getByRole('region', { name: 'C:/bot/config.toml' }))
  expect(local.getAllByRole('term').map(term => term.textContent)).toEqual(['project', 'note', '[0]', 'nested', 'empty'])
  expect(local.getAllByRole('definition').map(value => value.textContent)).toEqual(['C:/work/project with spaces', 'first line\nsecond line', 'one', 'true', '{}'])
  await user.click(screen.getByRole('button', { name: 'task-options.toml' }))
  expect(within(screen.getByRole('region', { name: 'C:/bot/task-options.toml' })).getByRole('alert')).toHaveTextContent('Task 目录无法读取')
  expect(container.querySelector('input, textarea, [contenteditable="true"]')).not.toBeInTheDocument()
})

it('keeps array members and nested lists together and distinguishes literal keys from paths', async () => {
  const quoted = 'quote"[0]\\name'
  const entries = [
    { key: 'harnesses[0].id', value: 'omp' },
    { key: 'harnesses[0].label', value: 'oh-my-pi' },
    { key: 'harnesses[1].id', value: 'pi' },
    { key: 'harnesses[1].label', value: 'Pi' },
    { key: 'models[0].thinking.omp[0]', value: 'low' },
    { key: 'models[0].thinking.omp[1]', value: 'high' },
    { key: 'core.values["group.label"]', value: 'literal dot' },
    { key: 'core.values.group.label', value: 'nested label' },
    { key: `core.values[${JSON.stringify(quoted)}]`, value: 'quoted key' },
    { key: 'core.values.__proto__.label', value: 'ordinary field' },
    { key: 'core.values.0.label', value: 'numeric object key' },
    { key: 'core.values.empty', value: [] },
    { key: 'core.values.unset', value: null },
    { key: 'core.values.blank', value: '' },
  ]
  mockConfig(Promise.resolve(Response.json({ taskIssues: [], diagnostics: [], files: [{ path: 'task-options.toml', entries, error: null }] })))
  render(<ConfigPanel />)
  await openFiles()
  const file = within(await screen.findByRole('region', { name: 'task-options.toml' }))
  const harnessesSummary = file.getByText('harnesses', { exact: true })
  const harnesses = within(harnessesSummary.closest('details')!)
  for (const [index, id, label] of [['[0]', 'omp', 'oh-my-pi'], ['[1]', 'pi', 'Pi']]) {
    const member = within(harnesses.getByText(index, { exact: true }).closest('details')!)
    expect(member.getAllByRole('term').map(item => item.textContent)).toEqual(['id', 'label'])
    expect(member.getAllByRole('definition').map(item => item.textContent)).toEqual([id, label])
  }
  const thinking = within(file.getByText('thinking', { exact: true }).closest('details')!)
  expect(thinking.getAllByRole('definition').map(item => item.textContent)).toEqual(['low', 'high'])
  expect(file.getByText('"group.label"', { exact: true }).nextElementSibling).toHaveTextContent('literal dot')
  expect(within(file.getByText('group', { exact: true }).closest('details')!).getByRole('definition')).toHaveTextContent('nested label')
  expect(file.getByText(JSON.stringify(quoted), { exact: true }).nextElementSibling).toHaveTextContent('quoted key')
  expect(within(file.getByText('__proto__', { exact: true }).closest('details')!).getByRole('definition')).toHaveTextContent('ordinary field')
  expect(within(file.getByText('0', { exact: true }).closest('details')!).getByRole('definition')).toHaveTextContent('numeric object key')
  for (const [key, value] of [['empty', '[]'], ['unset', 'null'], ['blank', '']]) {
    expect(file.getByText(key, { exact: true }).nextElementSibling?.textContent).toBe(value)
  }
  const user = userEvent.setup()
  await user.click(harnessesSummary)
  expect(harnesses.getByText('oh-my-pi')).not.toBeVisible()
  expect(thinking.getByText('high')).toBeVisible()
  await user.click(harnessesSummary)
  expect(harnesses.getByText('oh-my-pi')).toBeVisible()
})

it('places root values before groups without reordering mixed array members', async () => {
  mockConfig(Promise.resolve(Response.json({ taskIssues: [], diagnostics: [], files: [{
    path: 'pi-argonauts.toml', error: null, entries: [
      { key: 'core.agent_host.active', value: 'app' },
      { key: 'core.roots.data', value: 'state' },
      { key: 'core.values.mixed[0].id', value: 'first' },
      { key: 'local_file', value: 'config.toml' },
      { key: 'core.values.mixed[1]', value: 'second' },
      { key: 'core.server.listen_addr', value: '127.0.0.1:18787' },
    ],
  }] })))
  render(<ConfigPanel />)
  await openFiles()
  const file = await screen.findByRole('region', { name: 'pi-argonauts.toml' })
  const root = file.querySelector(':scope > .config-panel__tree')!
  expect(Array.from(root.children, child => child.firstElementChild?.textContent)).toEqual([
    'local_file', 'core',
  ])
  expect(within(file).getByText('data', { exact: true }).nextElementSibling).toHaveTextContent('state')
  const mixed = within(file).getByText('mixed', { exact: true }).closest('details')!
  expect(within(mixed).getAllByRole('definition').map(item => item.textContent)).toEqual(['first', 'second'])
})

it('shows startup blockers, differences by key and successful writes above the read-only files', async () => {
  const diagnostics = [
    { kind: 'source', key: 'features.docs.root', message: '', sources: [['docs/setup.toml', '']],
      comparison: { ...comparison, state: 'unset', effective: null, local: '"/*unset*/"', overridden: false } },
    { kind: 'added', key: 'features.docs.root', message: '已创建占位符', sources: [] },
    { kind: 'filled', key: 'features.docs.output', message: '已填入初始值', sources: [['docs/setup.toml', 'out']] },
    { kind: 'override', key: 'features.shell.command', message: '保留本机值', sources: [['local.toml', 'custom'], ['setup.toml', 'default']] },
    { kind: 'dependency', key: 'features.docs.input', message: '依赖 features.docs.root', sources: [] },
    { kind: 'unset', key: 'features.docs.root', message: '需要填写', sources: [] },
    { kind: 'conflict', key: 'features.translate.languages', message: '数组顺序不同', sources: [['one/setup.toml', '["en", "zh"]'], ['two/setup.toml', '["zh", "en"]']] },
    { kind: 'error', key: '', message: '声明格式错误', sources: [['broken/setup.toml', '']] },
    { kind: 'required', key: 'environment.core.node', message: '缺少 Node.js 入口', sources: [] },
  ]
  mockConfig(Promise.resolve(Response.json({ taskIssues: [], diagnostics, files: [
    { path: 'local.toml', entries: [{ key: 'features.shell.command', value: 'custom' }], error: null },
  ] })))
  const user = userEvent.setup()
  render(<ConfigPanel configOnly />)
  const panel = within(await screen.findByRole('region', { name: '配置诊断' }))
  const group = (name: string) => within(panel.getByRole('group', { name }))
  expect(screen.getByText('仅配置模式')).toBeVisible()
  expect(screen.getByText(/本次启动快照/)).toHaveTextContent('重启 Pi-Argonauts')
  const blockers = screen.getByRole('group', { name: '阻止正常启动' })
  expect(within(blockers).getByText('environment.core.node')).toBeVisible()
  expect(blockers.compareDocumentPosition(screen.getByRole('region', { name: '环境依赖' })) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
  expect(group('配置错误').getByText('broken/setup.toml')).toBeVisible()
  expect(group('配置错误').getByText('声明格式错误')).toBeVisible()
  const conflict = group('配置声明冲突')
  expect(conflict.getByText('features.translate.languages')).toBeVisible()
  expect(conflict.getByText('one/setup.toml').nextElementSibling).toHaveTextContent('["en", "zh"]')
  expect(conflict.getByText('two/setup.toml').nextElementSibling).toHaveTextContent('["zh", "en"]')
  expect(group('待填项').getByText('features.docs.root')).toBeVisible()
  expect(group('待填项').queryByText('features.translate.languages')).not.toBeInTheDocument()
  expect(group('引用依赖').getByText('依赖 features.docs.root')).toBeVisible()
  expect(group('本机覆盖').getByText('local.toml').nextElementSibling).toHaveTextContent('custom')
  expect(group('本机覆盖').getByText('setup.toml').nextElementSibling).toHaveTextContent('default')
  for (const [name, detail] of [['本次新增', '已创建占位符'], ['本次填充', '已填入初始值']]) {
    await user.click(group(name).getByText(name))
    expect(group(name).getByText(detail)).toBeVisible()
  }
  const sources = group('声明来源')
  await user.click(sources.getByText('root'))
  expect(sources.getByText('docs/setup.toml')).toBeVisible()
  await openFiles()
  expect(within(await screen.findByRole('region', { name: 'local.toml' })).getByRole('definition')).toHaveTextContent('custom')
  expect(screen.queryByRole('textbox')).not.toBeInTheDocument()
})

const source = {
  kind: 'source', key: 'features.docs.output', message: '配置声明来源。',
  sources: [['docs/setup.toml', '"out"'], ['notes/setup.toml', '"out"']],
}
const comparison = {
  localFile: 'C:\\bot\\station.toml', local: '"${features.docs.root}/output"',
  state: 'effective', effective: '"D:/work/output"', overridden: true, conflict: false, required: false,
}

async function openSources(diagnostics: unknown[], configOnly = false) {
  mockConfig(Promise.resolve(Response.json({ files: [], taskIssues: [], diagnostics })))
  const user = userEvent.setup()
  render(<ConfigPanel configOnly={configOnly} />)
  const group = within(await screen.findByRole('group', { name: '声明来源' }))
  expect(group.getByText('output')).toBeVisible()
  expect(group.getByText('docs/setup.toml')).not.toBeVisible()
  await user.click(group.getByText('output'))
  return group
}

it('marks both filled and unset startup requirements without adding blockers', async () => {
  const diagnostics = [
    { ...source, key: 'core.agent.toolkit', sources: [['/bot/setup.toml', '"/*unset*/"']],
      comparison: { ...comparison, required: true, overridden: false, local: '"/*unset*/"', state: 'unset', effective: null } },
    { ...source, key: 'core.agent.harnesses.pi', sources: [['/bot/setup.toml', '"/*unset*/"']],
      comparison: { ...comparison, required: true, local: '"pi"', effective: '"pi"' } },
    { ...source, comparison },
  ]
  mockConfig(Promise.resolve(Response.json({ files: [], taskIssues: [], diagnostics })))
  const user = userEvent.setup()
  render(<ConfigPanel />)
  const group = within(await screen.findByRole('group', { name: '声明来源' }))
  expect(group.getByText('启动必需')).toBeVisible()
  for (const key of ['core.agent.toolkit', 'core.agent.harnesses.pi']) {
    const row = within(group.getByRole('group', { name: key }))
    expect(row.getByRole('img', { name: '启动必需' })).toHaveTextContent('*')
    expect(row.getByText('/bot/setup.toml')).not.toBeVisible()
  }
  const optional = within(group.getByRole('group', { name: source.key }))
  expect(optional.queryByRole('img', { name: '启动必需' })).not.toBeInTheDocument()
  expect(screen.queryByRole('group', { name: '阻止正常启动' })).not.toBeInTheDocument()
  await user.click(group.getByText('toolkit'))
  const toolkit = within(group.getByRole('group', { name: 'core.agent.toolkit' }))
  expect(toolkit.getByText('/bot/setup.toml')).toBeVisible()
  expect(toolkit.getByRole('img', { name: '启动必需' })).toBeVisible()
})

it('compares all declarations with one local expression and one resolved startup value', async () => {
  const group = await openSources([{ ...source, comparison }])
  const row = within(group.getByRole('group', { name: source.key }))
  expect(row.getByText('"D:/work/output"')).toBeVisible()
  expect(row.getByText('features.docs.output')).toBeVisible()
  expect(row.getByText('本机覆盖')).toBeVisible()
  expect(row.queryByText('声明冲突')).not.toBeInTheDocument()
  expect(row.getAllByRole('term').map(term => term.textContent)).toEqual([
    'docs/setup.toml', 'notes/setup.toml', '本机值 · station.toml',
  ])
  expect(row.getByText('本机值 · station.toml')).toHaveAttribute('title', 'C:\\bot\\station.toml')
  expect(row.getAllByRole('definition').map(value => value.textContent)).toEqual([
    '"out"', '"out"', '"${features.docs.root}/output"',
  ])
  expect(vi.mocked(fetch).mock.calls.filter(([url]) => url !== '/api/config/environment')).toHaveLength(1)
})

it('expands closed ancestors without merging literal dots or dropping a conflicting parent value', async () => {
  const diagnostics = ['features.docs', 'features.docs.output', 'features["docs.output"]'].map((key, index) => ({
    ...source, key, comparison: { ...comparison, conflict: index === 0, effective: String(index) },
  }))
  mockConfig(Promise.resolve(Response.json({ files: [], taskIssues: [], diagnostics })))
  const user = userEvent.setup()
  render(<ConfigPanel />)
  const group = within(await screen.findByRole('group', { name: '声明来源' }))
  expect(group.getByText('"docs.output"')).toBeVisible()
  await user.click(group.getByText('features'))
  expect(group.getByText('output')).not.toBeVisible()
  await user.click(group.getByRole('button', { name: '展开全部' }))
  for (const { key, comparison } of diagnostics) {
    const row = within(group.getByRole('group', { name: key }))
    expect(row.getByText(comparison.effective)).toBeVisible()
    expect(row.getByText('docs/setup.toml')).toBeVisible()
  }
  await user.click(group.getByRole('button', { name: '收起全部' }))
  expect(group.getByText('output')).toBeVisible()
  expect(group.getByText('声明冲突')).not.toBeVisible()
})

it('keeps a valid local value in effect despite conflicting declarations', async () => {
  const group = await openSources([{
    ...source, sources: [['docs/setup.toml', '"out"'], ['notes/setup.toml', '"notes"']],
    comparison: { ...comparison, localFile: '/bot/config.toml', overridden: false, conflict: true },
  }])
  expect(group.getByText('声明冲突')).toBeVisible()
  expect(group.queryByText('本机覆盖')).not.toBeInTheDocument()
  expect(group.getByText('本机值 · config.toml').nextElementSibling).toHaveTextContent('"${features.docs.root}/output"')
  expect(group.getByText('output').closest('summary')).toHaveTextContent('"D:/work/output"')
})

it.each(['""', 'false', '0', '[]', '[redacted]'])('preserves %s as a displayed value, not an unset key', async value => {
  const group = await openSources([{ ...source, comparison: { ...comparison, local: value, effective: value } }])
  expect(group.getByText('本机值 · station.toml').nextElementSibling?.textContent).toBe(value)
  expect(within(group.getByText('output').closest('summary')!).getByText(value)).toBeVisible()
  expect(group.queryByText('未填写')).not.toBeInTheDocument()
})

it.each([
  { state: 'unset', local: '"/*unset*/"', label: '未填写' },
  { state: 'dependency', local: '"${features.docs.missing}"', label: '引用失败' },
  { state: 'invalid', local: '[]', label: '配置无效' },
  { state: 'inactive', local: '"valid"', label: '未生效（仅配置模式）' },
  { state: 'missing', local: null, label: '缺少配置' },
])('explains $state without substituting a local or declared value for the effective value', async ({ state, local, label }) => {
  const group = await openSources([{
    ...source, comparison: { ...comparison, state, local, effective: null, overridden: state === 'dependency' },
  }], state === 'inactive')
  expect(group.getByText('本机值 · station.toml').nextElementSibling?.textContent).toBe(local ?? '无本机值')
  expect(group.getByText('output').closest('summary')?.textContent).toBe(`output${label}`)
  if (state === 'dependency') expect(group.getByText('本机覆盖')).toBeVisible()
})

it.each([
  { required: 'true' }, { required: undefined }, { localFile: null }, { local: false }, { overridden: 'false' }, { conflict: 1 },
  { state: 'unknown', effective: null }, { state: 'inactive' }, { effective: null },
])('rejects malformed comparisons without exposing raw values (%j)', async invalid => {
  mockConfig(Promise.resolve(Response.json({ files: [], taskIssues: [], diagnostics: [
    { ...source, comparison: { ...comparison, local: 'private', ...invalid } },
  ] })))
  render(<ConfigPanel />)
  expect(await screen.findByRole('alert')).toHaveTextContent('配置响应无效。')
  expect(screen.queryByText('private')).not.toBeInTheDocument()
})

it.each([false, true])('rereads Task definitions without losing startup diagnostics (configOnly=%s)', async configOnly => {
  const snapshot = {
    files: [{ path: 'local.toml', entries: [{ key: 'features.docs.root', value: '/*unset*/' }], error: null }],
    diagnostics: [{ kind: 'unset', key: 'features.docs.root', message: '需要填写', sources: [] }],
  }
  const taskIssues = [
    { code: 'tasks-corrupt', path: 'broken/tasks.json', message: '第 3 行无效' },
    { code: 'tasks-unreadable', path: 'locked/tasks.json', message: '拒绝访问' },
    { code: 'task-id-conflict', id: 'duplicate', sources: [
      { name: 'First', path: 'a/tasks.json', index: 0 },
      { name: 'Second', path: 'b/tasks.json', index: 2 },
      { name: 'Third', path: 'b/tasks.json', index: 3 },
    ] },
  ]
  mockConfig(
    Promise.resolve(Response.json({ ...snapshot, taskIssues })),
    Promise.resolve(new Response(null, { status: 503 })),
    Promise.resolve(Response.json({ ...snapshot, taskIssues: [] })),
  )
  const user = userEvent.setup()
  render(<ConfigPanel configOnly={configOnly} />)
  const tasks = within(await screen.findByRole('region', { name: 'Task 定义' }))
  const reread = tasks.getByRole('button', { name: '重新读取 Task 定义' })
  expect(screen.getByText(/本次启动快照/)).toBeVisible()
  expect(tasks.getByRole('status')).toHaveTextContent('最近一次读取：3 个问题')
  expect(tasks.getByText('broken/tasks.json').closest('li')).toHaveTextContent('第 3 行无效')
  expect(tasks.getByText('locked/tasks.json').closest('li')).toHaveTextContent('拒绝访问')
  const duplicate = within(tasks.getByText('duplicate').closest('li')!)
  expect(duplicate.getByText('First').nextElementSibling).toHaveTextContent('a/tasks.json · 第 1 项')
  expect(duplicate.getByText('Second').nextElementSibling).toHaveTextContent('b/tasks.json · 第 3 项')
  expect(duplicate.getByText('Third').nextElementSibling).toHaveTextContent('b/tasks.json · 第 4 项')
  expect(screen.getByText('需要填写')).toBeVisible()
  await user.click(reread)
  expect(await tasks.findByRole('alert')).toHaveTextContent('HTTP 503')
  expect(tasks.getByRole('status')).toHaveTextContent('仍显示上次读取结果')
  expect(tasks.getByText('duplicate')).toBeVisible()
  expect(screen.getByText('需要填写')).toBeVisible()
  await user.click(reread)
  expect(await tasks.findByText('最近一次读取：未发现问题')).toBeVisible()
  expect(tasks.queryByRole('alert')).not.toBeInTheDocument()
  expect(tasks.queryByRole('list')).not.toBeInTheDocument()
  expect(screen.getByText('需要填写')).toBeVisible()
  await openFiles()
  expect(await screen.findByText('/*unset*/')).toBeVisible()
  expect(vi.mocked(fetch).mock.calls.filter(([url]) => url !== '/api/config/environment')).toHaveLength(3)
})

it.each([
  { taskIssues: undefined },
  { taskIssues: null },
  { taskIssues: [{ code: 'task-id-conflict', id: 'private', sources: [{ path: 'a', name: 'b', index: -1 }] }] },
])('rejects missing or invalid Task reports without displaying raw data (%j)', async ({ taskIssues }) => {
  mockConfig(Promise.resolve(Response.json({ files: [], diagnostics: [], taskIssues })))
  render(<ConfigPanel />)
  expect(await screen.findByRole('alert')).toHaveTextContent('配置响应无效。')
  expect(screen.queryByText(/private/)).not.toBeInTheDocument()
})

it('keeps parser excerpts out of malformed key errors', async () => {
  mockConfig(Promise.resolve(Response.json({ taskIssues: [], diagnostics: [], files: [{
    path: 'local.toml', entries: [{ key: 'core["private\\q"]', value: 'private' }], error: null,
  }] })))
  render(<ConfigPanel />)
  expect(await screen.findByRole('alert')).toHaveTextContent('配置键格式无效。')
  expect(screen.queryByText(/private/)).not.toBeInTheDocument()
})

it('rejects malformed source pairs without showing a partial or raw response', async () => {
  mockConfig(Promise.resolve(Response.json({ taskIssues: [], files: [], diagnostics: [
    { kind: 'error', key: '', message: 'private response', sources: [['setup.toml']] },
  ] })))
  render(<ConfigPanel />)
  expect(await screen.findByRole('alert')).toHaveTextContent('配置响应无效。')
  expect(screen.queryByText('private response')).not.toBeInTheDocument()
})

it('replaces loading feedback with a request error', async () => {
  mockConfig(Promise.resolve(new Response(null, { status: 503 })))
  render(<ConfigPanel />)
  expect(screen.getByRole('status')).toHaveTextContent('正在读取配置……')
  expect(await screen.findByRole('alert')).toHaveTextContent('配置读取失败：HTTP 503')
  expect(screen.queryByRole('status')).not.toBeInTheDocument()
})

it.each([
  { files: [], message: '尚无配置文件。' },
  { files: [{ path: 'C:/bot/config.toml', entries: [], error: null }], message: '此文件没有配置项。' },
])('reports an empty result as "$message"', async ({ files, message }) => {
  mockConfig(Promise.resolve(Response.json({ taskIssues: [], files, diagnostics: [] })))
  render(<ConfigPanel />)
  await openFiles()
  expect(await screen.findByText(message)).toBeVisible()
  expect(screen.queryByRole('alert')).not.toBeInTheDocument()
})
