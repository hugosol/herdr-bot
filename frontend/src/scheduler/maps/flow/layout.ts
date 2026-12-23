import type { Flow, FlowFile, Group, Port, Work } from './projection'

type Point = { x: number; y: number }
type Box = Point & { width: number; height: number }
type Item =
  | { kind: 'file'; file: FlowFile }
  | { kind: 'work'; work: Work }
  | { kind: 'group'; group: Group; content: Scene }
  | { kind: 'port'; port: Port; side: 'in' | 'out' }
type Block = Box & { item: Item; rank: number; incoming: number; next: Block[] }
type Anchor = Pick<Box, 'y' | 'height'>
type Link = { from: Block; to: Block; work?: string; file: string; start?: Anchor; end?: Anchor }
export type Scene = { width: number; height: number; blocks: Block[]; lines: { path: string; work?: string; file: string; boundary?: string }[]; unusedY?: number }

const margin = 24, gap = 48, rowGap = 22, header = 52
const middle = (box: Anchor) => box.y + box.height / 2

// Route skipped columns in separate lanes below the occupied rows. A long
// shared-input connection must never pass behind an intervening file card.
function route({ from, to, start, end }: Link, lane: number) {
  const x = from.x + from.width, y = middle(from), right = to.x
  const y1 = start ? from.y + header + middle(start) : y
  const y2 = end ? to.y + header + middle(end) : middle(to)
  if (to.rank !== from.rank + 1) {
    const exit = start ? y1 : y1 + Math.min(28, from.height / 4)
    const entry = end ? y2 : y2 + Math.min(28, to.height / 4)
    return `M${x} ${exit} h20 V${lane} H${right - 20} V${entry} h20`
  }
  const mid = (x + right) / 2
  return `M${x} ${y1} C${mid} ${y1} ${mid} ${y2} ${right} ${y2}`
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
  const columns: Block[][] = Array.from({ length: last + 1 }, () => [])
  for (const block of blocks) {
    if (block.item.kind === 'port' && block.item.side === 'out' && !block.next.length) block.rank = last
    columns[block.rank].push(block)
  }
  let width = margin, height = 0
  for (const column of columns) {
    if (!column.length) continue
    const widest = Math.max(...column.map(block => block.width))
    let y = margin
    for (const block of column) {
      block.x = width + (widest - block.width) / 2
      block.y = y
      y += block.height + rowGap
    }
    width += widest + gap
    height = Math.max(height, y - rowGap)
  }
  width = Math.max(240, width - gap + margin)
  for (const column of columns) {
    const bottom = column.at(-1)
    if (!bottom) continue
    const offset = (height - bottom.y - bottom.height) / 2
    for (const block of column) block.y += offset
  }
  const lines = links.map(link => {
    if (link.to.rank !== link.from.rank + 1) height += 16
    const endpoint = link.end ? link.to.item : link.from.item
    const boundary = endpoint.kind === 'group' ? endpoint.group.key : undefined
    return { path: route(link, height), work: link.work, file: link.file, boundary }
  })
  const scene: Scene = { width, height: height + margin, blocks, lines }
  if (unused.length) {
    scene.unusedY = scene.height
    scene.height += 36
    const count = Math.max(1, Math.min(4, Math.floor((width - margin) / 208)))
    for (const [i, block] of unused.entries()) {
      block.x = margin + i % count * 208
      block.y = scene.height + Math.floor(i / count) * 154
      scene.width = Math.max(scene.width, block.x + block.width + margin)
      blocks.push(block)
    }
    scene.height += Math.ceil(unused.length / count) * 154
  }
  return scene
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
      const block: Block = { item, width, height, x: 0, y: 0, rank: 0, incoming: 0, next: [] }
      target.push(block)
      return block
    }
    function connect(link: Link) {
      link.from.next.push(link.to)
      link.to.incoming++
      links.push(link)
    }
    const { files, works } = scope(group?.key ?? '')
    for (const file of files) terminals.set(file.key, add({ kind: 'file', file }, 188, 132, file.unused ? unused : blocks))
    if (group) {
      for (const side of ['in', 'out'] as const) {
        for (const port of side === 'in' ? group.inputs : group.outputs) {
          terminals.set(port.key, add({ kind: 'port', port, side }, 112, 46))
        }
      }
    }
    for (const work of works) {
      const label = add({ kind: 'work', work }, work.error ? 202 : 138, work.error ? 118 : 62)
      for (const file of new Set(work.inputs.map(p => p.key))) connect({ from: terminals.get(file)!, to: label, work: work.key, file })
      for (const file of new Set(work.outputs.map(p => p.key))) connect({ from: label, to: terminals.get(file)!, work: work.key, file })
    }
    if (!group) for (const child of flow.groups) {
      const content = draw(child)
      content.width = Math.max(320, content.width)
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
    }
    return arrange(blocks, links, unused)
  }
  return draw()
}
