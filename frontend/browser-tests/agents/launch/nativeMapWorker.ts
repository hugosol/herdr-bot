import fs from 'node:fs'
import path from 'node:path'
import { expect, type APIRequestContext } from '@playwright/test'

export async function registerMapWorker(request: APIRequestContext, endpoint: string, bots: string) {
  const name = 'Map worker'
  const response = await request.post(endpoint + '/api/tasks', { data: {
    name, taskType: 'normal', harness: 'pi', model: 'default', thinking: 'default', skill: null, prompt: '',
  } })
  expect(response.ok(), await response.text()).toBe(true)
  const task = (await response.json()).tasks.find((task: { name: string }) => task.name === name)
  fs.writeFileSync(path.join(bots, 'native-fixture.json'), JSON.stringify({
    id: 'native-fixture', name, when: '', description: '', input_rule: '', output_rule: '', task_id: task.id,
  }))
}
