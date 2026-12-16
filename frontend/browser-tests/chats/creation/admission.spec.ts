import { spawn, type ChildProcess } from 'node:child_process'
import { once } from 'node:events'
import fs from 'node:fs'
import path from 'node:path'
import { expect, test } from '@playwright/test'
import { confirmChatAdmission, registerChat, startServer } from '../../support/support'
import { currentSnapshot, readCreation } from '../history/zoneHistoryLaunch'

// P40, S1/S2/S3/S5/S6: lose the SDK receipt *after* an independent process
// binding and authenticated admission. Missing controls are only a fault if
// this host offered them. Neither the loss nor the warning may block delivery.
for (const controls of [true, false]) {
  test(`AH33 lost receipt after admission: controls ${controls ? 'lost' : 'unsupported'}`, async ({ page }, info) => {
    const server = await startServer({ herdr: {} })
    const cwd = server.cwd
    const file = (name: string) => path.join(cwd, name)
    let child: ChildProcess | undefined
    try {
      fs.writeFileSync(file('host.mts'), `
        import fs from 'node:fs'
        import { setTimeout as delay } from 'node:timers/promises'
        export default {
          ${controls ? 'focus() { throw Error("missing target") }, close() { throw Error("missing target") },' : ''}
          async launch({env, cwd}, config, bind) {
            fs.appendFileSync(cwd + '/launches', env.HERDR_BOT_LAUNCH_ID + '\\n')
            while (!fs.existsSync(cwd + '/pid')) await delay(10)
            bind({pid: Number(fs.readFileSync(cwd + '/pid'))})
            while (!fs.existsSync(cwd + '/admitted')) await delay(10)
            throw Error('receipt lost before returning target')
          }
        }
      `)
      fs.writeFileSync(server.localConfigPath, [`core.node = '${process.execPath}'`, "core.agent_host.active = 'owned'",
        `core.agent_host.implementations.owned.entry = '${file('host.mts')}'`, fs.readFileSync(server.localConfigPath, 'utf8')].join('\n'))
      await server.restart()
      const post = async (route: string, data: object) => {
        const reply = await page.request.post(server.baseURL + route, { data })
        expect(reply.ok(), await reply.text()).toBe(true)
        return reply.json()
      }
      await post('/api/zones', { id: 'owned', path: cwd })
      const { tasks } = await post('/api/tasks', { name: 'Review', agent: 'pi', chatName: '{task.name} {chat.no}',
        model: 'default', thinking: 'default', skill: null, prompt: '' })
      const selection = { zone: 'owned', taskId: tasks[0].id }
      const { chatNo } = await post('/api/chats/preview', selection)
      await page.goto(server.baseURL)
      const input = 'Keep this conversation'
      const { id } = await post('/api/chats', { ...selection, chatNo, sendInitialMessage: true, input })
      // appendFileSync creates the file before the Worker writes the launch ID.
      const launches = file('launches')
      await expect.poll(() => fs.existsSync(launches) ? fs.readFileSync(launches, 'utf8') : '').toMatch(/^[^\r\n]+\n$/)
      const launchId = fs.readFileSync(launches, 'utf8').trim()
      child = spawn(process.execPath, ['-e', 'setTimeout(() => {}, 60000)'], { cwd, windowsHide: true })
      await once(child, 'spawn')
      fs.writeFileSync(file('pid.tmp'), String(child.pid))
      fs.renameSync(file('pid.tmp'), file('pid'))
      const facts = { agentType: 'pi', cwd, pid: child.pid }
      const sessionId = 'owned-native'
      for (const kind of ['launch_identity', 'launch_ready']) {
        await post('/api/sessions/events', { kind, sessionId, data: { ...facts, launchId } })
      }
      const connection = await registerChat(server, sessionId, { ...facts, launch: { launchId } })
      await confirmChatAdmission(server, connection)
      fs.writeFileSync(file('admitted'), '')
      await expect.poll(async () => (await readCreation(server, id)).stage).toBe('succeeded')
      const result = await readCreation(server, id)
      expect(result).toMatchObject({ chatId: connection.chatId, agentStartOutcome: 'started', inputSubmitted: true })
      expect(server.herdrCalls().filter(call => call.kind === 'connect_input')).toMatchObject([{ input, sessionId }])
      const { sessions } = await currentSnapshot(server)
      expect(sessions).toMatchObject([{ sessionId, online: true, deliverable: true }])
      const card = page.getByTestId('session-card')
      await expect(card).toContainText(sessionId)
      if (controls) {
        expect(sessions[0].hostControlWarning).toContain('定位和关闭')
        await expect(card).toContainText(sessions[0].hostControlWarning)
      } else {
        expect(sessions[0].hostControlWarning).toBeUndefined()
        await expect(card).not.toContainText(/定位|关闭已不可用/)
      }
      expect(child.exitCode).toBeNull()
      expect(fs.readFileSync(file('launches'), 'utf8')).toBe(launchId + '\n')
      fs.writeFileSync(info.outputPath('result.json'), JSON.stringify({ result, sessions }, null, 2))
      await page.screenshot({ path: info.outputPath('current.png'), fullPage: true })
    } finally {
      if (child?.pid && child.exitCode === null) {
        const exited = once(child, 'exit')
        child.kill()
        await exited
      }
      await server.cleanup()
    }
  })
}
