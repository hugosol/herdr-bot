import type { Flow, FlowFile, Group, Port, Work } from './projection'

type Anchor = { y: number; height: number }
type Slot = Anchor & { x: number; width: number; axis: number; left: Neighbor[]; right: Neighbor[] }
type Neighbor = { slot: Slot; offset: number }
type Item =
  | { kind: 'file'; file: FlowFile }
  | { kind: 'work'; work: Work }
  | { kind: 'group'; group: Group; content: Scene }
  | { kind: 'port'; port: Port; side: 'in' | 'out' }
type Block = Slot & { item: Item; rank: number; incoming: number; next: Block[] }
type Link = { from: Block; to: Block; work?: string; file: string; start?: Anchor; end?: Anchor; via?: Slot[] }
type Line = { path: string; work?: string; file: string; boundary?: string; entersFile?: boolean }
export type Scene = { width: number; height: number; blocks: Block[]; lines: Line[]; unusedY?: number }

const margin = 20, gap = 38, rowGap = 24, header = 48, fileWidth = 188
const middle = (box: Anchor) => box.y + box.height / 2
const axis = (slot: Slot) => slot.y + slot.axis
const pinOffset = (slot: Slot, pin?: Anchor) => pin ? header + middle(pin) : slot.axis

function slot(width: number, height: number): Slot {
  return { width, height, x: 0, y: 0, axis: height / 2, left: [], right: [] }
}

// A handoff has one shared inlet and one shared outlet, regardless of port count.
function route({ from, to, start, end, via }: Link, lane: number) {
  let x = from.x + from.width, y = from.y + pinOffset(from, start)
  const right = to.x, bottom = to.y + pinOffset(to, end)
  let path = `M${x} ${y}`
  if (to.rank <= from.rank) return `${path} h16 V${lane} H${right - 16} V${bottom} h16`
  function curve(target: number, level: number) {
    // Leave a straight landing for the arrow, even on a steep branch.
    const mid = (x + target) / 2
    if (y !== level) path += ` C${mid} ${y} ${mid} ${level} ${target - 10} ${level}`
    path += ` H${target}`
    y = level
  }
  if (via) for (const step of via) {
    curve(step.x, axis(step))
    x = step.x + step.width
    path += ` H${x}`
  }
  curve(right, bottom)
  return path
}

// Order each column by its neighbors' connection points, then separate collisions
// symmetrically. Group pins, not the center of a sub-Map, determine alignment.
function align(column: Slot[], side: 'left' | 'right') {
  for (const item of column) {
    const neighbors = item[side]
    if (!neighbors.length) continue
    let total = 0
    for (const { slot, offset } of neighbors) total += slot.y + offset
    item.y = total / neighbors.length
  }
  column.sort((a, b) => axis(a) - axis(b))
  let floor = -Infinity, shift = 0
  for (const item of column) {
    if (item.y < floor) {
      shift += floor - item.y
      item.y = floor
    }
    floor = item.y + item.height + rowGap
  }
  if (shift) for (const item of column) item.y -= shift / column.length
}

function arrange(blocks: Block[], links: Link[], unused: Block[]): Scene {
  const queue = blocks.filter(block => !block.incoming)
  for (const block of queue) {
    for (const next of block.next) {
      next.rank = Math.max(next.rank, block.rank + 1)
      if (!--next.incoming) queue.push(next)
    }
  }
  // Retain the declared edges of a cyclic definition without chasing the cycle.
  let last = 0
  for (const block of blocks) {
    if (block.incoming) block.rank = last + 1
    last = Math.max(last, block.rank)
  }
  const columns: Slot[][] = Array.from({ length: last + 1 }, () => [])
  for (const block of blocks) {
    if (block.item.kind === 'port' && block.item.side === 'out' && !block.next.length) block.rank = last
    columns[block.rank].push(block)
  }
  // Reserve a narrow passage through each skipped column instead of routing
  // shared inputs through intervening labels or around the entire diagram.
  function pair(a: Slot, b: Slot, exit: number, entry: number) {
    a.right.push({ slot: b, offset: entry - exit })
    b.left.push({ slot: a, offset: exit - entry })
  }
  for (const link of links) {
    const { from, to } = link
    if (to.rank <= from.rank) continue
    let previous: Slot = from, exit = pinOffset(from, link.start)
    for (let rank = from.rank + 1; rank < to.rank; rank++) {
      const step = slot(0, 6)
      columns[rank].push(step)
      link.via ??= []
      link.via.push(step)
      pair(previous, step, exit, step.axis)
      previous = step
      exit = step.axis
    }
    pair(previous, to, exit, pinOffset(to, link.end))
  }
  let width = margin
  for (const column of columns) {
    if (!column.length) continue
    const widest = Math.max(...column.map(item => item.width))
    let y = 0
    for (const item of column) {
      if (!item.width) item.width = widest
      item.x = width + (widest - item.width) / 2
      item.y = y
      y += item.height + rowGap
    }
    width += widest + gap
    align(column, 'left')
  }
  for (let i = last - 1; i >= 0; i--) align(columns[i], 'right')
  for (let i = 1; i <= last; i++) align(columns[i], 'left')
  width = Math.max(220, width - gap + margin)
  let top = Infinity, height = 0
  for (const column of columns) if (column.length) top = Math.min(top, column[0].y)
  for (const column of columns) for (const item of column) {
    item.y += margin - top
    height = Math.max(height, item.y + item.height)
  }
  const lines = links.map(link => {
    if (link.to.rank <= link.from.rank) height += 16
    const endpoint = link.end ? link.to.item : link.from.item
    const boundary = endpoint.kind === 'group' ? endpoint.group.key : undefined
    return { path: route(link, height), work: link.work, file: link.file, boundary, entersFile: link.to.item.kind === 'file' }
  })
  const scene: Scene = { width, height: height + margin, blocks, lines }
  if (unused.length) {
    scene.unusedY = scene.height
    scene.height += 34
    const stride = fileWidth + rowGap
    const count = Math.max(1, Math.min(4, Math.floor((width - margin) / stride)))
    for (const [i, block] of unused.entries()) {
      block.x = margin + i % count * stride
      block.y = scene.height + Math.floor(i / count) * (block.height + rowGap)
      scene.width = Math.max(scene.width, block.x + block.width + margin)
      blocks.push(block)
    }
    scene.height += Math.ceil(unused.length / count) * (unused[0].height + rowGap)
  }
  return scene
}

