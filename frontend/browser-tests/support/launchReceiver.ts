import { createCipheriv, createDecipheriv, createHash, randomBytes } from 'node:crypto'
import fs from 'node:fs'
import type { startLoopbackHttpServer } from './support'
import path from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'

// Act only as the remote endpoint. The packaged backend chooses the admission,
// authenticates the response and publishes the result over HTTP and SSE.
export function launchReceiver(directory: string): Parameters<typeof startLoopbackHttpServer>[0] {
  return async (request, response) => {
    if (request.method !== 'POST' || request.url !== '/input') return response.writeHead(404).end()
    const chunks: Buffer[] = []
    for await (const chunk of request) chunks.push(chunk)
    const packet = Buffer.concat(chunks)
    const nonce = packet.subarray(0, 12)
    const receipts = fs.readFileSync(path.join(directory, 'agent-registrations.jsonl'), 'utf8').trim().split('\n')
    for (const record of receipts.reverse()) {
      const { token, target, agentId, sessionId } = JSON.parse(record)
      const key = createHash('sha256').update(token).digest()
      const open = createDecipheriv('aes-256-gcm', key, nonce)
      open.setAAD(Buffer.from('connect-argo/input/v1'))
      open.setAuthTag(packet.subarray(-16))
      let plain: Buffer
      try { plain = Buffer.concat([open.update(packet.subarray(12, -16)), open.final()]) }
      catch { continue }
      const message = JSON.parse(plain.toString())
      if (message.agentId !== agentId || message.sessionId !== sessionId) return response.writeHead(403).end()
      const settings = JSON.parse(fs.readFileSync(path.join(directory, 'behavior.json'), 'utf8'))
      fs.appendFileSync(path.join(directory, 'calls.jsonl'), `${JSON.stringify({ ...message, kind: 'connect_input', target })}\n`)
      if (settings.prompt_delay_ms) await delay(settings.prompt_delay_ms)
      const gate = settings.prompt_gate
      if (gate) {
        const deadline = Date.now() + gate.timeout_ms
        while (!fs.existsSync(gate.wait_for_file) && !response.destroyed && Date.now() < deadline) await delay(20)
      }
      if (settings.drop_receipt) return response.destroy()
      const result = settings.reject_input ? { status: 'rejected', reason: settings.reject_input } : { status: 'submitted' }
      const iv = randomBytes(12)
      const seal = createCipheriv('aes-256-gcm', key, iv)
      seal.setAAD(Buffer.concat([Buffer.from('connect-argo/result/v1'), nonce]))
      response.writeHead(200, { 'content-type': 'application/octet-stream' })
      response.end(Buffer.concat([iv, seal.update(JSON.stringify(result)), seal.final(), seal.getAuthTag()]))
      return
    }
    response.writeHead(403).end()
  }
}
