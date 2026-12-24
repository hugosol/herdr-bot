import type { MapNode, WorkflowMap } from '../../../controllers/schedulerController'

export const parseError = '文件流转关系解析错误，请检查 Map 定义。'

export type Child = { file: string; map?: WorkflowMap; error?: string; cycles?: Map<string, string> }
export type Port = { port: string; key: string }
export type FlowFile = {
  key: string
  scope: string
  id: string
  description: string
  badges: string[]
  unused: boolean
  sources: string[]
  details: string[]
}
export type Work = {
  key: string
  scope: string
  title: string
  inputs: Port[]
  outputs: Port[]
  error?: string
}
export type Group = { key: string; workKey: string; title: string; child: Child; inputs: Port[]; outputs: Port[] }
export type Flow = { files: FlowFile[]; works: Work[]; groups: Group[] }

type Level = {
  files: Map<string, FlowFile>
  nodes: Map<string, Work>
  parentIds: Map<FlowFile, string>
  returnedInputs: Map<string, string>
}

export function workKey(scope: string, id: string) {
  return JSON.stringify(['work', scope, id])
}

function level(map: WorkflowMap, scope: string, parent?: MapNode): Level | null {
  const files = new Map<string, FlowFile>()
  const nodes = new Map<string, Work>()
  for (const { id, description } of map.variables) {
    if (files.has(id)) return null
    files.set(id, {
      key: JSON.stringify(['file', scope, id]), scope, id, description: description ?? '',
      badges: [], unused: true, sources: [], details: [],
    })
  }

  const consumed = new Set<string>()
  const produced = new Set<string>()
  function ports(bindings: MapNode['inputs'], references: Set<string>): Port[] | null {
    const result: Port[] = []
    for (const [port, id] of Object.entries(bindings ?? {})) {
      const file = files.get(id)
      if (!file) return null
      references.add(id)
      file.unused = false
      result.push({ port, key: file.key })
    }
    return result
  }
  for (const [id, node] of Object.entries(map.nodes)) {
    const inputs = ports(node.inputs, consumed)
    const outputs = ports(node.outputs, produced)
    if (!inputs || !outputs) return null
    nodes.set(id, { key: workKey(scope, id), scope, title: node.title || id, inputs, outputs })
  }

  const parentIds = new Map<FlowFile, string>()
  const returnedInputs = new Map<string, string>()
  const publicInputs = new Map<string, string | undefined>()
  const publicOutputs = new Set<string>()
  const caller = parent ? `${parent.title} · ` : ''
  if (parent) {
    for (const port of Object.keys(parent.inputs ?? {})) if (!map.inputs || !Object.hasOwn(map.inputs, port)) return null
    for (const port of Object.keys(parent.outputs ?? {})) if (!map.outputs || !Object.hasOwn(map.outputs, port)) return null
  }
  for (const [port, input] of Object.entries(map.inputs ?? {})) {
    const file = files.get(input.variable)
    if (!file) return null
    file.unused = false
    const outer = parent?.inputs && Object.hasOwn(parent.inputs, port) ? parent.inputs[port] : undefined
    const requirement = input.required ? '必需' : '可选'
    const previous = publicInputs.get(file.id)
    if (outer && previous && previous !== outer) return null
    publicInputs.set(file.id, outer ?? previous)
    if (outer) parentIds.set(file, outer)
    const mode = input.mode === 'file' ? '文件' : '文本'
    const source = outer ? `父级变量 ${outer} → ` : parent ? '父级未传入 · ' : ''
    file.sources.push(`${caller}${source}流程输入 ${port}（${requirement} · ${mode}）${parent ? ` → ${file.id}` : ''}`)
  }
  for (const [port, id] of Object.entries(map.outputs ?? {})) {
    const file = files.get(id)
    if (!file) return null
    publicOutputs.add(id)
    file.unused = false
    const outer = parent?.outputs && Object.hasOwn(parent.outputs, port) ? parent.outputs[port] : undefined
    const original = publicInputs.get(id)
    if (outer) {
      if (original) returnedInputs.set(port, original)
      else if (parentIds.has(file) && parentIds.get(file) !== outer) return null
      else parentIds.set(file, outer)
    }
    const badge = parent && !outer ? '流程交付 · 父级未接收' : '流程交付'
    if (!file.badges.includes(badge)) file.badges.push(badge)
    const destination = outer ? ` → 父级变量 ${outer}` : parent ? ' · 父级未接收' : ''
    const passthrough = publicInputs.has(id) ? '（交回原文件）' : ''
    file.details.push(`${caller}${id} → 流程交付 ${port}${destination}${passthrough}`)
  }

  for (const { id, default: initial } of map.variables) {
    const file = files.get(id)!
    const input = publicInputs.has(id)
    if (input) file.badges.unshift('流程输入')
    else if (initial) file.badges.unshift('独立默认值')
    if (initial) {
      const value = 'text' in initial ? `默认文本：${JSON.stringify(initial.text)}` : `默认文件：${initial.dock_id ?? '管理者 Dock'} · ${initial.path}`
      file.sources.push(`${caller}${input ? '备选' : '独立'}${value}`)
    } else if (!input && !produced.has(id)) file.sources.push('未声明初始化来源')
    if (file.unused) file.badges.push('未引用')
    if (produced.has(id) && !consumed.has(id) && !publicOutputs.has(id)) file.badges.push('无下游引用')
  }
  return { files, nodes, parentIds, returnedInputs }
}

