import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import type { E2EServer } from '../../support/support'

export const release = fileURLToPath(new URL('../../../../meta-data/', import.meta.url))
export const mapFile = 'create-bot-v2.json'
export const stages = [
  { node: 'align_requirements', file: 'bot-1794846408546638600-12332-0.json', bot: 'align-bot-requirements-v2', task: 'task-18e892cb6456b0d0-0' },
  { node: 'design_and_create', file: 'bot-1794850150349270100-12332-3.json', bot: 'bot-task-18e89651aa593290-1', task: 'task-18e89651aa593290-1' },
] as const

export function installCreateBot(server: E2EServer) {
  const maps = path.join(server.cwd, 'meta-data/workflow-maps')
  const bots = path.join(server.cwd, 'meta-data/bots')
  fs.mkdirSync(maps, { recursive: true })
  fs.mkdirSync(bots, { recursive: true })
  fs.copyFileSync(path.join(release, 'workflow-maps', mapFile), path.join(maps, mapFile))
  for (const { file } of stages) fs.copyFileSync(path.join(release, 'bots', file), path.join(bots, file))
  return maps
}
