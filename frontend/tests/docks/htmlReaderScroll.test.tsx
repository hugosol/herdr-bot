import { act, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { HtmlPreview, HtmlReaderView } from '../../src/docks/reader/HtmlReaderView'
import { readerProgress, saveReaderProgress, selectedReaderLocation } from '../../src/docks/reader/readerLocation'

const dock = 'C:\\work\\project'
const dockId = 'test/reader'
const path = 'page.html'

beforeEach(() => {
  vi.useFakeTimers()
  window.localStorage.clear()
  window.history.replaceState(null, '', '/')
})

afterEach(() => {
  vi.restoreAllMocks()
  vi.useRealTimers()
})

// jsdom 不解析 srcdoc；链接与滚动使用独立 Document，真实沙箱见浏览器测试。
function loadFrame(testId: string, html: string) {
  const frame = screen.getByTestId(testId) as HTMLIFrameElement
  const doc = frame.contentDocument!
  doc.body.innerHTML = html
  fireEvent.load(frame)
  return doc
}

function openReader(initialScrollY?: number, id = dockId, file = path) {
  const onClose = vi.fn()
  const initialSource = '<h1>Reader</h1>'
  const view = render(<HtmlReaderView
    dock={dock}
    dockId={id}
    initialPath={file}
    initialSource={initialSource}
    initialScrollY={initialScrollY}
    onClose={onClose}
  />)
  const doc = loadFrame('html-reader-frame', initialSource)
  return { view, scroller: doc.documentElement, onClose }
}

it('记录无 scroll 事件的阅读位置，卸载后不再覆盖其他链接', () => {
  const { view, scroller } = openReader(420)
  expect(scroller.scrollTop).toBe(420)
  scroller.scrollTop = 850
  act(() => { vi.advanceTimersByTime(400) })
  expect(new URL(window.location.href).searchParams.get('readerScroll')).toBe('850')
  scroller.scrollTop = 1200
  act(() => { vi.advanceTimersByTime(100) })
  view.unmount()
  window.history.replaceState(null, '', '/?other=keep')
  act(() => { vi.advanceTimersByTime(500) })
  expect(window.location.search).toBe('?other=keep')
  expect(readerProgress(dockId, path)).toBe(1200)
})

it('离开页面前立即保存尚未采样的阅读位置', () => {
  const { scroller } = openReader(420)
  scroller.scrollTop = 1300
  fireEvent(window, new Event('pagehide'))
  expect(new URL(window.location.href).searchParams.get('readerScroll')).toBe('1300')
  expect(readerProgress(dockId, path)).toBe(1300)
})

it('在文档内按 Esc 立即保存；同一本机绑定的不同 Dock ID 和不同路径不共用位置', () => {
  const first = openReader()
  first.scroller.scrollTop = 640
  fireEvent.keyDown(first.scroller, { key: 'Escape' })
  expect(first.onClose).toHaveBeenCalledOnce()
  expect(selectedReaderLocation()).toBeNull()
  first.view.unmount()
  const otherDock = openReader(undefined, 'other/reader')
  expect(otherDock.scroller.scrollTop).toBe(0)
  otherDock.view.unmount()
  const otherFile = openReader(undefined, dockId, 'folder/page.html')
  expect(otherFile.scroller.scrollTop).toBe(0)
  otherFile.view.unmount()
  expect(openReader().scroller.scrollTop).toBe(640)
})

it('退出后迟到的文档响应不会写回地址或覆盖已保存位置', async () => {
  const response = Response.json({ dock, path: 'next.htm', name: 'next.htm', size: 4, preview: { kind: 'text', content: 'next' } })
  vi.spyOn(window, 'fetch').mockImplementation(async () => {
    await new Promise(resolve => window.setTimeout(resolve, 100))
    return response
  })
  const reader = openReader(800)
  const doc = reader.scroller.ownerDocument
  doc.body.innerHTML = '<a href="next.htm">下一页</a>'
  fireEvent.click(doc.querySelector('a')!)
  expect(screen.getByRole('status')).toHaveTextContent('正在读取')
  expect(selectedReaderLocation()?.path).toBe(path)
  reader.scroller.scrollTop = 950
  fireEvent.click(screen.getByTestId('exit-html-reader'))
  reader.view.unmount()
  await act(async () => { await vi.advanceTimersByTimeAsync(100) })
  expect(selectedReaderLocation()).toBeNull()
  expect(readerProgress(dockId, path)).toBe(950)
})

it('分享链接的显式零位置优先于最近阅读位置，未指定位置的链接使用本地记录', () => {
  saveReaderProgress({ dockId, path, scrollY: 900 })
  window.history.replaceState(null, '', '/?readerDock=test%2Freader&readerFile=page.html')
  expect(selectedReaderLocation()?.scrollY).toBe(900)
  window.history.replaceState(null, '', `${window.location.search}&readerScroll=0`)
  expect(selectedReaderLocation()?.scrollY).toBe(0)
  expect(openReader(0).scroller.scrollTop).toBe(0)
})

it('保留最近阅读的 500 份文档，再次阅读的旧文档不会先被淘汰', () => {
  for (let i = 0; i < 500; i++) saveReaderProgress({ dockId, path: `${i}.html`, scrollY: i + 1 })
  const reopened = openReader(undefined, dockId, '0.html')
  expect(reopened.scroller.scrollTop).toBe(1)
  reopened.view.unmount()
  saveReaderProgress({ dockId, path: 'new.html', scrollY: 900 })
  expect(readerProgress(dockId, '0.html')).toBe(1)
  expect(readerProgress(dockId, '1.html')).toBe(0)
  expect(readerProgress(dockId, 'new.html')).toBe(900)
})

it('本地存储不可用时仍可通过 URL 保存进度并退出', () => {
  vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => { throw new DOMException('disabled') })
  vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => { throw new DOMException('disabled') })
  const reader = openReader()
  reader.scroller.scrollTop = 230
  fireEvent(window, new Event('pagehide'))
  expect(selectedReaderLocation()?.scrollY).toBe(230)
  fireEvent.keyDown(window, { key: 'Escape' })
  expect(reader.onClose).toHaveBeenCalledOnce()
  expect(selectedReaderLocation()).toBeNull()
})

