import { test } from 'node:test'
import assert from 'node:assert/strict'
import { execFile, spawnSync } from 'node:child_process'
import { promisify } from 'node:util'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, watch, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join, relative, resolve } from 'node:path'
import { once } from 'node:events'

const backend = resolve(import.meta.dirname, '../backend')
const binary = resolve(backend, process.env.CARGO_TARGET_DIR ?? 'target', 'debug/examples',
  `migrate-distributed-configuration${process.platform === 'win32' ? '.exe' : ''}`)
const trending = 'task-18ef0d9e20740580-0'
const first = 'task-18e318b13b71a8bc-0'
const second = 'task-18e319d73777fc6c-1'
const task = id => ({ id, name: '自定义', chatName: '{task.name}', group: 'Local', suite: 'independent',
  agent: 'omp', taskType: 'normal', model: 'default', thinking: 'default', skill: null, prompt: 'custom' })
const doc = (...tasks) => JSON.stringify({ tasks })
const json = file => JSON.parse(readFileSync(file, 'utf8'))
const snapshot = dir => Object.fromEntries(readdirSync(dir, { recursive: true, withFileTypes: true })
  .filter(entry => entry.isFile()).map(entry => {
    const file = join(entry.parentPath, entry.name)
    return [relative(dir, file), readFileSync(file)]
  }))

function fixture(t, local) {
  const temp = mkdtempSync(join(tmpdir(), 'herdr migration '))
  t.after(() => rmSync(temp, { recursive: true, force: true }))
  const root = join(temp, 'offline copy')
  const backup = join(temp, 'backup')
  function write(file, content) {
    const path = join(root, file)
    mkdirSync(dirname(path), { recursive: true })
    writeFileSync(path, content)
    return path
  }
  const main = write('herdr-bot.toml', `local_file = '${local}'\n`)
  const machine = write(local, "core.node = 'node'\ncore.server.listen_addr = '127.0.0.1:18787'\n")
  const tasks = write('meta-data/tasks.json', doc())
  for (const id of ['scrapling-pi', 'codebase-exploration-omp', 'pi-codemode-pi', 'independent']) {
    write(`meta-data/suites/${id}/suite.json`, JSON.stringify({ name: id, harness: 'omp' }))
  }
  const output = id => join(root, 'meta-data/suites', id, 'tasks.json')
  const paths = ['--root', root, '--backup-directory', backup]
  const monitored = (...args) => promisify(execFile)(binary, [...paths, ...args], { cwd: temp })
  function run(args = [], ok = true) {
    const result = spawnSync(binary, [...paths, ...args], { cwd: temp, encoding: 'utf8' })
    if (result.error) throw result.error
    assert.equal(result.status, ok ? 0 : 1, result.stderr + result.stdout)
    return result.stdout + result.stderr
  }
  const revision = () => run().match(/revision: ([a-f0-9]{64})/)[1]
  const apply = (token, ok) => run(['--apply', token, '--confirm-stopped'], ok)
  const restore = (token, ok) => run(['--restore', token, '--confirm-stopped'], ok)
  return { root, backup, temp, main, machine, tasks, output, write, run, revision, apply, restore, monitored }
}

