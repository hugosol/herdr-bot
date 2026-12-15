import { closeSync, fsyncSync, lstatSync, mkdirSync, openSync, readFileSync, renameSync, rmdirSync, rmSync, writeFileSync } from 'node:fs'
import { randomUUID } from 'node:crypto'
import { dirname, isAbsolute, join, resolve } from 'node:path'
import { isDeepStrictEqual } from 'node:util'

const VERSION = 1
const MAINTENANCE = 'Ordinary history writers stopped as declared by operator; no process check was performed.'

function checkedPath(value, label) {
  if (!value || !isAbsolute(value)) throw new Error(`${label} must be an absolute path`)
  const path = resolve(value)
  const ancestors = [path]
  for (let current = path; dirname(current) !== current;) {
    current = dirname(current)
    ancestors.push(current)
  }
  for (const current of ancestors.reverse()) {
    let info
    try { info = lstatSync(current) } catch (error) {
      if (error.code !== 'ENOENT') throw error
      break
    }
    if (info.isSymbolicLink()) throw new Error(`${label} cannot traverse a symbolic link: ${current}`)
  }
  return path
}

function parseHistory(bytes) {
  let source, input
  try {
    source = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(bytes)
    input = JSON.parse(source, (key, value, context) => {
      if (typeof value === 'string' && !value.isWellFormed()) throw new Error('Invalid Unicode')
      if (typeof value === 'number') {
        // Match the backend's integer wire format, including timestamps beyond 2^53.
        if (key === 'firstRecordedAt') return /^\d{1,20}$/.test(context.source) ? BigInt(context.source) : null
        if (key === 'version' && context.source !== String(VERSION)) return null
      }
      return value
    })
  } catch (error) {
    throw new Error('Invalid history: malformed JSON or UTF-8', { cause: error })
  }
  // JSON.parse keeps only the last repeated property; that would hide a
  // conflicting format marker or identity. Scan keys in the validated JSON.
  const objects = []
  for (const [token] of source.matchAll(/"[^"\\]*(?:\\.[^"\\]*)*"\s*:?|[{}]/g)) {
    if (token === '{') objects.push(new Set())
    else if (token === '}') objects.pop()
    else if (token.endsWith(':')) {
      const key = JSON.parse(token.slice(0, -1))
      if (!key.isWellFormed()) throw new Error('Invalid history: malformed JSON object key')
      const fields = objects.at(-1)
      if (fields.has(key)) throw new Error('Invalid history: duplicate JSON field ' + key)
      fields.add(key)
    }
  }
  return input
}

const object = value => value !== null && typeof value === 'object' && !Array.isArray(value)
const text = value => typeof value === 'string'
const id = value => text(value) && value.trim().length > 0
const timestamp = value => typeof value === 'bigint' && value <= 0xffffffffffffffffn
const oneOf = (...values) => value => values.includes(value)

function validate(value, location, required, optional = {}) {
  if (!object(value)) throw new Error('Invalid history: ' + location + ' must be an object')
  for (const [key, check] of Object.entries(required)) {
    if (!Object.hasOwn(value, key) || !check(value[key], location + '.' + key)) invalidField(location, key)
  }
  for (const key of Object.keys(value)) {
    if (Object.hasOwn(required, key)) continue
    if (!Object.hasOwn(optional, key) || (value[key] !== null && !optional[key](value[key], location + '.' + key))) {
      invalidField(location, key)
    }
  }
  return true
}

function invalidField(location, key) {
  throw new Error('Invalid history: unexpected or invalid ' + location + '.' + key)
}

const identity = { agentType: id, sessionId: id }
const chat = { chatId: id, firstRecordedAt: timestamp }
const native = { sessionId: id, firstRecordedAt: timestamp }
const nativeMetadata = { cwd: text, sessionName: text, sessionFile: text, startupIdentityPath: text }

function launchOptions(value, location) {
  return validate(value, location, {
    agent: oneOf('omp', 'pi', 'pi-durable'),
    taskType: oneOf('normal', 'manager', 'chief'),
    role: oneOf('standalone', 'chiefDelegated', 'manager', 'node', 'nestedManager', 'chief'),
    trigger: (trigger, field) => validate(trigger, field, { model: text, thinking: text, prompt: text }, { skill: text }),
  }, {
    providerModel: text, suite: text, zoneId: text,
    chatNameRule: text, input: text, skillArgs: text, sendInitialMessage: value => typeof value === "boolean",
    origin: (origin, field) => origin?.kind === "delegation"
      ? validate(origin, field, { kind: oneOf("delegation"), id })
      : validate(origin, field, { kind: oneOf("task") }),
    retro: (selector, field) => validate(selector, field, { ...identity, chatId: id }),
  })
}

function noMixedFormat() {
  throw new Error('Mixed history formats; migration will not guess at ownership')
}

const sharedGroupFields = {
  agentType: id, cwd: text, sourceTaskId: text, launchOptions,
  nameFromZone: value => typeof value === 'boolean',
}
const groupFields = { title: text, ...sharedGroupFields }
const groupKeys = Object.keys(groupFields)
const oldGroupFields = { sessionName: text, ...sharedGroupFields }

function validateLegacyMetadata(value, location) {
  validate(value, location, {}, oldGroupFields)
  if (value.nameFromZone === null) invalidField(location, 'nameFromZone')
  return true
}

function validateLegacy(chats) {
  const ids = new Set()
  const grouped = chats.some(row => object(row) && Array.isArray(row.records))
  const required = { ...chat, records: Array.isArray }
  const options = { ...oldGroupFields, memo: text }
  const legacyNativeMetadata = { ...nativeMetadata, agentType: id }
  for (const [i, row] of chats.entries()) {
    const field = 'legacy Chat[' + i + ']'
    if (grouped && object(row) && ('version' in row || 'sessionId' in row || ('chatId' in row && !('records' in row)))) noMixedFormat()
    validate(row, field, required, options)
    if (row.nameFromZone === null) invalidField(field, 'nameFromZone')
    if (ids.has(row.chatId)) invalidField(field, 'chatId (duplicate)')
    ids.add(row.chatId)
    for (const [j, session] of row.records.entries()) {
      if (object(session) && 'chatId' in session) noMixedFormat()
      validate(session, field + '.records[' + j + ']', native, legacyNativeMetadata)
    }
  }
}

function identityKey(agentType, sessionId) {
  return JSON.stringify([agentType, sessionId])
}

function validateCatalog(catalog, allowOldMetadata = false) {
  if (object(catalog) && Object.hasOwn(catalog, 'version') && catalog.version !== VERSION) {
    throw new Error('Unsupported ordinary history version')
  }
  validate(catalog, 'catalog', { version: value => value === VERSION, chats: Array.isArray, sessions: Array.isArray })
  const chats = new Set()
  const roots = new Map()
  const chatOptions = { memo: text, root: (root, location) => validate(root, location, identity), ...groupFields }
  if (allowOldMetadata) chatOptions.legacyMetadata = validateLegacyMetadata
  for (const [i, row] of catalog.chats.entries()) {
    const field = 'Chat[' + i + ']'
    if (object(row) && 'records' in row) noMixedFormat()
    validate(row, field, chat, chatOptions)
    if (row.legacyMetadata === null) invalidField(field, 'legacyMetadata')
    if (chats.has(row.chatId)) invalidField(field, 'chatId')
    chats.add(row.chatId)
    if (row.root) {
      const key = identityKey(row.root.agentType, row.root.sessionId)
      if (roots.has(key)) invalidField(field, 'root')
      roots.set(key, row.chatId)
    }
  }
  const seen = new Set()
  const currentNative = { ...native, agentType: id }
  const currentNativeMetadata = { ...nativeMetadata, chatId: id, launchTitle: text, sourceTaskId: text, launchOptions }
  for (const [i, row] of catalog.sessions.entries()) {
    const field = 'session[' + i + ']'
    if (object(row) && 'records' in row) noMixedFormat()
    validate(row, field, currentNative, currentNativeMetadata)
    const key = identityKey(row.agentType, row.sessionId)
    if (seen.has(key)) invalidField(field, 'identity (duplicate)')
    seen.add(key)
    if (row.chatId && (!chats.has(row.chatId) || (roots.has(key) && roots.get(key) !== row.chatId))) invalidField(field, 'chatId')
  }
}

function convert(chats) {
  const groups = []
  const winners = new Map()
  for (const row of chats) {
    const { chatId, firstRecordedAt, memo, records } = row
    const group = { chatId, firstRecordedAt }
    if (memo !== undefined) group.memo = memo
    for (const key of groupKeys) {
      const value = oldGroupValue(row, key)
      if (value != null) group[key] = value
    }
    groups.push(group)
    for (const record of records) {
      const agentType = record.agentType ?? 'unknown'
      const key = identityKey(agentType, record.sessionId)
      const previous = winners.get(key)
      if (!previous || record.firstRecordedAt > previous.firstRecordedAt) {
        // Keep surviving records in file order, including replacement winners.
        winners.delete(key)
        winners.set(key, { ...record, agentType, chatId })
      }
    }
  }
  return { version: VERSION, chats: groups, sessions: Array.from(winners.values()) }
}

function oldGroupValue(row, key) {
  return row?.[key === 'title' ? 'sessionName' : key]
}

function matchesRoot(record, root) {
  return root != null && record.agentType === root.agentType && record.sessionId === root.sessionId
}

function representativeMembers(catalog) {
  const roots = new Map()
  for (const group of catalog.chats) if (group.root) roots.set(group.chatId, group.root)
  const members = new Map()
  for (const record of catalog.sessions) {
    if (record.chatId == null) continue
    const previous = members.get(record.chatId)
    const root = roots.get(record.chatId)
    if (!previous || matchesRoot(record, root) ||
        (!matchesRoot(previous, root) && record.firstRecordedAt < previous.firstRecordedAt)) {
      members.set(record.chatId, record)
    }
  }
  return members
}

function memberDisplayValue(member, key) {
  if (!member) return undefined
  switch (key) {
    case 'title': return member.sessionName ?? member.launchTitle
    case 'agentType':
    case 'cwd': return member[key]
  }
}

function unifiedGroups(catalog) {
  const members = representativeMembers(catalog)
  return catalog.chats.map(({ legacyMetadata, ...group }) => {
    const member = members.get(group.chatId)
    for (const key of groupKeys) {
      const previous = oldGroupValue(legacyMetadata, key)
      if (group[key] != null) {
        if (previous != null && !isDeepStrictEqual(group[key], previous)) {
          throw new Error(`Conflicting legacy metadata for Chat ${JSON.stringify(group.chatId)}: ${key}`)
        }
        continue
      }
      const value = previous ?? memberDisplayValue(member, key)
      if (value != null) group[key] = value
    }
    return group
  })
}

function checkedFile(value, label) {
  const path = checkedPath(value, label)
  if (!lstatSync(path).isFile()) throw new Error(`${label} must be a regular file`)
  return path
}

function writeNew(path, bytes) {
  const fd = openSync(path, 'wx')
  try {
    try {
      writeFileSync(fd, bytes)
      fsyncSync(fd)
    } finally {
      closeSync(fd)
    }
  } catch (error) {
    removeAfterFailure(path, error)
  }
}

function removeAfterFailure(path, error, remove = rmSync) {
  try { remove(path) } catch (cleanup) {
    throw new Error(`${error.message}; could not remove ${path}: ${cleanup.message}`, { cause: error })
  }
  throw error
}

function saveBackup(directory, original) {
  try {
    mkdirSync(directory)
    try { writeNew(join(directory, 'history.json'), original) } catch (error) {
      removeAfterFailure(directory, error, rmdirSync)
    }
  } catch (error) {
    throw new Error(`Could not save original history to backup directory ${directory}: ${error.message}`, { cause: error })
  }
}

function replaceHistory(history, catalog, backupDirectory) {
  const staged = join(dirname(history), `.chat-history-migration-${randomUUID()}.tmp`)
  const recovery = `keep history writers stopped; original backup: ${join(backupDirectory, 'history.json')}`
  try {
    const json = JSON.stringify(catalog, (_, value) => typeof value === 'bigint' ? JSON.rawJSON(value.toString()) : value, 2)
    writeNew(staged, `${json}\n`)
  } catch (error) {
    throw new Error(`History staging failed: ${error.message}; ${recovery}`, { cause: error })
  }
  try { renameSync(staged, history) } catch (error) {
    removeAfterFailure(staged, new Error(`Could not replace ordinary history: ${error.message}; ${recovery}`, { cause: error }))
  }
}

function optionsOf(argv) {
  const options = {}
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i]
    if (arg === '--apply') options.apply = true
    else if (arg === '--confirm-stopped') options.confirmedStopped = true
    else if (arg === '--help') options.help = true
    else if (arg === '--history' || arg === '--backup-directory') {
      const value = argv[++i]
      if (!value || value.startsWith('--')) throw new Error(`Missing value for ${arg}`)
      const key = arg === '--history' ? 'history' : 'backupDirectory'
      if (key in options) throw new Error(`Repeated option ${arg}`)
      options[key] = value
    } else throw new Error(`Unknown option ${arg}`)
  }
  return options
}

