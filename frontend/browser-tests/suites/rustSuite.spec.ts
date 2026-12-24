import fs from 'node:fs'
import path from 'node:path'
import { expect, test } from '@playwright/test'
import { fixtureAgentId, startServer } from '../support/support'
import { jsonPost, switchToTaskList } from '../support/ui'

// Exercise the shipped package through the editors, public HTTP and the Herdr CLI.
// The controlled host records delivery, not OMP's execution of the resources.
test('Rust Suite is OMP-only and rebinds project skills on Agent launch and resume without implicit input', async ({ page }) => {
  const server = await startServer({ herdr: {} })
  try {
    const root = path.dirname(server.configPath)
    const toolkit = path.join(root, 'isolated toolkit')
    const rust = path.join(toolkit, 'rust-suite')
    const fixed = path.join(rust, 'generated', 'skills')
    const workspace = path.join(root, 'workspace')
    const member = path.join(workspace, 'member')
    const project = path.join(workspace, '.omp', 'rust-skills')
    fs.cpSync(new URL('../../../meta-data/suites/rust-omp', import.meta.url),
      path.join(root, 'meta-data', 'suites', 'rust-omp'), { recursive: true })
    const mattPocock = path.join(root, 'matt-pocock')
    const extraSkills = [
      'engineering/grill-with-docs',
      'engineering/improve-codebase-architecture',
      'productivity/grilling',
      'engineering/domain-modeling',
      'engineering/codebase-design',
    ]
    const memory = path.join(root, 'codebase-memory')
    const codelldb = path.join(root, 'codelldb')
    fs.appendFileSync(server.localConfigPath, `
[core.agent]
toolkit = '${toolkit}'
[features.suite.skills]
matt_pocock_skills = '${mattPocock}'
[features.suite.mcp]
codebase_memory_mcp = '${memory}'
[features.suite.dap]
codelldb = '${codelldb}'
`)
    fs.mkdirSync(member, { recursive: true })
    fs.writeFileSync(path.join(workspace, 'Cargo.toml'), '[workspace]\nmembers = ["member"]\n')
    fs.writeFileSync(path.join(member, 'Cargo.toml'), '[package]\nname = "member"\nversion = "0.1.0"\n[dependencies]\nserde = "1"\n')
    await server.restart()
    await page.goto(server.baseURL)
    await page.getByTestId('tab-suite').click()
    await page.getByRole('button', { name: / · rust-omp$/ }).click()
    await page.getByRole('button', { name: '编辑 Suite', exact: true }).click()
    await page.getByRole('button', { name: 'Skills', exact: true }).click()
    await expect(page.getByRole('textbox', { name: 'skill 路径', exact: true }))
      .toHaveValue([
        '${core.agent.toolkit}/rust-suite/generated/skills',
        '${cwd}/.omp/rust-skills',
        ...extraSkills.map(skill => '${features.suite.skills.matt_pocock_skills}/' + skill),
      ].join('\n'))
    await page.getByRole('button', { name: '取消编辑', exact: true }).click()
    await page.getByTestId('tab-tasks').click()
    await page.getByTestId('task-create-open').click()
    await page.getByTestId('task-name').fill('Rust workspace')
    await page.getByTestId('task-skill').selectOption('code-review')
    await page.getByTestId('task-next').click()
    const choice = page.getByTestId('task-suite')
    await choice.selectOption('rust-omp')
    await page.getByTestId('task-next').click()
    await page.getByTestId('save-task').click()
    await expect(page.getByTestId('task-dialog')).toBeHidden()
    const { tasks: [task] } = await server.getTasks()
    expect(task).toMatchObject({ harness: 'omp', suite: 'rust-omp', skill: 'code-review' })
    await switchToTaskList(page)
    await page.getByTestId('task-edit').click()
    await page.getByTestId('task-harness').selectOption('pi')
    await page.getByTestId('task-next').click()
    await expect(choice.locator('option[value="rust-omp"]')).toBeDisabled()
    await expect(page.getByTestId('task-suite-issue')).toContainText('不适用于 pi')
    await page.getByTestId('task-cancel').click()

    const post = (endpoint: string, body: unknown) => jsonPost(server.baseURL, endpoint, body)
    await post('/api/docks', { id: 'workspace', path: workspace })
    await post('/api/docks', { id: 'member', path: member })
    async function launch(dock: string, id: string, sendInitialMessage: boolean) {
      const cwd = dock === 'workspace' ? workspace : member
      const native = path.join(root, `${id}.jsonl`)
      fs.writeFileSync(native, `${JSON.stringify({ type: 'session', version: 3, id, cwd })}\n`)
      server.setHerdrBehavior({ native_session: { source: 'herdr:omp', agent: 'omp', kind: 'path', value: native }, native_cwd: cwd })
      const selection = { dock, taskId: task.id }
      const { agentNo } = await post('/api/agents/preview', selection)
      const job = await post('/api/agents', { ...selection, agentNo, sendInitialMessage, input: 'Check ownership' })
      await expect.poll(async () => (await (await page.request.get(`${server.baseURL}/api/agents/${job.launchId}`)).json()).stage).toBe('succeeded')
      return native
    }

    function delivered(skills: string[]) {
      const start = server.herdrCalls().findLast(call => call.kind === 'agent_start')!
      expect(start.agent_kind).toBe('omp')
      const args = start.args as string[]
      const paths = (flag: string) => args.flatMap((arg, i) => arg === flag ? [path.normalize(args[i + 1])] : [])
      expect(args).toContain('--no-skills')
      expect(paths('--skill')).toEqual([...skills, ...extraSkills.map(skill => path.join(mattPocock, skill))])
      const extensions = paths('--extension')
      expect(extensions.filter(entry => entry.startsWith(toolkit))).toEqual([
        path.join(rust, 'omp.ts'), path.join(rust, 'generated'),
        path.join(toolkit, 'entrypoints', 'omp-auto', 'codebase-tools.ts'),
      ])
      const mcp = extensions.find(entry => fs.existsSync(path.join(entry, '.mcp.json')))!
      const { mcpServers } = JSON.parse(fs.readFileSync(path.join(mcp, '.mcp.json'), 'utf8'))
      expect(mcpServers.actionbook.command).toBe('actionbook-mcp')
      const graph = mcpServers['codebase-memory-mcp']
      expect(path.normalize(graph.command)).toBe(path.join(memory, 'codebase-memory-mcp.exe'))
      expect(graph.args).toEqual(['--ui=true', '--port=9749'])
      const [plugin] = paths('--plugin-dir')
      const { adapters } = JSON.parse(fs.readFileSync(path.join(plugin, 'dap.json'), 'utf8'))
      expect(path.normalize(adapters.codelldb.command)).toBe(path.join(codelldb, 'extension', 'adapter', 'codelldb.exe'))
      expect(adapters.codelldb).toMatchObject({
        connectMode: 'stdio', languages: ['rust'], fileTypes: ['.rs'], rootMarkers: ['Cargo.toml'],
        launchDefaults: { request: 'launch', sourceLanguages: ['rust'], stopOnEntry: true, terminal: 'console' },
        attachDefaults: { request: 'attach', sourceLanguages: ['rust'] },
      })
      const lsp = JSON.parse(fs.readFileSync(path.join(plugin, 'lsp.json'), 'utf8'))
      expect(lsp.servers['rust-analyzer']).toMatchObject({ command: 'rust-analyzer', fileTypes: ['.rs'], rootMarkers: expect.arrayContaining(['Cargo.toml']) })
      return args
    }

    const inputs = () => server.herdrCalls().filter(call => ['connect_input', 'agent_input', 'agent_prompt'].includes(String(call.kind))).map(call => call.input)
    const native = await launch('workspace', 'rust-original', true)
    delivered([fixed])
    const initial = [{ name: 'code-review', args: '', instructions: 'Check ownership' }]
    expect(inputs()).toEqual(initial)
    expect(fs.existsSync(project)).toBe(false)
    const agentId = fixtureAgentId(server, 'rust-original')
    fs.mkdirSync(project, { recursive: true })
    await server.restart()
    const restored = await post('/api/agents/resume', { agentId, sessionId: 'rust-original', harness: 'omp' })
    expect(restored).toMatchObject({ outcome: 'restored', actualCwd: workspace, degradations: [] })
    expect(delivered([fixed, project]).slice(-2)).toEqual(['--resume', native])
    await launch('workspace', 'rust-new', false)
    delivered([fixed, project])
    await launch('member', 'rust-member', false)
    delivered([fixed])
    expect(fs.existsSync(path.join(member, '.omp', 'rust-skills'))).toBe(false)
    expect(inputs()).toEqual(initial)
  } finally {
    await server.cleanup()
  }
})
