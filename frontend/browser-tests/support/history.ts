import fs from 'node:fs'
import path from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import type { E2EServer } from './support'

type Session = {
  sessionId: string
  harness: 'omp' | 'pi' | 'unknown'
  firstRecordedAt: number
  sessionName?: string
  launchTitle?: string
  cwd?: string
  sessionFile?: string
  sourceTaskId?: string
  launchOptions?: object
}

type Agent = { agentId: string; title?: string; memo?: string; rootless?: boolean }
export type HistoryFixture = Session & Agent

export function historyAgent(record: Session, agent: Partial<Agent> = {}): HistoryFixture {
  return { ...record, ...agent, agentId: agent.agentId ?? `agent-${record.sessionId}` }
}

function usingDatabase<T>(directory: string, run: (db: DatabaseSync) => T, readOnly = false): T {
  const db = new DatabaseSync(path.join(directory, 'pi-argonauts.db'), { readOnly })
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

export function seedConsoleHistory(server: E2EServer, records: {
  agentId: string; name: string; dockId: string; firstRecordedAt: number; purpose: 'chief' | 'manager' | null
}[]) {
  usingDatabase(server.dataDirectory, db => {
    const insert = db.prepare(`INSERT INTO inner_agents
      (agent_id, conversation_id, anchor_conversation_id, launch_run_id, runtime_kind, purpose,
       name, dock_id, cwd, model, thinking, first_recorded_at)
      VALUES (?, 1, ?, ?, ?, ?, ?, ?, ?, 'fixture/mechanical', 'off', ?)`)
    db.exec('BEGIN IMMEDIATE')
    for (const record of records) {
      const manager = record.purpose === 'manager'
      insert.run(record.agentId, manager ? 2 : null, manager ? `run-${record.agentId}` : null,
        record.purpose ? 'native' : 'legacy', record.purpose, record.name, record.dockId, server.dataDirectory, record.firstRecordedAt)
    }
    db.exec('COMMIT')
  })
}

function insertHistory(db: DatabaseSync, records: HistoryFixture[]) {
  const agent = db.prepare(`INSERT INTO agents
    (agent_id, title, memo, root_harness, root_session_id, first_recorded_at) VALUES (?, ?, ?, ?, ?, ?)`)
  const session = db.prepare(`INSERT INTO sessions
    (harness, session_id, agent_id, cwd, session_name, launch_title, session_file, source_task_id, launch_options, first_recorded_at)
    VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`)
  const groups = new Set<string>()
  db.exec('BEGIN IMMEDIATE')
  for (const record of records) {
    const { agentId, harness, sessionId, firstRecordedAt, rootless, launchOptions } = record
    if (!groups.has(agentId)) {
      agent.run(agentId, record.title ?? null, record.memo ?? null, rootless ? null : harness, rootless ? null : sessionId, firstRecordedAt)
      groups.add(agentId)
    }
    session.run(harness, sessionId, agentId, record.cwd ?? null, record.sessionName ?? null,
      record.launchTitle ?? null, record.sessionFile ?? null, record.sourceTaskId ?? null,
      launchOptions ? JSON.stringify(launchOptions) : null, firstRecordedAt)
  }
  db.exec('COMMIT')
}

export function historySnapshot(server: E2EServer) {
  return usingDatabase(server.dataDirectory, db => {
    db.exec('BEGIN')
    const agents = db.prepare('SELECT * FROM agents ORDER BY rowid').all()
    const sessions = db.prepare('SELECT * FROM sessions ORDER BY rowid').all()
    db.exec('COMMIT')
    return { agents, sessions }
  }, true)
}

export function blockHistoryReads(server: E2EServer) {
  usingDatabase(server.dataDirectory, db => db.exec('ALTER TABLE sessions RENAME TO unavailable_sessions'))
  return () => usingDatabase(server.dataDirectory, db => db.exec('ALTER TABLE unavailable_sessions RENAME TO sessions'))
}

// Abort the session write after any new Agent has been inserted, so a missing rollback is observable.
export function blockHistoryWrites(server: E2EServer) {
  const targets = ['INSERT ON sessions', 'UPDATE ON sessions', 'UPDATE ON agents']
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