for (const local of ['config.local.toml', 'config.toml']) {
  test(`${local}: no obsolete keys, same values, and conflicts do not overwrite overrides`, t => {
    const f = fixture(t, local)
    const original = snapshot(f.temp)
    assert.match(f.run(), /无需变更/)
    assert.deepEqual(snapshot(f.temp), original)
    writeFileSync(f.machine, "core.roots.myhub = 'old-private'\nfeatures.roots.myhub = 'new-private'\n")
    const before = snapshot(f.temp)
    const conflict = f.apply('unknown', false)
    assert.match(conflict, /core.roots.myhub.*features.roots.myhub/)
    assert.doesNotMatch(conflict, /old-private|new-private/)
    assert.deepEqual(snapshot(f.temp), before)
    writeFileSync(f.machine, "core.roots.myhub = 'same'\nfeatures.roots.myhub = 'same'\n")
    f.apply(f.revision())
    assert.equal(readFileSync(f.machine, 'utf8').match(/myhub/g).length, 1)
    assert.match(f.run(), /无需变更/)
  })

  test(`${local}: only original IDs move, no unrelated writes, rerun and restore exact bytes`, async t => {
    const f = fixture(t, local)
    writeFileSync(f.main, `local_file = '${local}'\noperations.start.script = '\${core.operations.streaming}/run'\nzones.create_parent_directory = '\${core.roots.zone_parent}'\n`)
    writeFileSync(f.machine, readFileSync(f.machine, 'utf8') + `[core.values]
api_url = 'http://127.0.0.1:1'
[core.roots]
project = '.'
zone_parent = 'my-zones'
myhub = 'my-repos'
[core.operations]
streaming = 'my-stream'
[core.chat.pi-durable]
auth_file = 'private/auth.json'
native_workflow = { module = 'custom.mjs' }
`)
    const custom = { ...task(trending), prompt: '${core.roots.myhub} $${core.roots.myhub} ${core.values.api_url}', custom: { nested: [1, false] } }
    const unrelated = { ...task('not-in-plan'), name: 'GitHub Trending 推荐', suite: 'scrapling-pi' }
    writeFileSync(f.tasks, doc(task(second), custom, unrelated, task(first)))
    const existing = task('pre-existing')
    const pack = f.output('codebase-exploration-omp')
    writeFileSync(pack, doc(existing))
    const bot = f.write('meta-data/bots/user.json', '{"description":"${core.roots.myhub}","task_id":"not-in-plan"}')
    const map = f.write('meta-data/workflow-maps/a.json', '{"nodes":{"A":{"input":"${core.roots.myhub}"}}}')
    const native = f.write('meta-data/suites/independent/mcp.json', '{"mcpServers":{"tool":{"command":"${core.roots.myhub}/tool","args":["${core.roots.myhub}"]}}}')
    f.write('private/auth.json', 'not a configuration document')
    f.write('.data/history.json', 'unrelated')
    f.write('meta-data/suites/independent/extra.md', 'keep')
    const before = snapshot(f.root)
    const token = f.revision()
    assert.deepEqual(snapshot(f.root), before)
    assert.equal(existsSync(f.backup), false)
    assert.match(f.run(['--apply', token], false), /停服/)
    assert.equal(existsSync(f.backup), false)
    const events = []
    const watcher = watch(f.temp, { recursive: true }, (_, file) => {
      if (file?.startsWith('barrier-')) watcher.emit(file)
      else if (file) events.push(resolve(f.temp, file))
    })
    t.after(() => watcher.close())
    let sequence = 0
    async function drain() {
      const marker = `barrier-${++sequence}`
      const drained = once(watcher, marker, { signal: AbortSignal.timeout(3000) })
      writeFileSync(join(f.temp, marker), 'flush')
      await drained
    }
    await drain()
    await f.monitored('--apply', token, '--confirm-stopped')
    await drain()
    const moved = f.output('scrapling-pi')
    assert.deepEqual(json(pack).tasks, [existing, task(second), task(first)])
    assert.deepEqual(json(moved).tasks, [{ ...custom, prompt: '${features.roots.myhub} $${core.roots.myhub} ${core.values.api_url}' }])
    assert.deepEqual(json(f.tasks).tasks, [unrelated])
    assert.equal(existsSync(f.output('pi-codemode-pi')), false)
    assert.equal(json(bot).description, '${features.roots.myhub}')
    assert.equal(json(map).nodes.A.input, '${features.roots.myhub}')
    assert.deepEqual(json(native).mcpServers.tool, { command: '${features.roots.myhub}/tool', args: ['${core.roots.myhub}'] })
    const main = readFileSync(f.main, 'utf8')
    assert.match(main, /features.operations.streaming/)
    assert.match(main, /features.roots.zone_parent/)
    const machine = readFileSync(f.machine, 'utf8')
    assert.doesNotMatch(machine, /api_url/)
    for (const value of ['node', '127.0.0.1:18787', 'my-zones', 'my-stream', 'my-repos', 'custom.mjs', 'private/auth.json']) assert.ok(machine.includes(value))
    const touched = [f.main, f.machine, f.tasks, pack, moved, bot, map, native].map(file => relative(f.root, file))
    assert.deepEqual(json(join(f.backup, 'manifest.json')).map(v => v.path.replaceAll('\\', '/')).sort(), touched.map(p => p.replaceAll('\\', '/')).sort())
    const current = snapshot(f.root)
    for (const [file, bytes] of Object.entries(before)) if (!touched.includes(file)) assert.deepEqual(current[file], bytes)
    assert.ok(events.includes(f.tasks))
    const published = new Set(touched.map(name => join(f.root, name)))
    const directories = new Set([...published].map(dirname))
    for (const file of events) {
      if (file === f.backup || dirname(file) === f.backup || directories.has(file)) continue
      assert.ok(published.has(file.replace(/\.tmp-\d+-\d+$/, '')), file)
    }
    events.length = 0
    assert.match((await f.monitored('--apply', token, '--confirm-stopped')).stdout, /无需变更/)
    assert.match((await f.monitored()).stdout, /无需变更/)
    await drain()
    assert.deepEqual(events, [])
    assert.deepEqual(snapshot(f.root), current)
    writeFileSync(moved, doc(task('changed-on-site')))
    const changed = snapshot(f.root)
    assert.match(f.apply(token, false), /变化/)
    assert.match(f.restore(token, false), /变化/)
    assert.deepEqual(snapshot(f.root), changed)
    writeFileSync(moved, current[relative(f.root, moved)])
    const saved = join(f.backup, '0.original')
    const original = readFileSync(saved)
    writeFileSync(saved, 'corrupt backup')
    assert.match(f.restore(token, false), /备份已变化/)
    assert.deepEqual(snapshot(f.root), current)
    writeFileSync(saved, original)
    // A stopped run may have published only a prefix of the plan.
    writeFileSync(f.tasks, before[relative(f.root, f.tasks)])
    f.restore(token)
    assert.deepEqual(snapshot(f.root), before)
    f.restore(token)
    assert.deepEqual(snapshot(f.root), before)
  })

  test(`${local}: malformed input, duplicate IDs and changed previews block the whole plan`, t => {
    const f = fixture(t, local)
    writeFileSync(f.tasks, doc(task(trending)))
    const token = f.revision()
    const target = f.output('scrapling-pi')
    for (const contents of ['{broken', doc(task(trending)), doc(task('x'), task('x')), '{"tasks":[{"id":"missing-fields"}]}', doc(task('new'))]) {
      writeFileSync(target, contents)
      const before = snapshot(f.temp)
      f.apply(token, false)
      assert.deepEqual(snapshot(f.temp), before)
    }
    writeFileSync(f.machine, '[broken')
    const before = snapshot(f.temp)
    assert.match(f.run([], false), /TOML/)
    assert.deepEqual(snapshot(f.temp), before)
  })
}
