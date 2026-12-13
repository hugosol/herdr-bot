import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import {
  existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, symlinkSync, writeFileSync,
} from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { fileURLToPath } from 'node:url'

const script = fileURLToPath(new URL('./migrate-suites.mjs', import.meta.url))
const omp = { id: 'Stable_42', name: '工具 · OMP', harness: 'omp' }
const pi = { id: 'tools-pi', name: '工具 · Pi', harness: 'pi', codemode: 'only' }

function fixture(t, suites) {
  const owner = mkdtempSync(join(tmpdir(), 'suite-migration-'))
  t.after(() => rmSync(owner, { recursive: true, force: true }))
  const root = join(owner, 'meta-data')
  mkdirSync(root)
  writeFileSync(join(root, 'suites.json'), ` ${JSON.stringify({ suites }, null, 2).replaceAll('\n', '\r\n')}\r\n`)
  return root
}

function run(root) {
  const result = spawnSync(process.execPath, [script, root], { encoding: 'utf8', cwd: tmpdir() })
  assert.ifError(result.error)
  return result
}

function rejected(root, message) {
  const before = readFileSync(join(root, 'suites.json'))
  const files = readdirSync(root).sort()
  const result = run(root)
  assert.equal(result.status, 1, result.stdout)
  assert.match(result.stderr, message)
  assert.deepEqual(readFileSync(join(root, 'suites.json')), before)
  assert.deepEqual(readdirSync(root).sort(), files)
}

function resource(root, kind, id, config) {
  mkdirSync(join(root, kind), { recursive: true })
  const content = JSON.stringify({ name: id, description: '原始说明', config })
  writeFileSync(join(root, kind, `${id}.json`), content)
}

// S1: the CLI owns the catalog cutover, never the Task, Chat or native stores.
test('migrates two hosts sharing a resource, backs up exact bytes and retains relative assets', t => {
  const variable = '${features.suite.skills.missing}/tools'
  const root = fixture(t, [
    {
      ...omp, skills: [{ kind: 'skill', path: 'skills/one' }, { kind: 'collection', path: variable }],
      extensions: ['../extension', 'C:\\tools\\entry.ts'], mcp: ['shared'], lsp: ['server'], dap: ['debug'],
    },
    { ...pi, skills: ['../skills/two'], prompts: ['prompts/a.md', '/absolute/b.md'], mcp: ['shared'] },
    { ...omp, id: 'bare', name: 'Custom · Pi' },
  ])
  const original = readFileSync(join(root, 'suites.json'))
  const shared = {
    command: './bin/server', cwd: '../workspace', args: ['../literal'], env: { ROOT: './literal' },
    url: 'https://example.invalid', future: { command: './unchanged' },
  }
  resource(root, 'mcp', 'shared', shared)
  resource(root, 'lsp', 'server', { command: 'tsserver', cwd: 'work', args: ['--stdio'] })
  resource(root, 'dap', 'debug', { command: '..\\bin\\debug', cwd: './literal', launchDefaults: { program: '${port}' } })
  mkdirSync(join(root, 'mcp', 'bin'))
  const asset = Buffer.from([0, 255, 1, 2])
  writeFileSync(join(root, 'mcp', 'bin', 'server'), asset)
  writeFileSync(join(root, 'mcp', 'unused.json'), 'not selected\r\n')
  const sourceFiles = ['mcp/shared.json', 'lsp/server.json', 'dap/debug.json', 'mcp/unused.json']
  const sources = sourceFiles.map(path => [path, readFileSync(join(root, path))])
  for (const path of ['tasks.json', 'history.json', 'auth.json']) writeFileSync(join(root, path), 'Stable_42\r\n')

  const result = run(root)
  assert.equal(result.status, 0, result.stderr)
  const backup = join(root, 'suites-backup')
  assert.deepEqual(readFileSync(join(backup, 'suites.json')), original)
  assert.equal(existsSync(join(root, 'suites.json')), false)
  for (const [path, bytes] of sources) {
    assert.deepEqual(readFileSync(join(backup, path)), bytes)
    assert.equal(existsSync(join(root, path)), false)
  }
  for (const path of ['tasks.json', 'history.json', 'auth.json']) {
    assert.equal(readFileSync(join(root, path), 'utf8'), 'Stable_42\r\n')
    assert.equal(existsSync(join(backup, path)), false)
  }
  for (const dir of [root, backup]) assert.deepEqual(readFileSync(join(dir, 'mcp', 'bin', 'server')), asset)
  const packages = join(root, 'suites')
  const json = (id, name) => JSON.parse(readFileSync(join(packages, id, `${name}.json`), 'utf8'))
  assert.deepEqual(readdirSync(packages).sort(), ['Stable_42', 'bare', 'tools-pi'])
  assert.deepEqual(json(omp.id, 'suite'), {
    name: '工具', harness: 'omp', skills: ['../../skills/one', variable], extensions: ['../../../extension', 'C:\\tools\\entry.ts'],
  })
  assert.deepEqual(json(pi.id, 'suite'), {
    name: '工具', harness: 'pi', skills: ['../../../skills/two'], extensions: [],
    prompts: ['../../prompts/a.md', '/absolute/b.md'], codemode: 'only',
  })
  assert.deepEqual(readdirSync(join(packages, 'bare')), ['suite.json'])
  assert.deepEqual(json('bare', 'suite'), { name: 'Custom · Pi', harness: 'omp', skills: [], extensions: [] })
  for (const id of [omp.id, pi.id]) {
    assert.deepEqual(json(id, 'mcp'), { mcpServers: { shared: { ...shared, command: '../../mcp/bin/server', cwd: '../../workspace' } } })
  }
  assert.deepEqual(json(omp.id, 'lsp'), { servers: { server: { command: 'tsserver', cwd: '../../lsp/work', args: ['--stdio'] } } })
  assert.deepEqual(json(omp.id, 'dap'), { adapters: { debug: { command: '../../bin/debug', cwd: './literal', launchDefaults: { program: '${port}' } } } })
  writeFileSync(join(packages, omp.id, 'mcp.json'), 'edited')
  assert.equal(run(root).status, 1)
  assert.equal(readFileSync(join(packages, omp.id, 'mcp.json'), 'utf8'), 'edited')
  assert.equal(json(pi.id, 'mcp').mcpServers.shared.command, '../../mcp/bin/server')
  assert.deepEqual(readFileSync(join(backup, 'suites.json')), original)
})

