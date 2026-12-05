import { afterEach, describe, expect, it, vi } from 'vitest'
import { saveResource, suiteRequest, type Suite } from '../../src/controllers/suiteController'

const omp = {
  id: 'source-tools-omp', name: '源入口工具 · OMP', harness: 'omp',
  skills: [{ kind: 'collection', path: '../skill collections' }, { kind: 'skill', path: '../skills/review' }],
  extensions: ['../omp native package', '../omp/entry.ts'], lsp: ['rust-analyzer'], mcp: ['search'], dap: ['codelldb'],
} satisfies Suite
const pi = {
  id: 'source-tools-pi', name: '源入口工具 · Pi', harness: 'pi', skills: ['../skills/review'],
  extensions: ['../pi/entry.ts', '${core.chat.toolkit}/pi/extra.ts'], prompts: ['../prompts/review.md'], codemode: 'only', mcp: [],
} satisfies Suite
const catalog = {
  suites: [omp, pi],
  mcp: [{ id: 'search', name: 'Search', description: 'Local search service', config: { command: 'search' } }],
  lsp: [{ id: 'rust-analyzer', name: 'rust-analyzer', description: 'Rust language service', config: { command: 'rust-analyzer', fileTypes: ['.rs'] } }],
  dap: [{ id: 'codelldb', name: 'CodeLLDB', description: 'Windows x64', config: {
    command: '../codelldb/adapter/codelldb.exe', languages: ['c', 'cpp', 'rust', 'zig'], connectMode: 'stdio',
  } }],
  fixedExtensions: [{ id: 'pi-connect-bot', label: '连接 Bot', agent: 'pi', kind: 'fixed', entrypoint: '/fixed/connect.ts', roles: ['standalone', 'manager', 'node', 'chief', 'chief-delegated'] }],
}

afterEach(() => vi.unstubAllGlobals())

describe('Single-harness Suite API contract', () => {
  it.each([omp, pi])('preserves the valid fields and direct source paths of $harness', async saved => {
    const fetch = vi.fn(async () => ({ ok: true, json: async () => catalog }))
    vi.stubGlobal('fetch', fetch)
    expect(await suiteRequest('PUT', saved.id, saved)).toEqual(catalog)
    expect(fetch).toHaveBeenCalledWith(`/api/suites/${saved.id}`, {
      method: 'PUT', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(saved),
    })
  })
  it.each([
    { ...omp, id: 'plain_tools' }, { ...pi, id: 'plain-pi-tools' },
    { ...omp, id: 'opposite-pi' }, { ...pi, id: 'opposite-omp' },
  ])('accepts $harness Suite ID $id without deriving its harness', async suite => {
    const response = { ...catalog, suites: [suite] }
    vi.stubGlobal('fetch', vi.fn(async () => ({ ok: true, json: async () => response })))
    expect(await suiteRequest()).toEqual(response)
  })
  it('sends the complete option as entered without adding its ID to the JSON', async () => {
    const raw = '{\n  "name": "Search", "description": "Updated", "config": { "command": "search" }\n}'
    const response = { ...catalog, mcp: [{ id: 'search', name: 'Search', description: 'Updated', config: { command: 'search' } }] }
    const fetch = vi.fn(async () => ({ ok: true, json: async () => response }))
    vi.stubGlobal('fetch', fetch)
    expect(await saveResource('mcp', 'search', raw)).toEqual(response)
    expect(fetch).toHaveBeenCalledWith('/api/suites/resources/mcp/search', {
      method: 'PUT', headers: { 'Content-Type': 'application/json' }, body: raw,
    })
  })
  it('preserves missing references so the editor can remove them', async () => {
    const stale = { ...catalog, dap: [] }
    vi.stubGlobal('fetch', vi.fn(async () => ({ ok: true, json: async () => stale })))
    expect(await suiteRequest()).toEqual(stale)
  })
  it.each([
    { suites: [], mcp: [] },
    { ...catalog, dap: undefined },
    { ...catalog, lsp: undefined },
    { ...catalog, mcp: ['search'] },
    { ...catalog, mcp: [{ ...catalog.mcp[0], description: undefined }] },
    { ...catalog, lsp: [{ ...catalog.lsp[0], config: [] }] },
    { ...catalog, dap: [{ ...catalog.dap[0], config: null }] },
    { ...catalog, extensions: [] },
    ...[
      { ...omp, skills: { omp: ['../legacy'] } }, { ...omp, skills: ['../legacy'] },
      { ...omp, skills: [{ kind: 'directory', path: '../unsupported' }] },
      { ...omp, skills: [{ kind: 'skill', path: '../extra', recursive: true }] },
      { ...omp, skills: [{ path: '../missing-kind' }] }, { ...omp, skills: [{ kind: 'collection' }] },
      { ...omp, skills: [{ kind: 'skill', path: 3 }] }, { ...omp, skills: [{ kind: 'skill', path: ' ' }] },
      { ...pi, skills: [false] }, { ...pi, skills: [{ kind: 'skill', path: '../pi' }] },
      { ...omp, extensions: { omp: [] } }, { ...omp, agents: ['omp'] },
      { ...omp, prompts: [] }, { ...omp, codemode: 'on' },
      { ...omp, lsp: { 'rust-analyzer': { command: 'rust-analyzer' } } }, { ...omp, lsp: [false] }, { ...pi, lsp: [] },
      { ...omp, dap: undefined }, { ...omp, dap: ['codelldb', false] }, { ...pi, dap: [] },
      { ...pi, codemode: undefined }, { ...pi, codemode: 'off' }, { ...pi, pi: { codemode: 'on' } },
      ...['', ' ', '../escape', 'folder/name', 'tools.name', '工具'].map(id => ({ ...omp, id })),
      { ...pi, name: '源入口工具 · OMP' },
    ].map(suite => ({ ...catalog, suites: [suite] })),
    { ...catalog, fixedExtensions: [{ ...catalog.fixedExtensions[0], kind: 'optional' }] },
    { ...catalog, fixedExtensions: [{ ...catalog.fixedExtensions[0], roles: ['unknown'] }] },
  ])('rejects incomplete or obsolete catalog responses: %j', async response => {
    vi.stubGlobal('fetch', vi.fn(async () => ({ ok: true, json: async () => response })))
    await expect(suiteRequest()).rejects.toThrow('Suite 响应无效，未确认保存。')
  })
})
