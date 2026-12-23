import { afterEach, describe, expect, it, vi } from 'vitest'
import { loadMap, loadMapRules, mapFileInputs, saveMapRules, saveNode } from '../../src/controllers/schedulerController'

afterEach(() => vi.unstubAllGlobals())

const node = { title: 'Consumer', bot_id: 'worker', input_message: 'untouched input', dock: '', blocked_by: [] }
const draft = { id: 'B', content: '{}', revision: null, create: true }
function responseWith(fields: Record<string, unknown>) {
  vi.stubGlobal('fetch', vi.fn(async () => Response.json({ title: 'Map', description: '', variables: [{ id: 'material' }], nodes: {
    A: { ...node, outputs: { report: 'material' } },
    B: { ...node, ...fields },
  } })))
}

describe('Map public bindings', () => {
  const revision = { file: 'map.json', original: '{"title":"Map"}' }
  const rules = {
    variables: [
      { id: 'document', description: '业务委托及约束。', default: { path: 'docs/input.txt' } },
      { id: 'guide', default: { path: 'guide.txt', dock_id: 'team/materials' } },
      { id: 'focus', description: '重点', default: { text: '' } },
    ],
    inputs: { brief: { variable: 'document', mode: 'file', required: true }, priorities: { variable: 'focus', mode: 'text', required: false } },
    outputs: { result: 'document' },
  }

  it('saves defaults and derives launch fields by public name, not by variable ID', async () => {
    const fetcher = vi.fn().mockResolvedValueOnce(Response.json({ ...rules, revision }))
      .mockResolvedValueOnce(Response.json({ title: 'Map', description: '', nodes: {}, ...rules }))
    vi.stubGlobal('fetch', fetcher)
    const loaded = await loadMapRules('map.json')
    expect(loaded).toEqual({ ...rules, revision })
    const saved = await saveMapRules('map.json', loaded)
    expect(saved.outputs).toEqual({ result: 'document' })
    expect(mapFileInputs(saved)).toEqual([
      { id: 'brief', variable: 'document', mode: 'file', required: true, description: '业务委托及约束。' },
      { id: 'priorities', variable: 'focus', mode: 'text', required: false, description: '重点' },
    ])
    expect(fetcher.mock.calls[1]).toEqual(['/api/scheduler/maps/map.json/inputs', {
      method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(loaded),
    }])
  })

  it.each([
    { variables: undefined }, { variables: null }, { variables: [{}] }, { variables: [{ id: 'x', description: 7 }] },
    { variables: [{ id: 'x', default: null }] }, { variables: [{ id: 'x', default: { text: 'text', path: 'file' } }] },
    { variables: [{ id: 'x', default: { path: 'path', dock_id: null } }] }, { variables: [{ id: 'x', default: { text: {} } }] },
    { inputs: [] }, { inputs: null }, { inputs: { brief: { variable: 'document', mode: 'json', required: true } } },
    { inputs: { brief: { variable: 'document', mode: 'text' } } }, { inputs: { ' x': rules.inputs.brief } },
    { inputs: { brief: { ...rules.inputs.brief, schema: {} } } }, { outputs: { result: { variable: 'document' } } },
    { outputs: null }, { outputs: [] }, { map_input_rule: {} }, { map_output_rule: {} },
  ])('rejects malformed or obsolete rule responses: %j', async fields => {
    const response = { ...rules, ...fields }
    vi.stubGlobal('fetch', vi.fn(async (url, init) => Response.json(url.endsWith('/inputs') && !init
      ? { ...response, revision } : { ...response, title: 'Map', description: '', nodes: {} })))
    await expect(loadMapRules('map.json')).rejects.toThrow('响应无效')
    await expect(loadMap('map.json')).rejects.toThrow('响应无效')
    await expect(saveMapRules('map.json', { ...rules, revision })).rejects.toThrow('响应无效')
  })
})

describe('node dock schema boundary', () => {
  const inputs = { 'registered-repo': 'material' }
  it.each(['team/work', { type: 'dynamic' }, { type: 'dynamic', input_id: 'registered-repo' }, { type: 'dynamic', input_id: 'unresolved' }])('loads and confirms the exact dock representation: %j', async dock => {
    responseWith({ dock, inputs, auto_approved: false, auto_close: true })
    expect((await loadMap('map.json')).nodes.B).toEqual({ ...node, dock, inputs, auto_approved: false, auto_close: true })
    expect((await saveNode('map.json', { ...draft, content: JSON.stringify({ ...node, dock, inputs }) })).nodes.B.dock).toEqual(dock)
    const request = vi.mocked(fetch).mock.calls[1][1]!
    expect(JSON.parse(JSON.parse(request.body as string).content).dock).toEqual(dock)
  })

  it.each([
    null, [], {}, { type: 'fixed' }, { type: 'dynamic', default: 'team/work' }, { type: 'dynamic', value: 'team/work' },
    { type: 'dynamic', input_id: null }, { type: 'dynamic', input_id: '' }, { type: 'dynamic', input_id: '   ' },
    { type: 'dynamic', input_id: 'registered-repo', default: 'team/work' },
  ])('rejects invalid or preset-bearing dock objects: %j', async dock => {
    responseWith({ dock, inputs })
    await expect(loadMap('map.json')).rejects.toThrow('响应无效')
    await expect(saveNode('map.json', draft)).rejects.toThrow('响应无效')
  })
})

describe('node save response handoff schema boundary', () => {
  it('keeps local names and unresolved references without adding dependencies', async () => {
    const fields = { inputs: { source: 'material' }, outputs: { result: 'undeclared' } }
    responseWith(fields)
    const map = await saveNode('map.json', draft)
    expect(map.nodes.B).toEqual({ ...node, ...fields })
  })

  it.each([
    { input: '' }, { input_message: undefined }, { input_message: null }, { input_rule: [] }, { output_rule: [] },
    { inputs: [] }, { inputs: { source: { type: 'file', path: 'C:/input.txt' } } }, { inputs: { '': 'material' } },
    { outputs: [] }, { outputs: { result: null } }, { outputs: { result: 'bad ' } }, { inputs: null },
  ])('does not confirm a save with an invalid response: %j', async fields => {
    responseWith(fields)
    await expect(saveNode('map.json', draft)).rejects.toThrow('响应无效')
    expect(fetch).toHaveBeenCalledTimes(1)
  })
})