it('预览不使用阅读位置，处理页内锚点，转交其他文档的片段并在新标签打开网页', () => {
  saveReaderProgress({ dockId, path, scrollY: 520 })
  const external = vi.spyOn(window, 'open').mockReturnValue(null)
  const onNavigate = vi.fn()
  const source = '<a href="#%E7%AB%A0">章</a><h2 id="章">目标</h2>' +
    '<a href="other.HTM#ref">跳转</a><a href="https://example.com/">外部</a>'
  const view = render(<HtmlPreview dock={dock} path={path} source={source} onNavigate={onNavigate} />)
  const doc = loadFrame('html-preview-frame', source)
  expect(doc.documentElement.scrollTop).toBe(0)
  const target = doc.getElementById('章')!
  target.scrollIntoView = vi.fn()
  const [anchor, next, link] = doc.querySelectorAll('a')
  fireEvent.click(anchor!)
  expect(target.scrollIntoView).toHaveBeenCalledOnce()
  expect(onNavigate).not.toHaveBeenCalled()
  fireEvent.click(next!)
  expect(onNavigate).toHaveBeenCalledWith('other.HTM', '#ref')
  fireEvent.click(link!)
  expect(external).toHaveBeenCalledWith('https://example.com/', '_blank', 'noopener,noreferrer')
  doc.documentElement.scrollTop = 1200
  fireEvent(window, new Event('pagehide'))
  view.unmount()
  expect(selectedReaderLocation()).toBeNull()
  expect(readerProgress(dockId, path)).toBe(520)
})