function labelWidth(title: string) {
  let width = 14
  for (const char of title) {
    width += char.charCodeAt(0) < 128 ? 8 : 14
    if (width >= 174) return 174
  }
  return Math.max(76, width)
}

export function layout(flow: Flow): Scene {
  const scopes = new Map<string, { files: FlowFile[]; works: Work[] }>()
  function scope(id: string) {
    let items = scopes.get(id)
    if (!items) { items = { files: [], works: [] }; scopes.set(id, items) }
    return items
  }
  for (const file of flow.files) scope(file.scope).files.push(file)
  for (const work of flow.works) scope(work.scope).works.push(work)

  function draw(group?: Group): Scene {
    const blocks: Block[] = [], unused: Block[] = [], links: Link[] = []
    const terminals = new Map<string, Block>()
    function add(item: Item, width: number, height: number, target = blocks) {
      const block: Block = { ...slot(width, height), item, rank: 0, incoming: 0, next: [] }
      target.push(block)
      return block
    }
    function connect(link: Link) {
      link.from.next.push(link.to)
      link.to.incoming++
      links.push(link)
    }
    const { files, works } = scope(group?.key ?? '')
    for (const file of files) {
      const wrapped = file.badges.length > 1 && file.badges.join(' · ').length > 14
      const height = (file.unused || (file.description && file.badges.length) ? 84 : 64) + (wrapped ? 16 : 0)
      terminals.set(file.key, add({ kind: 'file', file }, fileWidth, height, file.unused ? unused : blocks))
    }
    if (group) {
      for (const side of ['in', 'out'] as const) {
        for (const port of side === 'in' ? group.inputs : group.outputs) {
          terminals.set(port.key, add({ kind: 'port', port, side }, 96, 36))
        }
      }
    }
    for (const work of works) {
      const label = add({ kind: 'work', work }, work.error ? 202 : labelWidth(work.title), work.error ? 116 : 62)
      label.axis = 50
      for (const file of new Set(work.inputs.map(p => p.key))) connect({ from: terminals.get(file)!, to: label, work: work.key, file })
      for (const file of new Set(work.outputs.map(p => p.key))) connect({ from: label, to: terminals.get(file)!, work: work.key, file })
    }
    if (!group) for (const child of flow.groups) {
      const content = draw(child)
      content.width = Math.max(260, content.width)
      const notice = child.child.error || !child.child.map ? 64 : 0
      const frame = add({ kind: 'group', group: child, content }, content.width, 0)
      for (const pin of content.blocks) {
        if (pin.item.kind !== 'port') continue
        const file = pin.item.port.key
        const input = pin.item.side === 'in'
        const root = terminals.get(file)!
        if (input) {
          content.lines.push({ file, path: `M0 ${middle(pin)} H${pin.x}` })
          connect({ from: root, to: frame, end: pin, file })
        } else {
          const edge = pin.x + pin.width
          // An exported file can still feed work inside this child.
          if (pin.next.length) {
            const lane = content.height
            content.height += 20
            content.lines.push({ file, path: `M${edge} ${middle(pin)} h16 V${lane} H${content.width}` })
            connect({ from: frame, to: root, start: { y: lane, height: 0 }, file })
          } else {
            content.lines.push({ file, path: `M${edge} ${middle(pin)} H${content.width}` })
            connect({ from: frame, to: root, start: pin, file })
          }
        }
      }
      frame.height = header + Math.max(86, content.height + notice)
      frame.axis = frame.height / 2
    }
    return arrange(blocks, links, unused)
  }
  return draw()
}