test('preserves native server IDs, unresolved configuration keys and large numeric literals', t => {
  const root = fixture(t, [{ ...pi, mcp: ['__proto__'] }])
  mkdirSync(join(root, 'mcp'))
  writeFileSync(join(root, 'mcp', '__proto__.json'), '{"config":{"command":"${missing}/exe","cwd":"${root}","value":9007199254740993}}')
  const result = run(root)
  assert.equal(result.status, 0, result.stderr)
  const text = readFileSync(join(root, 'suites', pi.id, 'mcp.json'), 'utf8')
  assert.match(text, /9007199254740993/)
  const servers = JSON.parse(text).mcpServers
  assert.deepEqual(Object.keys(servers), ['__proto__'])
  assert.equal(servers.__proto__.command, '${missing}/exe')
  assert.equal(servers.__proto__.cwd, '${root}')
})

for (const directory of ['suites', 'suites-backup']) {
  test(`does not merge or overwrite an existing ${directory} directory`, t => {
    const root = fixture(t, [omp])
    mkdirSync(join(root, directory))
    rejected(root, /overwrite/)
    const sentinel = join(root, directory, 'suites.json')
    writeFileSync(sentinel, 'user-owned')
    rejected(root, /overwrite/)
    assert.equal(readFileSync(sentinel, 'utf8'), 'user-owned')
  })
}

for (const [label, invalid, message] of [
  ['path traversal', { ...pi, id: '../escape' }, /Invalid Suite ID/],
  ['case-folded collision', { ...pi, id: 'stable_42' }, /Conflicting Suite ID/],
  ['undeclared resource', { ...pi, mcp: ['missing'] }, /missing/],
  ['duplicate selection', { ...pi, mcp: ['shared', 'shared'] }, /Duplicate/],
  ['foreign host field', { ...pi, dap: ['debug'] }, /dap/],
  ['malformed source', { ...omp, id: 'bad', skills: [{ kind: 'skill' }] }, /path/],
]) {
  test(`rejects ${label} before publishing any packages or moving originals`, t => {
    const root = fixture(t, [omp, invalid])
    resource(root, 'mcp', 'shared', { command: 'node' })
    rejected(root, message)
    assert.equal(JSON.parse(readFileSync(join(root, 'mcp', 'shared.json'), 'utf8')).config.command, 'node')
  })
}

test('rejects corrupt or ambiguous resource documents without replacing them', t => {
  const root = fixture(t, [{ ...omp, mcp: ['bad'] }])
  mkdirSync(join(root, 'mcp'))
  const file = join(root, 'mcp', 'bad.json')
  for (const bytes of [Buffer.from([255]), Buffer.from('{"config":[],"config":{}}'), Buffer.from('{"config":[]}')]) {
    writeFileSync(file, bytes)
    rejected(root, /bad\.json/)
    assert.deepEqual(readFileSync(file), bytes)
  }
})

test('rejects a linked catalog or nested asset without copying or retiring the target', t => {
  const root = fixture(t, [omp])
  const outside = join(root, '..', 'other')
  mkdirSync(outside)
  writeFileSync(join(outside, 'secret.json'), 'private')
  const link = join(root, 'mcp')
  symlinkSync(outside, link, 'junction')
  rejected(root, /mcp/)
  rmSync(link)
  mkdirSync(link)
  symlinkSync(outside, join(link, 'asset'), 'junction')
  rejected(root, /asset/)
  assert.equal(readFileSync(join(outside, 'secret.json'), 'utf8'), 'private')
})
