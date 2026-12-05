import { test } from 'node:test'
import assert from 'node:assert/strict'
import { mkdtempSync, mkdirSync, readFileSync, writeFileSync, existsSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'

const script = fileURLToPath(new URL('./migrate-chat-identity.mjs', import.meta.url))
const legacy = [{
  chatId: 'old-chat', firstRecordedAt: 100, memo: '旧备忘',
  records: [{ agentType: 'omp', sessionId: 'old-native', firstRecordedAt: 101 }],
}]

function fixture(t, value = legacy) {
  const root = mkdtempSync(join(tmpdir(), 'chat-id-migration-'))
  t.after(() => rmSync(root, { recursive: true, force: true }))
  const history = join(root, 'chat-history.json')
  const backup = join(root, 'backup')
  const original = Buffer.isBuffer(value) ? value : Buffer.from(` ${JSON.stringify(value, null, 2).replaceAll('\n', '\r\n')}\r\n`)
  writeFileSync(history, original)
  return { root, history, backup, original }
}

function run(f, args, nodeArgs = []) {
  const result = spawnSync(process.execPath, [...nodeArgs, script, '--history', f.history, ...args], { encoding: 'utf8' })
  assert.ifError(result.error)
  return result
}

function apply(f, nodeArgs) {
  return run(f, ['--apply', '--confirm-stopped', '--backup-directory', f.backup], nodeArgs)
}

function success(result) {
  assert.equal(result.status, 0, result.stderr)
  return JSON.parse(result.stdout)
}

function assertUnchanged(f) {
  assert.deepEqual(readFileSync(f.history), f.original)
  assert.equal(existsSync(f.backup), false)
}

// S5: an operator cannot apply without declaring the maintenance prerequisite,
// and the help must not imply that the command checks for live writers.
test('P55: only explicit apply with a stopped-writer declaration permits writing', t => {
  const f = fixture(t)
  const rejected = run(f, ['--apply', '--backup-directory', f.backup])
  assert.equal(rejected.status, 1)
  assert.match(rejected.stderr, /--confirm-stopped/)
  assertUnchanged(f)
  const help = run(f, ['--help'])
  assert.equal(help.status, 0, help.stderr)
  assert.match(help.stdout, /maintenance window/)
  assert.match(help.stdout, /operator declaration, not a process check/)
  assert.match(help.stdout, /not an online migration/i)
})

// S5: reserialization could corrupt the recovery copy (CRLF, whitespace,
// non-ASCII memo). A blocked backup destination must prevent replacement.
test('P48: plans without writes and saves independent original bytes before replacement', t => {
  const f = fixture(t)
  assert.equal(success(run(f, [])).outcome, 'plan')
  assertUnchanged(f)
  const result = success(apply(f))
  assert.equal(result.outcome, 'migrated')
  assert.deepEqual(readFileSync(join(f.backup, 'history.json')), f.original)
  assert.notDeepEqual(readFileSync(f.history), f.original)
})

test('P48: refuses an existing backup directory without changing history or the backup', t => {
  const f = fixture(t)
  mkdirSync(f.backup)
  const backup = join(f.backup, 'history.json')
  const retained = Buffer.from('independent earlier backup')
  writeFileSync(backup, retained)
  const rejected = apply(f)
  assert.equal(rejected.status, 1)
  assert.match(rejected.stderr, /backup directory/i)
  assert.deepEqual(readFileSync(f.history), f.original)
  assert.deepEqual(readFileSync(backup), retained)
})

// S5: keying only by ID, merging fields, preferring the last peer on a tie,
// or retaining the loser's Chat would each disagree with these worked winners.
test('P49: chooses the later whole record or the first whole record on ties, per agent', t => {
  const f = fixture(t, [
    { chatId: 'first', firstRecordedAt: 10, records: [
      { agentType: 'omp', sessionId: 'shared', firstRecordedAt: 10, sessionName: 'discard', sessionFile: 'C:/old.jsonl' },
      { agentType: 'pi', sessionId: 'shared', firstRecordedAt: 11, sessionName: 'independent Pi' },
      { agentType: 'omp', sessionId: 'tied', firstRecordedAt: 15, cwd: 'C:/first', sessionName: 'first tie' },
    ] },
    { chatId: 'second', firstRecordedAt: 20, records: [
      { agentType: 'omp', sessionId: 'shared', firstRecordedAt: 20, cwd: 'C:/winner' },
      { agentType: 'omp', sessionId: 'shared', firstRecordedAt: 20, cwd: 'C:/not-first', sessionFile: 'C:/not-first.jsonl' },
      { agentType: 'omp', sessionId: 'tied', firstRecordedAt: 15, cwd: 'C:/second', sessionFile: 'C:/other.jsonl' },
    ] },
  ])
  success(apply(f))
  const { sessions } = JSON.parse(readFileSync(f.history, 'utf8'))
  assert.equal(sessions.length, 3)
  assert.deepEqual(Object.fromEntries(sessions.map(row => [`${row.agentType}:${row.sessionId}`, row])), {
    'omp:shared': { chatId: 'second', agentType: 'omp', sessionId: 'shared', firstRecordedAt: 20, cwd: 'C:/winner' },
    'pi:shared': { chatId: 'first', agentType: 'pi', sessionId: 'shared', firstRecordedAt: 11, sessionName: 'independent Pi' },
    'omp:tied': { chatId: 'first', agentType: 'omp', sessionId: 'tied', firstRecordedAt: 15, cwd: 'C:/first', sessionName: 'first tie' },
  })
})

// S5: a Chat that loses its only duplicate must still exist independently so
// its business references and distinct memo cannot be moved to the winner.
test('P50: preserves all Chat IDs and memos, unique native records and business-file bytes', t => {
  const f = fixture(t, [
    { chatId: 'manager-chat', firstRecordedAt: 10, memo: 'manager note', sessionName: 'manager title',
      originalWorkspaceId: 'manager-space', records: [
      { sessionId: 'duplicate', agentType: 'omp', firstRecordedAt: 10 },
    ] },
    { chatId: 'chief-chat', firstRecordedAt: 30, memo: 'chief note', records: [
      { sessionId: 'duplicate', agentType: 'omp', firstRecordedAt: 30 },
      { sessionId: 'unique', agentType: 'omp', firstRecordedAt: 31, cwd: 'C:/unique', sessionName: 'native title',
        sessionFile: 'C:/sessions/unique.jsonl', startupIdentityPath: 'C:/sessions/unique.jsonl' },
    ] },
  ])
  mkdirSync(join(f.root, 'runs'))
  const business = {
    'runs/run-a.json': '{"manager":{"chatId":"manager-chat"}}\r\n',
    'chat-history.chief.json': '{"chatId":"chief-chat","claimId":"claim-a"}\n',
    'chat-history.delegations.json': '[{"chiefChatId":"chief-chat","targetChatId":"manager-chat"}]\n',
    'chat-history.chief-reports.jsonl': '{"reportId":"report-a","senderChatId":"manager-chat"}\n',
    'chat-history.chief-reports.receipts.jsonl': '{"reportId":"report-a","receiverChatId":"chief-chat"}\n',
  }
  for (const [name, bytes] of Object.entries(business)) writeFileSync(join(f.root, name), bytes)
  success(apply(f))
  for (const [name, bytes] of Object.entries(business)) assert.deepEqual(readFileSync(join(f.root, name)), Buffer.from(bytes))
  const { chats, sessions } = JSON.parse(readFileSync(f.history, 'utf8'))
  assert.deepEqual(chats, [
    { chatId: 'manager-chat', firstRecordedAt: 10, memo: 'manager note', title: 'manager title', originalWorkspaceId: 'manager-space' },
    { chatId: 'chief-chat', firstRecordedAt: 30, memo: 'chief note', agentType: 'omp' },
  ])
  assert.deepEqual(sessions.find(row => row.sessionId === 'unique'), {
    sessionId: 'unique', agentType: 'omp', chatId: 'chief-chat', firstRecordedAt: 31, cwd: 'C:/unique', sessionName: 'native title',
    sessionFile: 'C:/sessions/unique.jsonl', startupIdentityPath: 'C:/sessions/unique.jsonl',
  })
})

const oldMetadata = {
  sourceTaskId: 'group-task', originalWorkspaceId: 'old-workspace',
  sessionName: 'group title', nameFromZone: false, cwd: 'C:/group', agentType: 'omp',
  launchOptions: { agent: 'omp', taskType: 'normal', role: 'standalone', workspaceName: 'old-space',
    trigger: { model: 'old-model', thinking: 'off', prompt: 'old prompt' }, input: null },
}

// S5: the old group has launch metadata but no evidence binding it to either
// branch. Copying it, even to just the first branch, would fabricate facts.
test('P51: preserves old configuration on the Chat without inventing a root', t => {
  const f = fixture(t, [{
    chatId: 'group', firstRecordedAt: 10, ...oldMetadata,
    records: [
      { sessionId: 'branch-a', agentType: 'omp', firstRecordedAt: 10 },
      { sessionId: 'branch-b', agentType: null, firstRecordedAt: 20, cwd: 'C:/own' },
    ],
  }])
  success(apply(f))
  const { chats, sessions } = JSON.parse(readFileSync(f.history, 'utf8'))
  const { sessionName, ...snapshot } = oldMetadata
  assert.deepEqual(chats, [{ chatId: 'group', firstRecordedAt: 10, title: sessionName, ...snapshot }])
  assert.deepEqual(sessions, [
    { sessionId: 'branch-a', chatId: 'group', agentType: 'omp', firstRecordedAt: 10 },
    { sessionId: 'branch-b', chatId: 'group', agentType: 'unknown', firstRecordedAt: 20, cwd: 'C:/own' },
  ])
  assert.deepEqual(readFileSync(join(f.backup, 'history.json')), f.original)
})

test('version 1 upgrade flattens snapshots in place by Chat ID and leaves sessions whole', t => {
  const root = { agentType: 'pi', sessionId: 'root' }
  const sessions = [
    { chatId: 'group', sessionId: 'root', agentType: 'omp', firstRecordedAt: 102,
      cwd: 'C:/branch', originalWorkspaceId: 'branch-workspace' },
    { chatId: 'group', ...root, firstRecordedAt: 250, cwd: 'C:/root', originalWorkspaceId: 'root-workspace',
      sourceTaskId: 'native-task', sessionName: 'native title', launchTitle: 'native launch title',
      launchOptions: { ...oldMetadata.launchOptions, agent: 'pi', workspaceName: 'native-workspace' } },
    { sessionId: 'unresolved', agentType: 'pi', firstRecordedAt: 251, chatId: null, cwd: null },
  ]
  const f = fixture(t, { version: 1, sessions, chats: [
    { chatId: 'group', firstRecordedAt: 100, memo: '现有备忘', root, title: 'group title',
      cwd: null, originalWorkspaceId: 'normal-workspace', nameFromZone: false, legacyMetadata: {
        sessionName: 'group title', agentType: 'omp', cwd: null, sourceTaskId: 'group-task', launchOptions: oldMetadata.launchOptions,
      } },
    { chatId: 'empty', firstRecordedAt: 110, memo: 'empty memo', legacyMetadata: oldMetadata },
    { chatId: 'nulls', firstRecordedAt: 120, legacyMetadata: {
      agentType: null, sessionName: null, cwd: null, originalWorkspaceId: null, sourceTaskId: null, launchOptions: null,
    } },
  ] })
  assert.deepEqual(success(run(f, [])), { outcome: 'plan', chats: 3, sessions: 3, willMigrate: true })
  assertUnchanged(f)
  assert.equal(success(apply(f)).outcome, 'migrated')
  const upgraded = readFileSync(f.history)
  const { sessionName, ...snapshot } = oldMetadata
  assert.deepEqual(JSON.parse(upgraded), { version: 1, sessions, chats: [
    { chatId: 'group', firstRecordedAt: 100, memo: '现有备忘', root, title: 'group title', cwd: 'C:/root', agentType: 'omp',
      originalWorkspaceId: 'normal-workspace', nameFromZone: false, sourceTaskId: 'group-task', launchOptions: oldMetadata.launchOptions },
    { chatId: 'empty', firstRecordedAt: 110, memo: 'empty memo', title: sessionName, ...snapshot },
    { chatId: 'nulls', firstRecordedAt: 120 },
  ] })
  assert.deepEqual(success(run(f, [])), { outcome: 'plan', chats: 3, sessions: 3, willMigrate: false })
  assert.equal(success(run(f, ['--apply', '--confirm-stopped'])).outcome, 'unchanged')
  assert.deepEqual(readFileSync(f.history), upgraded)
  assert.deepEqual(readFileSync(join(f.backup, 'history.json')), f.original)
})

test('unmarked version 1 fills display fields from one earliest member, not a mix of branches', t => {
  const detachedRoot = { agentType: 'omp', sessionId: 'missing-root' }
  const sessions = [
    { chatId: 'group', sessionId: 'later', agentType: 'omp', firstRecordedAt: 40,
      sessionName: 'later native title', cwd: 'C:/later', originalWorkspaceId: 'later-workspace' },
    { chatId: 'group', sessionId: 'z-first-tie', agentType: 'pi', firstRecordedAt: 30,
      sessionName: null, launchTitle: 'earliest launch title', cwd: null, originalWorkspaceId: 'first-workspace',
      sourceTaskId: 'native-task', launchOptions: oldMetadata.launchOptions },
    { chatId: 'group', sessionId: 'a-second-tie', agentType: 'omp', firstRecordedAt: 30,
      sessionName: 'second native title', cwd: 'C:/second-tie', originalWorkspaceId: 'second-workspace' },
    { ...detachedRoot, firstRecordedAt: 1, cwd: 'C:/detached' },
  ]
  const f = fixture(t, { version: 1, sessions, chats: [
    { chatId: 'group', firstRecordedAt: 100, root: detachedRoot, title: null },
  ] })
  assert.deepEqual(success(run(f, [])), { outcome: 'plan', chats: 1, sessions: 4, willMigrate: true })
  assertUnchanged(f)
  assert.equal(success(apply(f)).outcome, 'migrated')
  assert.deepEqual(JSON.parse(readFileSync(f.history, 'utf8')), { version: 1, sessions, chats: [
    { chatId: 'group', firstRecordedAt: 100, root: detachedRoot, title: 'earliest launch title', agentType: 'pi',
      originalWorkspaceId: 'first-workspace' },
  ] })
})

test('version 1 upgrade saves exact current bytes before attempting replacement', t => {
  const f = fixture(t, { version: 1, chats: [
    { chatId: 'old-chat', firstRecordedAt: 100, memo: '更新后的备忘', legacyMetadata: { sessionName: 'legacy title' } },
  ], sessions: [] })
  const nodeArgs = preload((fs, { history, backupFile, original }) => {
    const rename = fs.renameSync
    fs.renameSync = (from, to) => {
      if (to !== history) return rename(from, to)
      if (fs.readFileSync(backupFile).toString('base64') !== original) throw new Error('wrong backup bytes')
      throw new Error('injected replacement denial after checking exact current backup')
    }
  }, { history: f.history, backupFile: join(f.backup, 'history.json'), original: f.original.toString('base64') })
  const rejected = apply(f, nodeArgs)
  assert.equal(rejected.status, 1)
  assert.match(rejected.stderr, /injected replacement denial after checking exact current backup/)
  assert.deepEqual(readFileSync(f.history), f.original)
  assert.deepEqual(readFileSync(join(f.backup, 'history.json')), f.original)
})

test('version 1 upgrade rejects malformed metadata and conflicting non-null values before backup', async t => {
  for (const [name, fields, diagnostic] of [
    ['null legacy block', { legacyMetadata: null }, /invalid.*legacyMetadata/i],
    ['invalid legacy flag', { legacyMetadata: { nameFromZone: null } }, /invalid.*nameFromZone/i],
    ['unknown legacy field', { legacyMetadata: { title: 'not an old field' } }, /invalid.*legacyMetadata\.title/i],
    ['malformed legacy launch options', { legacyMetadata: { launchOptions: [] } }, /invalid.*launchOptions/i],
    ['invalid normal title', { title: true, legacyMetadata: { sessionName: 'old title' } }, /invalid.*title/i],
    ['different titles', { title: 'normal title', legacyMetadata: { sessionName: 'old title' } }, /conflicting.*old-chat.*title/i],
    ['different booleans', { nameFromZone: false, legacyMetadata: { nameFromZone: true } }, /conflicting.*old-chat.*nameFromZone/i],
    ['different launch snapshots', {
      launchOptions: oldMetadata.launchOptions,
      legacyMetadata: { launchOptions: { ...oldMetadata.launchOptions, workspaceName: 'other-space' } },
    }, /conflicting.*old-chat.*launchOptions/i],
  ]) {
    await t.test(name, t => {
      const f = fixture(t, { version: 1, sessions: [], chats: [{ chatId: 'old-chat', firstRecordedAt: 100, ...fields }] })
      const result = apply(f)
      assert.equal(result.status, 1)
      assert.match(result.stderr, diagnostic)
      assertUnchanged(f)
    })
  }
})

// S5: rerunning must not rewrite an already migrated file, even if the
// backend has since added both a member and an ungrouped session.
test('P52: reruns preserve established memberships and subsequently recorded sessions byte-for-byte', t => {
  const f = fixture(t)
  success(apply(f))
  const completed = readFileSync(f.history)
  assert.equal(success(apply(f)).outcome, 'unchanged')
  assert.deepEqual(readFileSync(f.history), completed)
  const later = Buffer.from(`{
    "version": 1,
    "chats": [{"chatId":"old-chat","memo":"旧备忘","firstRecordedAt":100,
      "title":"normal title","agentType":"omp","cwd":"C:/group","originalWorkspaceId":"group-space",
      "root":{"agentType":"omp","sessionId":"new-native"}}],
    "sessions": [
      {"sessionId":"old-native","agentType":"omp","chatId":"old-chat","firstRecordedAt":101},
      {"sessionId":"new-native","agentType":"omp","chatId":"old-chat","firstRecordedAt":102,"cwd":"C:/new",
       "sessionName":"new native title","originalWorkspaceId":"new-space",
       "launchOptions":{"agent":"omp","taskType":"normal","role":"standalone","workspaceName":"new",
         "trigger":{"model":"model","thinking":"off","skill":null,"prompt":"new prompt"},"providerModel":null}},
      {"sessionId":"unresolved","agentType":"pi","firstRecordedAt":103,"cwd":null,"sessionName":null}
    ]
  }\n`)
  assert.equal(JSON.parse(completed).sessions[0].chatId, 'old-chat')
  writeFileSync(f.history, later)
  assert.equal(success(apply(f)).outcome, 'unchanged')
  assert.deepEqual(readFileSync(f.history), later)
  assert.deepEqual(readFileSync(join(f.backup, 'history.json')), f.original)
})

function preload(install, settings = {}) {
  const source = `
    import fs from 'node:fs'
    import { syncBuiltinESMExports } from 'node:module'
    import children from 'node:child_process'
    (${install})(fs, ${JSON.stringify(settings)}, children)
    syncBuiltinESMExports()
  `
  return ['--import', `data:text/javascript;base64,${Buffer.from(source).toString('base64')}`]
}

// A partial recovery copy must neither be presented as a valid backup nor
// allow a staging write to begin. A clean retry can use the same destination.
test('P48: a partial backup write refuses migration and leaves its destination reusable', t => {
  const f = fixture(t)
  const nodeArgs = preload(fs => {
    const write = fs.writeFileSync
    fs.writeFileSync = (file, bytes, options) => {
      write(file, Buffer.from(bytes).subarray(0, 12), options)
      throw Object.assign(new Error('injected partial backup write'), { code: 'EIO' })
    }
  })
  const rejected = apply(f, nodeArgs)
  assert.equal(rejected.status, 1)
  assert.match(rejected.stderr, /backup.*injected partial backup write/i)
  assertUnchanged(f)
  assert.equal(success(apply(f)).outcome, 'migrated')
  assert.deepEqual(readFileSync(join(f.backup, 'history.json')), f.original)
})

function assertRecoverable(f, result, diagnostic) {
  assert.equal(result.status, 1, result.stderr)
  assert.match(result.stderr, diagnostic)
  assert.deepEqual(readFileSync(f.history), f.original)
  assert.deepEqual(JSON.parse(readFileSync(f.history, 'utf8')), legacy)
  assert.deepEqual(readFileSync(join(f.backup, 'history.json')), f.original)
}

// S5: fail partway through a real Windows file write after saving the backup.
// An in-place overwrite would leave the active file truncated or corrupted.
test('P53: a partial write after backup leaves both original files recoverable', t => {
  const f = fixture(t)
  const nodeArgs = preload((fs, { backupFile }) => {
    const write = fs.writeFileSync
    fs.writeFileSync = (file, bytes, options) => {
      if (!fs.existsSync(backupFile)) return write(file, bytes, options)
      // The original backup is itself created before its write starts. Leave
      // that write alone; inject the short write only after its bytes exist.
      if (fs.statSync(backupFile).size === 0) return write(file, bytes, options)
      write(file, Buffer.from(bytes).subarray(0, 12), options)
      throw Object.assign(new Error('injected short write'), { code: 'EIO' })
    }
  }, { backupFile: join(f.backup, 'history.json') })
  assertRecoverable(f, apply(f, nodeArgs), /staging.*injected short write/i)
})

// Windows permits reading the source through this independent handle but
// denies replacing it. The CLI must not remove, truncate, or rewrite it.
test('P53: an actual Windows replacement denial preserves history and its backup', { skip: process.platform !== 'win32' }, t => {
  const f = fixture(t)
  const lockAndApply = `
    $ErrorActionPreference = 'Stop'
    $history = [System.IO.File]::Open($env:MIGRATION_HISTORY, 'Open', 'Read', 'Read')
    try {
      & $env:MIGRATION_NODE $env:MIGRATION_SCRIPT --history $env:MIGRATION_HISTORY --apply --confirm-stopped --backup-directory $env:MIGRATION_BACKUP
      exit $LASTEXITCODE
    } finally { $history.Dispose() }
  `
  const result = spawnSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-EncodedCommand', Buffer.from(lockAndApply, 'utf16le').toString('base64')], {
    encoding: 'utf8', timeout: 10_000,
    env: { ...process.env, MIGRATION_NODE: process.execPath, MIGRATION_SCRIPT: script, MIGRATION_HISTORY: f.history, MIGRATION_BACKUP: f.backup },
  })
  assert.ifError(result.error)
  assertRecoverable(f, result, /replace.*(?:EPERM|EACCES|EBUSY)/i)
})

