import { execFileSync } from 'node:child_process'

// Run through cmd on Windows so npm's bun.cmd and standalone bun.exe both work.
const args = ['toolchain.mjs', process.versions.node]
const windows = process.platform === 'win32'
const result = execFileSync(windows ? 'cmd.exe' : 'bun', windows ? ['/d', '/c', 'bun', ...args] : args, {
  cwd: import.meta.dirname,
  encoding: 'utf8',
  stdio: ['ignore', 'pipe', 'inherit'],
})

export const { nodeTarget, versions } = JSON.parse(result)
