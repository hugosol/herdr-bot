import { afterEach, expect, it, vi } from 'vitest'
import { loadBrowser, saveBrowser, selectTab } from '../../src/docks/browser/fileTabs'

afterEach(() => {
  vi.restoreAllMocks()
  localStorage.clear()
})

it('本地仅保留最近 30 个 Dock，重新访问的旧 Dock 和常驻顺序保留', () => {
  const state = loadBrowser('0')
  state.tabs = selectTab(state.tabs, 'main.ts', true)
  state.tabs = selectTab(state.tabs, 'index.html', true)
  state.tabs = selectTab(state.tabs, 'temp.txt')
  state.tabs = selectTab(state.tabs, 'main.ts')
  state.expanded.add('src')
  state.width = 375
  state.collapsed = true
  for (let i = 0; i < 30; i++) saveBrowser(String(i), state)
  saveBrowser('0', state)
  saveBrowser('30', state)
  expect(loadBrowser('1').tabs.paths).toEqual([])
  expect(loadBrowser('0')).toEqual({
    tabs: { selected: 'main.ts', paths: ['main.ts', 'index.html'], temporary: null },
    expanded: new Set(['src']), width: 375, collapsed: true,
  })
})

it('浏览器禁用存储时仍可在内存中固定和替换临时文件', () => {
  vi.spyOn(window, 'localStorage', 'get').mockImplementation(() => { throw new DOMException('Blocked', 'SecurityError') })
  const state = loadBrowser('offline')
  state.tabs = selectTab(state.tabs, 'a.ts', true)
  state.tabs = selectTab(state.tabs, 'b.ts')
  saveBrowser('offline', state)
  expect(selectTab(state.tabs, 'c.ts').paths).toEqual(['a.ts', 'c.ts'])
})