// S5: distinguish three refusal categories and ensure recognized formats
// still validate their rows, types and ownership before claiming success.
test('P54: refuses mixed, unsupported and damaged input while leaving exact bytes', async t => {
  const cases = [
    ['mixed array', [...legacy, { chatId: 'already-v1', firstRecordedAt: 200 }], /mixed/i],
    ['mixed catalog', { version: 1, chats: legacy, sessions: [] }, /mixed/i],
    ['unknown version', { version: 2, chats: [], sessions: [] }, /unsupported.*version/i],
    ['truncated JSON', Buffer.from('[{"chatId":'), /invalid.*json/i],
    ['invalid UTF-8', Buffer.concat([Buffer.from('{"version":1,"chats":[{"memo":"'), Buffer.from([0xc3, 0x28]), Buffer.from('"}],"sessions":[]}')]), /invalid.*utf-8/i],
    ['duplicate object key', Buffer.from('{"version":2,"version":1,"chats":[],"sessions":[]}'), /duplicate.*version/i],
    ['invalid legacy timestamp', [{ ...legacy[0], records: [{ ...legacy[0].records[0], firstRecordedAt: -1 }] }], /invalid.*firstRecordedAt/i],
    ['malformed v1 launch options', { version: 1, chats: [], sessions: [{ ...legacy[0].records[0], launchOptions: [] }] }, /invalid.*launchOptions/i],
    ['dangling v1 membership', { version: 1, chats: [], sessions: [{ ...legacy[0].records[0], chatId: 'missing' }] }, /invalid.*chatId/i],
  ]
  for (const [name, input, diagnostic] of cases) {
    await t.test(name, t => {
      const f = fixture(t, input)
      const result = apply(f)
      assert.equal(result.status, 1, `${result.stdout}\n${result.stderr}`)
      assert.match(result.stderr, diagnostic)
      assertUnchanged(f)
    })
  }
})

