import { useCallback, useEffect, useMemo, useRef, useState } from 'react'

import {
  fetchFile,
  type BrowseResult,
  type FileView,
} from '../../controllers/dockBrowserController'
import {
  buildHtmlReaderDocument,
  classifyHtmlReaderLink,
  isHtmlPath,
} from './htmlReader'
import { NierButton } from '../../app/NierButton'
import { readerAssetUrl } from '../../controllers/dockReaderController'
import { replaceReaderLocation } from './readerLocation'

/** 阅读模式内的 HTML 文件读取；只有 HTML 文本能替换当前文档。 */
function readFailure(result: BrowseResult<FileView>, path: string): string {
  if (result.kind === 'rejected') return result.message
  if (result.kind === 'unreachable') {
    return `无法确认 HTML 文件 ${path} 的读取结果：请求没有得到可用响应。`
  }
  if (result.value.preview.kind === 'binary') {
    return `不可阅读：${result.value.preview.reason}`
  }
  if (result.value.preview.kind === 'too-large') {
    return `文件大小 ${result.value.preview.size} 字节，超过预览上限 ${result.value.preview.limit} 字节；未加载完整内容。`
  }
  return `文件 ${path} 不是可阅读的 HTML 文本。`
}

/** 静态 HTML 阅读器；父页面维护链接与滚动，iframe 仍不允许执行脚本。 */
export function HtmlReaderView({
  dock,
  dockId,
  initialPath,
  initialSource,
  initialScrollY = 0,
  onClose,
}: {
  dock: string
  dockId: string
  initialPath: string
  initialSource?: string
  initialScrollY?: number
  onClose: () => void
}) {
  const [current, setCurrent] = useState({ path: initialPath, source: initialSource ?? null, scrollY: initialScrollY })
  const [loading, setLoading] = useState(initialSource === undefined)
  const [error, setError] = useState<{ path: string; scrollY: number; message: string } | null>(null)
  const [notice, setNotice] = useState<string | null>(null)
  const frameRef = useRef<HTMLIFrameElement>(null)
  const sequence = useRef(0)
  const disposeFrame = useRef<(() => void) | null>(null)

  const navigateTo = useCallback(
    async (path: string, scrollY = 0) => {
      if (!isHtmlPath(path)) {
        setLoading(false)
        setError({ path, scrollY, message: '只有 Dock 内的 HTML 文件可以在阅读模式中打开。' })
        return
      }
      const run = ++sequence.current
      setLoading(true)
      setError(null)
      setNotice(null)
      const result = await fetchFile(dock, path)
      if (sequence.current !== run) return
      setLoading(false)
      if (result.kind === 'ok' && result.value.preview.kind === 'text') {
        disposeFrame.current?.()
        disposeFrame.current = null
        setCurrent({ path, source: result.value.preview.content, scrollY })
        replaceReaderLocation({ dockId, path, scrollY })
        return
      }
      setError({ path, scrollY, message: readFailure(result, path) })
    },
    [dock, dockId],
  )

  useEffect(() => {
    replaceReaderLocation({ dockId, path: initialPath, scrollY: initialScrollY })
    if (initialSource === undefined) void navigateTo(initialPath, initialScrollY)
    return () => {
      sequence.current += 1
      disposeFrame.current?.()
      disposeFrame.current = null
    }
  }, [dockId, initialPath, initialSource, initialScrollY, navigateTo])

  const documentUrl = readerAssetUrl(dock, current.path)
  const srcDoc = useMemo(
    () => current.source === null ? '' : buildHtmlReaderDocument(current.source, documentUrl),
    [current.source, documentUrl],
  )

  function handleFrameLoad() {
    disposeFrame.current?.()
    const frameDocument = frameRef.current?.contentDocument
    if (frameDocument === null || frameDocument === undefined) return
    const scroller = frameDocument.scrollingElement ?? frameDocument.documentElement
    scroller.scrollTop = current.scrollY
    let timer: number | undefined
    let scrollY = scroller.scrollTop
    const saveScroll = () => {
      if (timer === undefined) return
      window.clearTimeout(timer)
      timer = undefined
      replaceReaderLocation({ dockId, path: current.path, scrollY })
    }
    // WebKit 不向禁脚本的 sandbox 文档交付 scroll 回调；从父页面读取，不放宽 sandbox。
    const sampleScroll = () => {
      const nextScrollY = scroller.scrollTop
      if (nextScrollY === scrollY) return
      scrollY = nextScrollY
      window.clearTimeout(timer)
      timer = window.setTimeout(saveScroll, 200)
    }
    const flushScroll = () => {
      sampleScroll()
      saveScroll()
    }
    const onVisibility = () => {
      if (document.visibilityState === 'hidden') flushScroll()
    }
    const poll = window.setInterval(sampleScroll, 100)
    const onClick = (event: MouseEvent) => {
      const target = event.target as { closest?: (selector: string) => Element | null } | null
      const anchor = target?.closest?.('a[href]')
      if (anchor === null || anchor === undefined) return
      const href = anchor.getAttribute('href')
      if (href === null) return
      const action = classifyHtmlReaderLink(href, documentUrl)
      switch (action.kind) {
        case 'anchor':
          return
        case 'dock':
          event.preventDefault()
          void navigateTo(action.path)
          return
        case 'external':
          event.preventDefault()
          window.open(action.url, '_blank', 'noopener,noreferrer')
          return
        case 'blocked':
          event.preventDefault()
          setNotice(action.reason)
          return
      }
    }
    frameDocument.addEventListener('click', onClick)
    window.addEventListener('pagehide', flushScroll)
    document.addEventListener('visibilitychange', onVisibility)
    disposeFrame.current = () => {
      window.clearInterval(poll)
      window.clearTimeout(timer)
      frameDocument.removeEventListener('click', onClick)
      window.removeEventListener('pagehide', flushScroll)
      document.removeEventListener('visibilitychange', onVisibility)
    }
  }

  return (
    <section
      className="html-reader"
      data-testid="html-reader"
      role="dialog"
      aria-modal="true"
      aria-label="HTML 阅读模式"
    >
      <header className="inspector-bar html-reader__bar">
        <code className="html-reader__path" data-testid="html-reader-path">
          {current.path}
        </code>
        <NierButton
          className="html-reader__exit"
          data-testid="exit-html-reader"
          onClick={onClose}
        >
          退出
        </NierButton>
      </header>

      {loading && <p className="html-reader__status" role="status">正在读取 HTML……</p>}
      {error !== null && (
        <div className="html-reader__error">
          <p data-testid="html-reader-error" role="alert">{error.message}</p>
          <NierButton disabled={loading} onClick={() => void navigateTo(error.path, error.scrollY)}>重试</NierButton>
          <NierButton onClick={onClose}>返回 Dock</NierButton>
        </div>
      )}
      {notice !== null && (
        <p className="html-reader__notice" data-testid="html-reader-notice" role="status">{notice}</p>
      )}

      {current.source !== null && <iframe
        ref={frameRef}
        className="html-reader__frame"
        data-testid="html-reader-frame"
        title={`HTML 阅读：${current.path}`}
        sandbox="allow-same-origin"
        referrerPolicy="no-referrer"
        srcDoc={srcDoc}
        onLoad={handleFrameLoad}
      />}
    </section>
  )
}
