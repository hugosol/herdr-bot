import {
  cpSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync,
  renameSync, rmSync, unlinkSync, writeFileSync,
} from 'node:fs'
import { dirname, join, posix, resolve, win32 } from 'node:path'

const nativeKeys = { mcp: 'mcpServers', lsp: 'servers', dap: 'adapters' }
const idPattern = /^[A-Za-z0-9_-]+$/
const object = value => value !== null && typeof value === 'object' && !Array.isArray(value) && !JSON.isRawJSON(value)

function readJson(file) {
  const bytes = readFileSync(file)
  let text, value
  try {
    text = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(bytes)
    value = JSON.parse(text, (_, item, context) => {
      if (typeof item === 'string' && !item.isWellFormed()) throw new Error('Invalid Unicode')
      // Native payloads can include integers outside JavaScript's safe range.
      return typeof item === 'number' ? JSON.rawJSON(context.source) : item
    })
  } catch (cause) {
    throw new Error(`Invalid UTF-8 or JSON in ${file}`, { cause })
  }
  // JSON.parse silently discards all but the last occurrence of a field.
  const stack = []
  for (const [token] of text.matchAll(/"[^"\\]*(?:\\.[^"\\]*)*"\s*:?|[{}]/g)) {
    if (token === '{') stack.push(new Set())
    else if (token === '}') stack.pop()
    else if (token.endsWith(':')) {
      const key = JSON.parse(token.slice(0, -1))
      if (!key.isWellFormed() || stack.at(-1).has(key)) throw new Error(`Invalid or duplicate field in ${file}: ${key}`)
      stack.at(-1).add(key)
    }
  }
  return value
}

function fields(record, allowed, label) {
  if (!object(record)) throw new Error(`Expected an object for ${label}`)
  for (const key of Object.keys(record)) {
    if (!allowed.includes(key)) throw new Error(`Unexpected field ${label}.${key}`)
  }
}

function entries(suite, key) {
  const values = suite[key] === undefined ? [] : suite[key]
  if (!Array.isArray(values)) throw new Error(`Expected an array for ${suite.id}.${key}`)
  return values
}

function rebase(path, base = '') {
  if (typeof path !== 'string' || !path.trim()) throw new Error('Expected a nonempty path')
  if (path.startsWith('${') || win32.isAbsolute(path)) return path
  return posix.join('../..', base, path.replaceAll('\\', '/'))
}

function definition(suite) {
  const { id, harness, name, codemode } = suite
  if (harness !== 'pi' && harness !== 'omp') throw new Error(`Invalid harness for ${id}`)
  const pi = harness === 'pi'
  const extra = pi ? ['prompts', 'codemode'] : ['lsp', 'dap']
  fields(suite, ['id', 'name', 'harness', 'skills', 'extensions', 'mcp', ...extra], id)
  const suffix = pi ? ' · Pi' : ' · OMP'
  const display = typeof name === 'string' && name.endsWith(suffix) ? name.slice(0, -suffix.length) : name
  if (typeof display !== 'string' || !display.trim()) throw new Error(`Invalid name for ${id}`)
  const skills = entries(suite, 'skills').map(source => {
    if (pi) return rebase(source)
    fields(source, ['kind', 'path'], `${id}.skills`)
    if (!['collection', 'skill'].includes(source.kind)) throw new Error(`Invalid skill kind for ${id}`)
    return rebase(source.path)
  })
  const result = { name: display, harness, skills, extensions: entries(suite, 'extensions').map(path => rebase(path)) }
  if (pi) {
    if (!['on', 'only'].includes(codemode)) throw new Error(`Invalid codemode for ${id}`)
    result.prompts = entries(suite, 'prompts').map(path => rebase(path))
    result.codemode = codemode
  }
  return result
}

function nativeConfig(file, kind) {
  const { config } = readJson(file) ?? {}
  if (!object(config)) throw new Error(`Expected a native config object in ${file}`)
  // Match the old command syntax. Do not interpret argv, env or adapter defaults.
  if (typeof config.command === 'string' && /^\.\.?[/\\]/.test(config.command)) {
    config.command = rebase(config.command, kind)
  }
  if (kind !== 'dap' && typeof config.cwd === 'string') config.cwd = rebase(config.cwd, kind)
  return config
}

function stagePackages(backup, output, resources) {
  const catalog = readJson(join(backup, 'suites.json'))
  fields(catalog, ['suites'], 'suites.json')
  if (!Array.isArray(catalog.suites)) throw new Error('Expected a suites array in suites.json')
  const ids = new Set()
  const configs = new Map()
  mkdirSync(output)
  for (const suite of catalog.suites) {
    const id = suite?.id
    if (typeof id !== 'string' || !idPattern.test(id)) throw new Error(`Invalid Suite ID: ${id}`)
    if (ids.has(id.toLowerCase())) throw new Error(`Conflicting Suite ID: ${id}`)
    ids.add(id.toLowerCase())
    const directory = join(output, id)
    mkdirSync(directory)
    const write = (kind, value) => writeFileSync(join(directory, `${kind}.json`), `${JSON.stringify(value, null, 2)}\n`, { flag: 'wx' })
    write('suite', definition(suite))
    for (const [kind, key] of Object.entries(nativeKeys)) {
      const selected = entries(suite, kind)
      if (!selected.length) continue
      const native = Object.create(null)
      for (const resource of selected) {
        if (typeof resource !== 'string' || !idPattern.test(resource) || !resources.get(kind)?.has(resource)) {
          throw new Error(`Unknown ${kind} resource for ${id}: ${resource}`)
        }
        if (Object.hasOwn(native, resource)) throw new Error(`Duplicate ${kind} resource for ${id}: ${resource}`)
        const file = join(backup, kind, `${resource}.json`)
        if (!configs.has(file)) configs.set(file, nativeConfig(file, kind))
        native[resource] = configs.get(file)
      }
      write(kind, { [key]: native })
    }
  }
  return ids.size
}

function absent(path) {
  if (lstatSync(path, { throwIfNoEntry: false })) throw new Error(`Refusing to overwrite ${path}`)
}

function snapshot(root, backup) {
  mkdirSync(backup)
  const resources = new Map()
  for (const name of ['suites.json', ...Object.keys(nativeKeys)]) {
    const source = join(root, name)
    const info = lstatSync(source, { throwIfNoEntry: false })
    if (!info && name !== 'suites.json') continue
    if (name === 'suites.json' ? !info?.isFile() : !info.isDirectory()) throw new Error(`Invalid or missing ${source}`)
    const copy = join(backup, name)
    cpSync(source, copy, {
      recursive: true, force: false, errorOnExist: true,
      filter(path) {
        const entry = lstatSync(path)
        if (!entry.isFile() && !entry.isDirectory()) throw new Error(`Refusing link or special file: ${path}`)
        return true
      },
    })
    if (info.isDirectory()) {
      const ids = new Set()
      for (const entry of readdirSync(copy, { withFileTypes: true })) {
        if (entry.isFile() && entry.name.endsWith('.json') && idPattern.test(entry.name.slice(0, -5))) {
          ids.add(entry.name.slice(0, -5))
        }
      }
      resources.set(name, ids)
    }
  }
  return resources
}

function migrate(root) {
  const parents = []
  for (let path = root; dirname(path) !== path; path = dirname(path)) parents.push(path)
  for (const path of parents.reverse()) {
    if (!lstatSync(path).isDirectory()) throw new Error(`Expected a directory without links: ${path}`)
  }
  const output = join(root, 'suites')
  const backup = join(root, 'suites-backup')
  absent(output)
  absent(backup)
  const stage = mkdtempSync(join(root, '.migrate-suites-'))
  try {
    const original = join(stage, 'backup')
    const packages = join(stage, 'packages')
    const resources = snapshot(root, original)
    const count = stagePackages(original, packages, resources)
    absent(backup)
    renameSync(original, backup)
    absent(output)
    renameSync(packages, output)
    // Only retire catalog files. Executables and working directories can still
    // be targets of the rebased native paths.
    unlinkSync(join(root, 'suites.json'))
    for (const [kind, ids] of resources) {
      for (const id of ids) unlinkSync(join(root, kind, `${id}.json`))
    }
    console.log(JSON.stringify({ suites: count, directory: output, backupDirectory: backup }))
  } finally {
    rmSync(stage, { recursive: true, force: true })
  }
}

try {
  if (process.argv.length !== 3 || !process.argv[2] || process.argv[2].startsWith('--')) {
    throw new Error('Stop all metadata writers, then run: node scripts/migrate-suites.mjs <meta-data-directory>')
  }
  migrate(resolve(process.argv[2]))
} catch (error) {
  console.error(error.message)
  process.exitCode = 1
}
