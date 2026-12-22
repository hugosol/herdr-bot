import fs from 'node:fs'
import path from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import type { E2EServer } from './support'

type Session = {
  sessionId: string
  agentType: 'omp' | 'pi' | 'unknown'
  firstRecordedAt: number
  sessionName?: string
  launchTitle?: string
  cwd?: string
  sessionFile?: string
  sourceTaskId?: string
  launchOptions?: object
}

type Chat = { chatId: string; title?: string; memo?: string; rootless?: boolean }
export type HistoryFixture = Session & Chat

export function historyChat(record: Session, chat: Partial<Chat> = {}): HistoryFixture {
  return { ...record, ...chat, chatId: chat.chatId ?? `chat-${record.sessionId}` }
}

function usingDatabase<T>(directory: string, run: (db: DatabaseSync) => T, readOnly = false): T {
  const db = new DatabaseSync(path.join(directory, 'herdr-bot.db'), { readOnly })
  try {
    db.exec('PRAGMA busy_timeout = 2000')
    return run(db)
  } finally { db.close() }
}

// Only preloaded scenarios create their own database. All others exercise backend initialization.
export function createHistory(directory: string, records: HistoryFixture[]) {
  fs.mkdirSync(directory)
  const schema = fs.readFileSync(new URL('../../../backend/database/schema.sql', import.meta.url), 'utf8')
  usingDatabase(directory, db => {
    db.exec(schema)
    insertHistory(db, records)
  })
}

export function seedHistory(server: E2EServer, records: HistoryFixture[]) {
  usingDatabase(server.dataDirectory, db => insertHistory(db, records))
}

export function seedOrchestrateHistory(server: E2EServer, records: {
  chatId: string; name: string; zoneId: string; firstRecordedAt: number
}[]) {
  usingDatabase(server.dataDirectory, db => {
    const insert = db.prepare(`INSERT INTO inner_chats
      (chat_id, conversation_id, runtime_kind, purpose, name, zone_id, cwd, model, thinking, first_recorded_at)
      VALUES (?, 1, 'native', 'chief', ?, ?, ?, 'fixture/mechanical', 'off', ?)`)
    db.exec('BEGIN IMMEDIATE')
    for (const record of records) {
      insert.run(record.chatId, record.name, record.zoneId, server.dataDirectory, record.firstRecordedAt)
    }
    db.exec('COMMIT')
  })
}

function insertHistory(db: DatabaseSync, records: HistoryFixture[]) {
  const chat = db.prepare(`INSERT INTO chats
    (chat_id, title, memo, root_agent_type, root_session_id, first_recorded_at) VALUES (?, ?, ?, ?, ?, ?)`)
  const session = db.prepare(`INSERT INTO sessions
    (agent_type, session_id, chat_id, cwd, session_name, launch_title, session_file, source_task_id, launch_options, first_recorded_at)
    VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`)
  const groups = new Set<string>()
  db.exec('BEGIN IMMEDIATE')
  for (const record of records) {
    const { chatId, agentType, sessionId, firstRecordedAt, rootless, launchOptions } = record
    if (!groups.has(chatId)) {
      chat.run(chatId, record.title ?? null, record.memo ?? null, rootless ? null : agentType, rootless ? null : sessionId, firstRecordedAt)
      groups.add(chatId)
    }
    session.run(agentType, sessionId, chatId, record.cwd ?? null, record.sessionName ?? null,
      record.launchTitle ?? null, record.sessionFile ?? null, record.sourceTaskId ?? null,
      launchOptions ? JSON.stringify(launchOptions) : null, firstRecordedAt)
  }
  db.exec('COMMIT')
}

export function historySnapshot(server: E2EServer) {
  return usingDatabase(server.dataDirectory, db => {
    db.exec('BEGIN')
    const chats = db.prepare('SELECT * FROM chats ORDER BY rowid').all()
    const sessions = db.prepare('SELECT * FROM sessions ORDER BY rowid').all()
    db.exec('COMMIT')
    return { chats, sessions }
  }, true)
}

export function blockHistoryReads(server: E2EServer) {
  usingDatabase(server.dataDirectory, db => db.exec('ALTER TABLE sessions RENAME TO unavailable_sessions'))
  return () => usingDatabase(server.dataDirectory, db => db.exec('ALTER TABLE unavailable_sessions RENAME TO sessions'))
}

// Abort the session write after any new Chat has been inserted, so a missing rollback is observable.
export function blockHistoryWrites(server: E2EServer) {
  const targets = ['INSERT ON sessions', 'UPDATE ON sessions', 'UPDATE ON chats']
  usingDatabase(server.dataDirectory, db => {
    db.exec('BEGIN IMMEDIATE')
    targets.forEach((target, i) => db.exec(`CREATE TRIGGER deny_history_${i} BEFORE ${target}
      BEGIN SELECT RAISE(ABORT, 'browser history write blocked'); END`))
    db.exec('COMMIT')
  })
  return () => usingDatabase(server.dataDirectory, db => {
    db.exec('BEGIN IMMEDIATE')
    targets.forEach((_, i) => db.exec(`DROP TRIGGER deny_history_${i}`))
    db.exec('COMMIT')
  })
}