export function project(map: WorkflowMap, children: Map<string, Child>, parent?: MapNode): Flow | null {
  const current = level(map, '', parent)
  if (!current) return null
  const files = [...current.files.values()]
  const works: Work[] = []
  const groups: Group[] = []
  const aliases = new Map<string, FlowFile>()
  for (const [id, work] of current.nodes) {
    const child = children.get(id)
    if (!child || child.error) {
      if (child?.error) work.error = child.error
      if (work.error || work.inputs.length || work.outputs.length) works.push(work)
      continue
    }
    const group: Group = { key: id, workKey: work.key, title: work.title, child, inputs: work.inputs, outputs: work.outputs }
    groups.push(group)
    if (!child.map) continue
    const inner = level(child.map, id, map.nodes[id])
    if (!inner) {
      group.child = { file: child.file, error: parseError }
      continue
    }
    for (const file of inner.files.values()) {
      const outer = inner.parentIds.get(file)
      if (outer) aliases.set(file.key, current.files.get(outer)!)
      files.push(file)
    }
    for (const [nodeId, node] of inner.nodes) {
      const cycle = child.cycles?.get(nodeId)
      if (cycle) node.error = `循环引用：${cycle}`
      if (node.error || node.inputs.length || node.outputs.length) works.push(node)
    }
    if (inner.returnedInputs.size) {
      group.outputs = work.outputs.filter(({ port }) => !inner.returnedInputs.has(port))
      for (const [port, source] of inner.returnedInputs) {
        const output = map.nodes[id].outputs![port]
        if (output === source) continue
        const key = current.files.get(output)!.key
        const original = current.files.get(source)!
        if (aliases.has(key) && aliases.get(key) !== original) return null
        aliases.set(key, original)
      }
    }
  }
  if (!aliases.size) return { files, works, groups }

  // A returned alias can itself feed another call. Resolve all ports only after
  // every direct child has been read, regardless of node declaration order.
  const visible: FlowFile[] = []
  for (const file of files) {
    let target = aliases.get(file.key)
    if (!target) {
      visible.push(file)
      continue
    }
    let hops = 0
    while (aliases.has(target.key)) {
      if (++hops > aliases.size) return null
      target = aliases.get(target.key)!
    }
    aliases.set(file.key, target)
    if (file.description) target.details.push(`${file.scope ? map.nodes[file.scope].title : '当前 Map'} · ${file.id}：${file.description}`)
    target.details.push(...file.sources, ...file.details)
    for (const badge of file.badges) {
      if (file.scope ? badge !== '流程交付 · 父级未接收' : !badge.startsWith('流程交付')) continue
      if (!target.badges.includes(badge)) target.badges.push(badge)
    }
  }
  for (const edges of [works, groups]) for (const edge of edges) {
    for (const ports of [edge.inputs, edge.outputs]) for (const port of ports) {
      const file = aliases.get(port.key)
      if (file) port.key = file.key
    }
  }
  return { files: visible, works, groups }
}
