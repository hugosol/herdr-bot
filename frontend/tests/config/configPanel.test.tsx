import { render, screen, within } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import userEvent from '@testing-library/user-event'
import { ConfigPanel } from '../../src/config/ConfigPanel'

function mockConfig(response: Promise<Response>) {
  vi.stubGlobal('fetch', vi.fn((url: string, init?: RequestInit) => {
    if (url === '/api/config/source' && (init?.method ?? 'GET') === 'GET') return response
    throw new Error(`Unexpected request: ${init?.method ?? 'GET'} ${url}`)
  }))
}

afterEach(() => vi.unstubAllGlobals())

it('shows read-only key/value pairs under their file paths, including when another file fails', async () => {
  mockConfig(Promise.resolve(Response.json({ files: [
    { path: 'C:/bot/herdr-bot.toml', entries: [{ key: 'mdns.enabled', value: false }, { key: 'tasks.limit', value: 0 }], error: null },
    { path: 'C:/bot/config.local.toml', entries: [{ key: 'core.roots.project', value: 'C:/work/project with spaces' }, { key: 'core.values.note', value: 'first line\nsecond line' }, { key: 'core.values.extra', value: ['one', { nested: true }] }, { key: 'core.values.empty', value: {} }], error: null },
    { path: 'C:/bot/task-options.toml', entries: [], error: 'Task 目录无法读取' },
  ] })))
  const { container } = render(<ConfigPanel />)
  const main = within(await screen.findByRole('region', { name: 'C:/bot/herdr-bot.toml' }))
  expect(main.getAllByRole('term').map(term => term.textContent)).toEqual(['enabled', 'limit'])
  expect(main.getAllByRole('definition').map(value => value.textContent)).toEqual(['false', '0'])
  const local = within(screen.getByRole('region', { name: 'C:/bot/config.local.toml' }))
  expect(local.getAllByRole('term').map(term => term.textContent)).toEqual(['project', 'note', '[0]', 'nested', 'empty'])
  expect(local.getAllByRole('definition').map(value => value.textContent)).toEqual(['C:/work/project with spaces', 'first line\nsecond line', 'one', 'true', '{}'])
  expect(within(screen.getByRole('region', { name: 'C:/bot/task-options.toml' })).getByRole('alert')).toHaveTextContent('Task 目录无法读取')
  expect(container.querySelector('input, textarea, [contenteditable="true"]')).not.toBeInTheDocument()
})

it('keeps array members and nested lists together and distinguishes literal keys from paths', async () => {
  const quoted = 'quote"[0]\\name'
  const entries = [
    { key: 'agents[0].id', value: 'omp' },
    { key: 'agents[0].label', value: 'oh-my-pi' },
    { key: 'agents[1].id', value: 'pi' },
    { key: 'agents[1].label', value: 'Pi' },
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
  mockConfig(Promise.resolve(Response.json({ files: [{ path: 'task-options.toml', entries, error: null }] })))
  render(<ConfigPanel />)
  const file = within(await screen.findByRole('region', { name: 'task-options.toml' }))
  const agentsSummary = file.getByText('agents', { exact: true })
  const agents = within(agentsSummary.closest('details')!)
  for (const [index, id, label] of [['[0]', 'omp', 'oh-my-pi'], ['[1]', 'pi', 'Pi']]) {
    const member = within(agents.getByText(index, { exact: true }).closest('details')!)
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
  await user.click(agentsSummary)
  expect(agents.getByText('oh-my-pi')).not.toBeVisible()
  expect(thinking.getByText('high')).toBeVisible()
  await user.click(agentsSummary)
  expect(agents.getByText('oh-my-pi')).toBeVisible()
})

it('places root values before groups without reordering mixed array members', async () => {
  mockConfig(Promise.resolve(Response.json({ files: [{
    path: 'herdr-bot.toml', error: null, entries: [
      { key: 'core.agent_host.active', value: 'app' },
      { key: 'core.roots.data', value: 'state' },
      { key: 'core.values.mixed[0].id', value: 'first' },
      { key: 'local_file', value: 'config.local.toml' },
      { key: 'core.values.mixed[1]', value: 'second' },
      { key: 'core.server.listen_addr', value: '127.0.0.1:18787' },
    ],
  }] })))
  render(<ConfigPanel />)
  const file = await screen.findByRole('region', { name: 'herdr-bot.toml' })
  const root = file.querySelector(':scope > .config-panel__tree')!
  expect(Array.from(root.children, child => child.firstElementChild?.textContent)).toEqual([
    'local_file', 'core',
  ])
  expect(within(file).getByText('data', { exact: true }).nextElementSibling).toHaveTextContent('state')
  const mixed = within(file).getByText('mixed', { exact: true }).closest('details')!
  expect(within(mixed).getAllByRole('definition').map(item => item.textContent)).toEqual(['first', 'second'])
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
  { files: [{ path: 'C:/bot/config.local.toml', entries: [], error: null }], message: '此文件没有配置项。' },
])('reports an empty result as "$message"', async ({ files, message }) => {
  mockConfig(Promise.resolve(Response.json({ files })))
  render(<ConfigPanel />)
  expect(await screen.findByText(message)).toBeVisible()
  expect(screen.queryByRole('alert')).not.toBeInTheDocument()
})
