import type { MapTextInputs } from '../controllers/workflowController'

export type SchedulerNavigation =
  | { kind: 'bot'; id: string }
  | { kind: 'map'; id: string; parameters?: MapTextInputs }

export function createBotLaunch(type: 'task' | 'map', ref: string): SchedulerNavigation {
  return { kind: 'map', id: 'create-bot-v2.json', parameters: { target_type: type, target_ref: ref } }
}
