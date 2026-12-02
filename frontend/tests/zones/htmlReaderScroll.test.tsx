import { act, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { HtmlReaderView } from '../../src/zones/reader/HtmlReaderView'

beforeEach(() => {
  vi.useFakeTimers()
  window.history.replaceState(null, '', '/')
})

afterEach(() => {
  vi.useRealTimers()
})

function openReader() {
  const view = render(<HtmlReaderView
    zone="C:\\work\\project"
    zoneId="test/reader"
    initialPath="page.html"
    initialSource="<h1>Reader</h1>"
    initialScrollY={420}
    onClose={() => {}}
  />)
  const frame = screen.getByTestId('html-reader-frame')
  const frameDocument = document.implementation.createHTMLDocument('Reader')
  Object.defineProperty(frame, 'contentDocument', { configurable: true, value: frameDocument })
  fireEvent.load(frame)
  return { view, scroller: frameDocument.documentElement }
}

it('记录无 scroll 事件的阅读位置，卸载后不再覆盖其他链接', () => {
  const { view, scroller } = openReader()
  expect(scroller.scrollTop).toBe(420)
  scroller.scrollTop = 850
  act(() => { vi.advanceTimersByTime(400) })
  expect(new URL(window.location.href).searchParams.get('readerScroll')).toBe('850')
  scroller.scrollTop = 1200
  act(() => { vi.advanceTimersByTime(100) })
  view.unmount()
  window.history.replaceState(null, '', '/?layout=expanded')
  act(() => { vi.advanceTimersByTime(500) })
  expect(window.location.search).toBe('?layout=expanded')
})

it('离开页面前立即保存尚未采样的阅读位置', () => {
  const { scroller } = openReader()
  scroller.scrollTop = 1300
  fireEvent(window, new Event('pagehide'))
  expect(new URL(window.location.href).searchParams.get('readerScroll')).toBe('1300')
})