// Distinct u64 times that round to the same JavaScript number are not ties.
test('P49/P54: preserves full-width timestamps and orders them exactly', t => {
  const f = fixture(t, Buffer.from(`[
    {"chatId":"first","firstRecordedAt":10,"records":[{"agentType":"omp","sessionId":"id","firstRecordedAt":9007199254740992}]},
    {"chatId":"second","firstRecordedAt":20,"records":[{"agentType":"omp","sessionId":"id","firstRecordedAt":9007199254740993}]}
  ]`))
  success(apply(f))
  const output = readFileSync(f.history, 'utf8')
  assert.match(output, /"firstRecordedAt":\s*9007199254740993\b/)
  const { sessions } = JSON.parse(output)
  assert.deepEqual(sessions.map(row => row.chatId), ['second'])
})

// S5: stop confirmation is not verified by enumerating processes, and even
// a native file named by the history is not an input to this migration.
test('P55/P56/P58: apply declares maintenance and never touches durable or native data', t => {
  const f = fixture(t)
  const durable = join(f.root, 'pi-durable')
  const native = join(f.root, 'own-native.jsonl')
  const trace = join(f.root, 'forbidden-access.log')
  mkdirSync(durable)
  const protectedFiles = [
    [join(durable, 'history.json'), Buffer.from('{"owned":"durable history"}\r\n')],
    [join(durable, 'native.db'), Buffer.from([0, 1, 2, 255])],
    [native, Buffer.from('native conversation, unchanged\r\n')],
  ]
  for (const [path, bytes] of protectedFiles) writeFileSync(path, bytes)
  writeFileSync(f.history, JSON.stringify([{ ...legacy[0], records: [{ ...legacy[0].records[0], sessionFile: native }] }]))
  const nodeArgs = preload((fs, { native, durable, trace }, children) => {
    const record = fs.appendFileSync
    const deny = (method, target = '') => {
      record(trace, `${method} ${target}\n`)
      throw new Error(`Forbidden migration operation: ${method}`)
    }
    function guard(method, paths, target = fs) {
      const real = target[method]
      target[method] = (...args) => {
        for (const path of args.slice(0, paths)) {
          if (typeof path === 'string' && (path === native || path === durable || path.startsWith(`${durable}\\`) || path.startsWith(`${durable}/`))) deny(method, path)
        }
        return real(...args)
      }
    }
    for (const method of ['access', 'lstat', 'stat', 'open', 'readFile', 'readdir', 'opendir', 'realpath', 'readlink', 'writeFile', 'rm', 'unlink']) {
      guard(`${method}Sync`, 1)
      guard(method, 1)
      guard(method, 1, fs.promises)
    }
    guard('existsSync', 1)
    for (const method of ['rename', 'copyFile']) {
      guard(`${method}Sync`, 2)
      guard(method, 2)
      guard(method, 2, fs.promises)
    }
    for (const method of ['spawn', 'spawnSync', 'exec', 'execSync', 'execFile', 'execFileSync', 'fork']) {
      children[method] = () => deny(method)
    }
  }, { native, durable, trace })
  const result = success(apply(f, nodeArgs))
  assert.equal(result.outcome, 'migrated')
  assert.equal(existsSync(trace), false)
  for (const [path, bytes] of protectedFiles) assert.deepEqual(readFileSync(path), bytes)
  assert.match(result.maintenance, /declared by operator.*no process check/i)
  const oldOptions = run(f, ['--run-directory', durable])
  assert.equal(oldOptions.status, 1)
  assert.match(oldOptions.stderr, /unknown option --run-directory/i)
})
