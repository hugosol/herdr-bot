import { constants, copyFileSync, existsSync, lstatSync, mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs'
import { randomUUID } from 'node:crypto'
import { dirname, extname, isAbsolute, relative, resolve, sep } from 'node:path'
import { pathToFileURL } from 'node:url'

function object(value) {
  return value !== null && typeof value === 'object' && !Array.isArray(value)
}

function nonempty(value) {
  return typeof value === 'string' && value.trim().length > 0
}

function within(parent, child) {
  const rel = relative(parent, child)
  return rel === '' || (!rel.startsWith(`..${sep}`) && rel !== '..' && !isAbsolute(rel))
}

function checkedPath(value, label) {
  if (!nonempty(value) || !isAbsolute(value)) throw new Error(`${label} must be an absolute path`)
  const path = resolve(value)
  let current = path
  while (true) {
    if (existsSync(current) && lstatSync(current).isSymbolicLink()) throw new Error(`${label} cannot traverse a symbolic link: ${current}`)
    const parent = dirname(current)
    if (parent === current) break
    current = parent
  }
  return path
}

export function migrationPlan({ history, runDirectory }) {
  history = checkedPath(history, 'history')
  runDirectory = checkedPath(runDirectory, 'run-directory')
  if (within(runDirectory, history)) throw new Error('History must not be inside the Run directory')
  const records = JSON.parse(readFileSync(history, 'utf8'))
  if (!Array.isArray(records)) throw new Error('History must contain a JSON array')
  const ids = new Set()
  let legacy = 0
  for (const record of records) {
    if (!object(record)) throw new Error('History entries must be objects')
    if ('sourceBotId' in record) throw new Error('Migrate sourceBotId to sourceTaskId before this cutover')
    if ('chatId' in record) {
      if (!nonempty(record.chatId) || ids.has(record.chatId) || !Array.isArray(record.records)) throw new Error('Invalid or duplicate migrated Chat identity')
      if ('sessionId' in record || 'sessionFile' in record || 'startupIdentityPath' in record) throw new Error('Migrated Chat still contains top-level native identity')
      if (record.records.some(native => !object(native) || !nonempty(native.sessionId))) throw new Error('Invalid migrated native record')
      ids.add(record.chatId)
    } else {
      if (!nonempty(record.sessionId) || 'records' in record) throw new Error('Invalid legacy history entry')
      legacy++
    }
  }
  if (legacy && legacy !== records.length) throw new Error('Mixed legacy and migrated history requires inspection; refusing runtime reset')
  const suffix = extname(history)
  const stem = suffix ? history.slice(0, -suffix.length) : history
  const candidates = [
    { source: `${stem}.chief.json`, backup: 'chief.json', directory: false },
    { source: `${stem}.delegations.json`, backup: 'delegations.json', directory: false },
    { source: `${stem}.chief-reports.jsonl`, backup: 'chief-reports.jsonl', directory: false },
    { source: `${stem}.chief-reports.receipts.jsonl`, backup: 'chief-reports.receipts.jsonl', directory: false },
    { source: runDirectory, backup: 'runs', directory: true },
  ]
  for (const item of candidates) {
    checkedPath(item.source, 'runtime data')
    if (existsSync(item.source) && lstatSync(item.source).isDirectory() !== item.directory) throw new Error(`Unexpected runtime path type: ${item.source}`)
  }
  for (const item of candidates.filter(item => !item.directory)) {
    if (within(runDirectory, item.source)) throw new Error('Run directory overlaps chief runtime data')
  }
  return { history, runDirectory, records, legacy, resets: legacy ? candidates.filter(item => existsSync(item.source)) : [] }
}

export function applyMigration(plan, { backupDirectory, confirmedStopped = false }) {
  if (!confirmedStopped) throw new Error('Stop the backend and old managed instances, then supply --confirm-stopped')
  if (!plan.legacy) return { outcome: 'unchanged', chats: plan.records.length, resetPaths: [] }
  const backup = checkedPath(backupDirectory, 'backup-directory')
  if (existsSync(backup)) throw new Error('Backup directory must not exist')
  if (within(plan.runDirectory, backup) || within(backup, plan.history) || within(backup, plan.runDirectory)) throw new Error('Backup directory overlaps migration inputs')
  const original = readFileSync(plan.history)
  if (JSON.stringify(JSON.parse(original.toString('utf8'))) !== JSON.stringify(plan.records)) throw new Error('History changed after planning; no changes made')
  const mapping = []
  const migrated = plan.records.map(record => {
    const { sessionId, sessionFile, startupIdentityPath, ...metadata } = record
    const chatId = randomUUID()
    mapping.push({ sessionId, agentType: record.agentType ?? null, chatId })
    return {
      ...metadata,
      chatId,
      records: [{
        sessionId,
        agentType: record.agentType ?? null,
        cwd: record.cwd ?? null,
        sessionName: record.sessionName ?? null,
        firstRecordedAt: record.firstRecordedAt,
        ...(sessionFile == null ? {} : { sessionFile }),
        ...(startupIdentityPath == null ? {} : { startupIdentityPath }),
      }],
    }
  })
  mkdirSync(backup, { recursive: false })
  const manifest = { version: 1, phase: 'prepared', history: plan.history, runDirectory: plan.runDirectory, moved: [], mapping }
  const manifestPath = resolve(backup, 'migration.json')
  const saveManifest = () => writeFileSync(manifestPath, `${JSON.stringify(manifest, null, 2)}\n`)
  copyFileSync(plan.history, resolve(backup, 'history.json'), constants.COPYFILE_EXCL)
  saveManifest()
  const staged = `${plan.history}.chat-migration-${randomUUID()}.tmp`
  try {
    writeFileSync(staged, `${JSON.stringify(migrated, null, 2)}\n`, { flag: 'wx' })
    for (const item of plan.resets) {
      renameSync(item.source, resolve(backup, item.backup))
      manifest.moved.push(item)
      saveManifest()
    }
    renameSync(staged, plan.history)
    manifest.phase = 'completed'
    saveManifest()
  } catch (error) {
    if (existsSync(staged)) rmSync(staged)
    throw new Error(`Migration stopped; keep the backend stopped and inspect ${manifestPath}: ${error.message}`, { cause: error })
  }
  return { outcome: 'migrated', chats: migrated.length, backupDirectory: backup, resetPaths: manifest.moved.map(item => item.source) }
}

function optionsOf(argv) {
  const options = {}
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i]
    if (arg === '--apply') options.apply = true
    else if (arg === '--confirm-stopped') options.confirmedStopped = true
    else if (arg === '--help') options.help = true
    else if (['--history', '--run-directory', '--backup-directory'].includes(arg)) {
      const value = argv[++i]
      if (!value || value.startsWith('--')) throw new Error(`Missing value for ${arg}`)
      const key = { '--history': 'history', '--run-directory': 'runDirectory', '--backup-directory': 'backupDirectory' }[arg]
      if (key in options) throw new Error(`Repeated option ${arg}`)
      options[key] = value
    } else throw new Error(`Unknown option ${arg}`)
  }
  return options
}

export function main(argv) {
  const options = optionsOf(argv)
  if (options.help) {
    console.log('Usage: node scripts/migrate-chat-identity.mjs --history <absolute-file> --run-directory <absolute-directory> [--apply --confirm-stopped --backup-directory <new-absolute-directory>]')
    console.log('Without --apply, print the exact proposed changes without writing. Read docs/chat-identity-migration.md before applying. Never run against an active backend.')
    return
  }
  const plan = migrationPlan(options)
  const result = options.apply ? applyMigration(plan, options) : {
    outcome: 'plan', history: plan.history, chats: plan.records.length, legacyChats: plan.legacy,
    resetPaths: plan.resets.map(item => item.source),
    note: plan.legacy ? 'Apply migrates history and moves only listed runtime data to a new backup directory.' : 'No legacy Chat entries; no history or runtime data will be changed.',
  }
  console.log(JSON.stringify(result, null, 2))
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  try { main(process.argv.slice(2)) } catch (error) { console.error(error.message); process.exitCode = 1 }
}
