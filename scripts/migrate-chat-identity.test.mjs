import { test } from 'node:test'
import assert from 'node:assert/strict'
import { mkdtempSync, mkdirSync, readFileSync, writeFileSync, existsSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { spawnSync } from 'node:child_process'
import { migrationPlan, applyMigration } from './migrate-chat-identity.mjs'

function fixture(t, records) {
  const root = mkdtempSync(join(tmpdir(), 'chat-id-migration-'))
  t.after(() => rmSync(root, { recursive: true, force: true }))
  const history = join(root, 'chat-history.json')
  const runDirectory = join(root, 'runs')
  const backupDirectory = join(root, 'backup')
  writeFileSync(history, JSON.stringify(records))
  mkdirSync(runDirectory)
  writeFileSync(join(runDirectory, 'run.json'), '{"old":"run"}')
  const chief = join(root, 'chat-history.chief.json')
  writeFileSync(chief, '{"old":"chief"}')
  const native = join(root, 'native.jsonl')
  writeFileSync(native, 'native conversation untouched\n')
  const tasks = join(root, 'tasks.json')
  writeFileSync(tasks, '[{"id":"task"}]')
  return { root, history, runDirectory, backupDirectory, chief, native, tasks, confirmedStopped: true }
}

const old = { sessionId: 'native-a', agentType: 'omp', sessionName: 'Chat title', cwd: 'E:/work', firstRecordedAt: 123, sessionFile: 'E:/sessions/native-a.jsonl', startupIdentityPath: 'E:/sessions/native-a.jsonl', memo: 'keep memo', sourceTaskId: 'task-a', originalWorkspaceId: 'workspace-a', nameFromZone: true }

function readJson(path) { return JSON.parse(readFileSync(path, 'utf8')) }

test('planning and CLI dry run preserve history and runtime data', t => {
  const f = fixture(t, [old])
  const before = readFileSync(f.history, 'utf8')
  const result = spawnSync(process.execPath, [resolve('scripts/migrate-chat-identity.mjs'), '--history', f.history, '--run-directory', f.runDirectory], { encoding: 'utf8' })
  assert.equal(result.status, 0, result.stderr)
  assert.deepEqual(JSON.parse(result.stdout).resetPaths.sort(), [f.chief, f.runDirectory].sort())
  assert.equal(readFileSync(f.history, 'utf8'), before)
  assert.equal(existsSync(f.chief), true)
  assert.equal(existsSync(join(f.runDirectory, 'run.json')), true)
  assert.equal(existsSync(f.backupDirectory), false)
})

test('migration retains Chat metadata and native evidence while archiving only runtime state', t => {
  const f = fixture(t, [old])
  const before = readFileSync(f.history, 'utf8')
  const result = applyMigration(migrationPlan(f), f)
  assert.equal(result.outcome, 'migrated')
  const [chat] = readJson(f.history)
  assert.match(chat.chatId, /^[0-9a-f-]{36}$/)
  assert.equal(chat.memo, old.memo)
  assert.equal(chat.sourceTaskId, old.sourceTaskId)
  assert.equal(chat.originalWorkspaceId, old.originalWorkspaceId)
  assert.equal(chat.nameFromZone, true)
  assert.equal('sessionId' in chat, false)
  assert.equal('sessionFile' in chat, false)
  assert.deepEqual(chat.records, [{ sessionId: old.sessionId, agentType: old.agentType, cwd: old.cwd, sessionName: old.sessionName, firstRecordedAt: old.firstRecordedAt, sessionFile: old.sessionFile, startupIdentityPath: old.startupIdentityPath }])
  assert.equal(readFileSync(join(f.backupDirectory, 'history.json'), 'utf8'), before)
  assert.deepEqual(readJson(join(f.backupDirectory, 'runs', 'run.json')), { old: 'run' })
  assert.deepEqual(readJson(join(f.backupDirectory, 'chief.json')), { old: 'chief' })
  assert.equal(readFileSync(f.native, 'utf8'), 'native conversation untouched\n')
  assert.deepEqual(readJson(f.tasks), [{ id: 'task' }])
  assert.equal(readJson(join(f.backupDirectory, 'migration.json')).phase, 'completed')
})

test('repeating migration preserves assigned IDs and newly created runtime state', t => {
  const f = fixture(t, [old])
  applyMigration(migrationPlan(f), f)
  const before = readFileSync(f.history, 'utf8')
  mkdirSync(f.runDirectory)
  writeFileSync(join(f.runDirectory, 'new-run.json'), '{"new":"run"}')
  writeFileSync(f.chief, '{"new":"chief"}')
  const result = applyMigration(migrationPlan(f), f)
  assert.equal(result.outcome, 'unchanged')
  assert.equal(readFileSync(f.history, 'utf8'), before)
  assert.deepEqual(readJson(f.chief), { new: 'chief' })
  assert.deepEqual(readJson(join(f.runDirectory, 'new-run.json')), { new: 'run' })
})

test('separate old entries sharing native identity remain separate Chats and unknown agent stays unknown', t => {
  const f = fixture(t, [old, { ...old, memo: 'second', agentType: null }])
  applyMigration(migrationPlan(f), f)
  const [first, second] = readJson(f.history)
  assert.notEqual(first.chatId, second.chatId)
  assert.equal(first.records[0].sessionId, second.records[0].sessionId)
  assert.equal(second.records[0].agentType, null)
  assert.equal(second.memo, 'second')
})

test('missing stop acknowledgement refuses before modifying files', t => {
  const f = fixture(t, [old])
  assert.throws(() => applyMigration(migrationPlan(f), { ...f, confirmedStopped: false }), /confirm-stopped/)
  assert.deepEqual(readJson(f.history), [old])
  assert.equal(existsSync(f.backupDirectory), false)
  assert.equal(existsSync(f.chief), true)
})

test('changed history, overlapping paths and mixed formats refuse without resetting runtime data', t => {
  const f = fixture(t, [old])
  const plan = migrationPlan(f)
  writeFileSync(f.history, JSON.stringify([{ ...old, memo: 'changed' }]))
  assert.throws(() => applyMigration(plan, f), /changed after planning/)
  assert.equal(existsSync(f.backupDirectory), false)
  assert.equal(existsSync(f.chief), true)
  assert.throws(() => migrationPlan({ ...f, runDirectory: f.root }), /inside the Run directory/)
  writeFileSync(f.history, JSON.stringify([old, { chatId: 'new-chat', records: [{ sessionId: 'new-native' }] }]))
  assert.throws(() => migrationPlan(f), /Mixed legacy/)
  assert.equal(existsSync(f.chief), true)
})

test('existing backup is not overwritten and CLI help describes explicit application', t => {
  const f = fixture(t, [old])
  mkdirSync(f.backupDirectory)
  writeFileSync(join(f.backupDirectory, 'retained'), 'previous backup')
  assert.throws(() => applyMigration(migrationPlan(f), f), /must not exist/)
  assert.equal(readFileSync(join(f.backupDirectory, 'retained'), 'utf8'), 'previous backup')
  const help = spawnSync(process.execPath, [resolve('scripts/migrate-chat-identity.mjs'), '--help'], { encoding: 'utf8' })
  assert.equal(help.status, 0, help.stderr)
  assert.match(help.stdout, /--confirm-stopped/)
  assert.match(help.stdout, /Without --apply/)
})
