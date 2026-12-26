import { execFileSync } from 'node:child_process'
import { mkdirSync } from 'node:fs'
import path from 'node:path'
import { checkToolchain } from './toolchain.mjs'

const node = execFileSync('node', ['-p', 'process.versions.node'], { encoding: 'utf8' }).trim()
for (const warning of checkToolchain({ node, bun: Bun.version }).warnings) console.warn(warning)

const root = path.resolve(import.meta.dirname, '..')
const source = path.resolve(process.argv[2] ?? path.join(root, '../pi-babel'))
const output = path.join(root, '.test-artifacts/pi-babel/durable-workflow.mjs')
mkdirSync(path.dirname(output), { recursive: true })
execFileSync(process.execPath, ['run', 'build:native-workflow', '--', '--outfile', output], {
  cwd: source, stdio: 'inherit',
})
console.log(`测试工作流模块：${output}`)
