import type { Bot } from '../controllers/botController'

export function indexBotsByTask(bots: readonly Bot[]): Map<string, Bot[]> {
  const links = new Map<string, Bot[]>()
  for (const bot of bots) {
    if (!bot.task_id) continue
    const linked = links.get(bot.task_id)
    if (linked) linked.push(bot)
    else links.set(bot.task_id, [bot])
  }
  return links
}

export function isTaskVisible(linked: readonly Bot[] | undefined): boolean {
  return linked === undefined || linked.length === 0 || linked.some(bot => bot.visible)
}
