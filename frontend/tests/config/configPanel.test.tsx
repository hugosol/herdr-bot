import { render, screen, within } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import userEvent from '@testing-library/user-event'
import { ConfigPanel } from '../../src/config/ConfigPanel'
import { loadConfigMode } from '../../src/controllers/configController'

function mockConfig(response: Promise<Response>) {
  vi.stubGlobal('fetch', vi.fn((url: string, init?: RequestInit) => {
    if (url === '/api/config/environment' && (init?.method ?? 'GET') === 'GET') return Promise.resolve(Response.json({
      running: false, checkedAt: null, confirmation: null, dependencies: [], suites: [], errors: [],
    }))
    if (url === '/api/config/source' && (init?.method ?? 'GET') === 'GET') return response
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

it('searches only full keys in the selected file and restores the read-only tree when cleared', async () => {
  mockConfig(Promise.resolve(Response.json({ diagnostics: [], files: [
    { path: 'C:/bot/pi-argonauts.toml', entries: [{ key: 'mdns.enabled', value: false }, { key: 'tasks.limit', value: 0 }], error: null },
    { path: 'C:/bot/config.toml', entries: [{ key: 'core.roots.project', value: 'C:/work/project with spaces' }, { key: 'core.values.note', value: 'first line\nsecond line' }, { key: 'core.values.extra', value: ['one', { nested: true }] }, { key: 'core.values.empty', value: {} }], error: null },
  ] })))
  const { container } = render(<ConfigPanel />)
  expect(await screen.findByRole('group', { name: '配置浏览' })).not.toHaveAttribute('open')
  const user = await openFiles()
  const main = within(await screen.findByRole('region', { name: 'C:/bot/pi-argonauts.toml' }))
  expect(main.getAllByRole('term').map(term => term.textContent)).toEqual(['enabled', 'limit'])
  expect(main.getAllByRole('definition').map(value => value.textContent)).toEqual(['false', '0'])
  const searchBox = () => screen.getByRole('searchbox', { name: '搜索配置键' })
  await user.type(searchBox(), 'core.roots')
  expect(main.queryByRole('definition')).not.toBeInTheDocument()
  expect(screen.queryByText('C:/work/project with spaces')).not.toBeInTheDocument()
  await user.click(screen.getByRole('button', { name: 'config.toml' }))
  const search = searchBox()
  expect(search).toHaveValue('')
  expect(screen.queryByRole('region', { name: 'C:/bot/pi-argonauts.toml' })).not.toBeInTheDocument()
  const local = within(screen.getByRole('region', { name: 'C:/bot/config.toml' }))
  expect(local.getAllByRole('term').map(term => term.textContent)).toEqual(['project', 'note', '[0]', 'nested', 'empty'])
  expect(local.getAllByRole('definition').map(value => value.textContent)).toEqual(['C:/work/project with spaces', 'first line\nsecond line', 'one', 'true', '{}'])
  expect(local.getByRole('heading')).toHaveFocus()
  await user.click(local.getByText('values'))
  expect(local.getByText(/first line/)).not.toBeVisible()
  await user.type(search, 'VALUES.No')
  expect(local.getByRole('definition')).toHaveTextContent('first line second line')
  expect(local.getByRole('definition')).toBeVisible()
  await user.clear(search)
  expect(local.getByText(/first line/)).not.toBeVisible()
  expect(local.getByText('C:/work/project with spaces')).toBeVisible()
  await user.type(search, 'with spaces')
  expect(local.queryByRole('definition')).not.toBeInTheDocument()
  await user.clear(search)
  expect(local.getByText('C:/work/project with spaces')).toBeVisible()
  expect(container.querySelectorAll('input, textarea, [contenteditable="true"]')).toHaveLength(1)
})

it('keeps a readable file available when the other file fails', async () => {
  mockConfig(Promise.resolve(Response.json({ diagnostics: [], files: [
    { path: 'pi-argonauts.toml', entries: [{ key: 'local_file', value: 'config.toml' }], error: null },
    { path: 'config.toml', entries: [], error: '本机配置无法读取' },
  ] })))
  render(<ConfigPanel />)
  const user = await openFiles()
  await user.click(screen.getByRole('button', { name: 'config.toml' }))
  expect(within(screen.getByRole('region', { name: 'config.toml' })).getByRole('alert')).toHaveTextContent('本机配置无法读取')
  await user.click(screen.getByRole('button', { name: 'pi-argonauts.toml' }))
  expect(within(screen.getByRole('region', { name: 'pi-argonauts.toml' })).getByRole('definition')).toHaveTextContent('config.toml')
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
  mockConfig(Promise.resolve(Response.json({ diagnostics: [], files: [{ path: 'config.toml', entries, error: null }] })))
  render(<ConfigPanel />)
  await openFiles()
  const file = within(await screen.findByRole('region', { name: 'config.toml' }))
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
  mockConfig(Promise.resolve(Response.json({ diagnostics: [], files: [{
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
  const top = within(file)
  expect(top.getByText('local_file').compareDocumentPosition(top.getByText('core')) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
  expect(within(file).getByText('data', { exact: true }).nextElementSibling).toHaveTextContent('state')
  const mixed = within(file).getByText('mixed', { exact: true }).closest('details')!
  expect(within(mixed).getAllByRole('definition').map(item => item.textContent)).toEqual(['first', 'second'])
})

it('shows startup blockers, differences by key and successful writes above the read-only files', async () => {
  const diagnostics = [
    { kind: 'source', key: 'features.docs.root', message: '', sources: [['docs/setup.toml', '']],
      comparison: { ...comparison, state: 'unset', effective: null, local: '"/*unset*/"', overridden: false } },
    { ...source, comparison },
    { ...source, key: 'features.translate.languages', comparison: { ...comparison, conflict: true, overridden: false } },
    { kind: 'added', key: 'features.docs.root', message: '已创建占位符', sources: [] },
    { kind: 'filled', key: 'features.docs.output', message: '已填入初始值', sources: [['docs/setup.toml', 'out']] },
    { kind: 'override', key: 'features.shell.command', message: '保留本机值', sources: [['local.toml', 'custom'], ['setup.toml', 'default']] },
    { kind: 'dependency', key: 'features.docs.input', message: '依赖 features.docs.root', sources: [] },
    { kind: 'unset', key: 'features.docs.root', message: '需要填写', sources: [] },
    { kind: 'conflict', key: 'features.translate.languages', message: '数组顺序不同', sources: [['one/setup.toml', '["en", "zh"]'], ['two/setup.toml', '["zh", "en"]']] },
    { kind: 'error', key: '', message: '声明格式错误', sources: [['broken/setup.toml', '']] },
    { kind: 'required', key: 'environment.core.node', message: '缺少 Node.js 入口', sources: [] },
  ]
  mockConfig(Promise.resolve(Response.json({ diagnostics, files: [
    { path: 'local.toml', entries: [{ key: 'features.shell.command', value: 'custom' }], error: null },
  ] })))
  const user = userEvent.setup()
  render(<ConfigPanel configOnly />)
  const panel = within(await screen.findByRole('region', { name: '配置诊断' }))
  const group = (name: string) => within(panel.getByRole('group', { name }))
  expect(screen.getByText('仅配置模式')).toBeVisible()
  expect(screen.getByText(/启动快照|配置修改后|重启 Pi-Argonauts/)).toHaveTextContent('重启')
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
  expect(within(sources.getByRole('group', { name: 'features.docs.root' })).getByText('docs/setup.toml')).toBeVisible()
  const pending = () => group('待填项').getByText('features.docs.root')
  await user.click(group('待填项').getByText('待填项'))
  expect(pending()).not.toBeVisible()
  const filter = panel.getByRole('button', { name: '仅看异常', pressed: false })
  await user.click(filter)
  expect(within(blockers).getByText('缺少 Node.js 入口')).toBeVisible()
  expect(pending()).toBeVisible()
  for (const name of ['配置错误', '配置声明冲突', '引用依赖']) expect(panel.getByRole('group', { name })).toBeVisible()
  for (const name of ['本机覆盖', '本次新增', '本次填充']) expect(panel.queryByRole('group', { name })).not.toBeInTheDocument()
  const filtered = group('声明来源')
  expect(filtered.getByText('root')).toBeVisible()
  expect(filtered.getByText('languages')).toBeVisible()
  expect(filtered.queryByRole('group', { name: source.key })).not.toBeInTheDocument()
  await user.click(panel.getByRole('button', { name: '仅看异常', pressed: true }))
  expect(pending()).not.toBeVisible()
  expect(group('本次新增').getByText('已创建占位符')).toBeVisible()
  expect(group('声明来源').getByText('output')).toBeVisible()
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
  mockConfig(Promise.resolve(Response.json({ files: [], diagnostics })))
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
  mockConfig(Promise.resolve(Response.json({ files: [], diagnostics })))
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
  mockConfig(Promise.resolve(Response.json({ files: [], diagnostics })))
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
  mockConfig(Promise.resolve(Response.json({ files: [], diagnostics: [
    { ...source, comparison: { ...comparison, local: 'private', ...invalid } },
  ] })))
  render(<ConfigPanel />)
  expect(await screen.findByRole('alert')).toHaveTextContent('配置响应无效。')
  expect(screen.queryByText('private')).not.toBeInTheDocument()
})

it('keeps parser excerpts out of malformed key errors', async () => {
  mockConfig(Promise.resolve(Response.json({ diagnostics: [], files: [{
    path: 'local.toml', entries: [{ key: 'core["private\\q"]', value: 'private' }], error: null,
  }] })))
  render(<ConfigPanel />)
  expect(await screen.findByRole('alert')).toHaveTextContent('配置键格式无效。')
  expect(screen.queryByText(/private/)).not.toBeInTheDocument()
})

it('rejects malformed source pairs without showing a partial or raw response', async () => {
  mockConfig(Promise.resolve(Response.json({ files: [], diagnostics: [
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
  mockConfig(Promise.resolve(Response.json({ files, diagnostics: [] })))
  render(<ConfigPanel />)
  await openFiles()
  expect(await screen.findByText(message)).toBeVisible()
  expect(screen.queryByRole('alert')).not.toBeInTheDocument()
})