function main(argv) {
  const options = optionsOf(argv)
  if (options.help) {
    console.log('Usage: node scripts/migrate-chat-identity.mjs --history <absolute-file> [--apply --confirm-stopped --backup-directory <new-absolute-directory>]')
    console.log('Without --apply, print the plan without writing. Read docs/chat-identity-migration.md before applying.')
    console.log('Apply only in a maintenance window with all ordinary history writers stopped. --confirm-stopped is an operator declaration, not a process check. This is not an online migration.')
    return
  }
  if (options.apply && !options.confirmedStopped) throw new Error('Stop all ordinary history writers in a maintenance window, then supply --confirm-stopped')
  const history = checkedFile(options.history, 'history')
  const original = readFileSync(history)
  const input = parseHistory(original)
  const legacy = Array.isArray(input)
  let removedPlacement = false
  function clean(row) {
    if (!object(row)) return
    for (const field of ["workspaceTarget", "workspace", "workspaceId", "workspaceName", "originalWorkspaceId", "originalWorkspaceName",
      "space", "spaceId", "spaceName", "originalSpaceId", "originalSpaceName", "tab", "tabId", "originalTabId", "pane", "paneId", "originalPaneId"]) {
      if (Object.hasOwn(row, field)) { delete row[field]; removedPlacement = true }
    }
  }
  function strip(row) { clean(row); clean(row?.launchOptions) }
  for (const row of legacy ? input : Array.isArray(input?.chats) ? input.chats : []) {
    strip(row)
    strip(row?.legacyMetadata)
    if (Array.isArray(row?.records)) row.records.forEach(strip)
  }
  if (Array.isArray(input?.sessions)) input.sessions.forEach(strip)
  if (legacy) validateLegacy(input)
  else validateCatalog(input, true)
  const catalog = legacy ? convert(input) : input
  const chats = unifiedGroups(catalog)
  const willMigrate = legacy || removedPlacement || !isDeepStrictEqual(catalog.chats, chats)
  catalog.chats = chats
  validateCatalog(catalog)
  const counts = { chats: chats.length, sessions: catalog.sessions.length }
  if (!options.apply || !willMigrate) {
    const result = options.apply
      ? { outcome: 'unchanged', ...counts, maintenance: MAINTENANCE }
      : { outcome: 'plan', ...counts, willMigrate }
    console.log(JSON.stringify(result))
    return
  }
  const backupDirectory = checkedPath(options.backupDirectory, 'backup-directory')
  saveBackup(backupDirectory, original)
  replaceHistory(history, catalog, backupDirectory)
  console.log(JSON.stringify({ outcome: 'migrated', ...counts, backupDirectory, maintenance: MAINTENANCE }))
}

try { main(process.argv.slice(2)) } catch (error) {
  console.error(error.message)
  process.exitCode = 1
}
