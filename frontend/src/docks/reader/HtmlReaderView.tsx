import { useEffectEvent, useLayoutEffect, useRef, useState } from 'react'

import { NierButton } from '../../app/NierButton'
import { fetchFile, type BrowseResult, type FileView } from '../../controllers/dockBrowserController'
import { HtmlDocumentFrame, type HtmlPreviewProps } from './HtmlDocumentFrame'
import { isHtmlPath } from './htmlReader'
import {
  pushReaderLocation,
  readerDepth,
  readerProgress,
  replaceReaderLocation,
  selectedReaderLocation,
} from './readerLocation'
import { trackReaderScroll, type ReaderScroll } from './readerScroll'
import './htmlReader.css'

/** 与阅读模式使用同一净化文档；预览不读取或更新 HTML 阅读位置。 */
export function HtmlPreview(props: HtmlPreviewProps) {
  return <div className="html-preview">
    <HtmlDocumentFrame key={props.path} {...props} />
  </div>
}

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

type Destination = {
  path: string
  scrollY: number
  fragment?: string
}

/** 整页阅读只管理自己的文档历史；退出后保留原有的文件浏览视图。 */
export function HtmlReaderView({
  dock,
  dockId,
  initialPath,
  initialSource,
  initialScrollY,
  onClose,
}: {
  dock: string
  dockId: string
  initialPath: string
  initialSource?: string
  initialScrollY?: number
  onClose: () => void
}) {
  const [current, setCurrent] = useState<Destination & { source?: string }>(() => ({
    path: initialPath,
    source: initialSource,
    scrollY: initialScrollY ?? readerProgress(dockId, initialPath),
  }))
  const [error, setError] = useState<{ target: Destination; push: boolean; message: string } | null>(null)
  const [loading, setLoading] = useState(false)
  const dialog = useRef<HTMLDialogElement>(null)
  const sequence = useRef(0)
  const closing = useRef(false)
  const scroll = useRef<ReaderScroll | null>(null)

  async function navigate(target: Destination, push: boolean) {
    if (closing.current) return
    const run = ++sequence.current
    setError(null)
    if (!isHtmlPath(target.path)) {
      setLoading(false)
      setError({ target, push, message: '只有 Dock 内的 HTML 文件可以在阅读模式中打开。' })
      return
    }
    setLoading(true)
    const result = await fetchFile(dock, target.path)
    if (sequence.current !== run) return
    setLoading(false)
    if (result.kind !== 'ok' || result.value.preview.kind !== 'text') {
      setError({ target, push, message: readFailure(result, target.path) })
      return
    }
    if (push) {
      scroll.current?.flush()
      pushReaderLocation({ dockId, path: target.path, scrollY: target.scrollY })
    }
    setCurrent({ ...target, source: result.value.preview.content })
  }

  function close() {
    replaceReaderLocation(null)
    onClose()
  }

  function exit() {
    if (closing.current) return
    closing.current = true
    sequence.current++
    scroll.current?.flush()
    const depth = readerDepth()
    if (depth > 0) window.history.go(-depth)
    else close()
  }

  const onHistory = useEffectEvent(() => {
    if (closing.current) {
      close()
      return
    }
    const target = selectedReaderLocation()
    if (target?.dockId !== dockId) {
      onClose()
      return
    }
    void navigate(target, false)
  })
  const onKey = useEffectEvent((event: KeyboardEvent) => {
    if (event.key !== 'Escape') return
    event.preventDefault()
    exit()
  })
  const enter = useEffectEvent(() => {
    const target = { dockId, path: current.path, scrollY: current.scrollY }
    replaceReaderLocation(target)
    if (current.source === undefined) void navigate(target, false)
  })

  useLayoutEffect(() => {
    const element = dialog.current!
    element.showModal()
    enter()
    window.addEventListener('popstate', onHistory)
    window.addEventListener('keydown', onKey)
    return () => {
      sequence.current++
      window.removeEventListener('keydown', onKey)
      window.removeEventListener('popstate', onHistory)
      scroll.current?.stop()
      scroll.current = null
      element.close()
    }
  }, [])

  return (
    <dialog
      ref={dialog}
      className="html-reader"
      data-testid="html-reader"
      role="dialog"
      aria-modal="true"
      aria-label="HTML 阅读模式"
      aria-describedby="html-reader-path"
      aria-busy={loading}
      onCancel={event => { event.preventDefault(); exit() }}
    >
      <span hidden id="html-reader-path" data-testid="html-reader-path">{current.path}</span>
      <NierButton
        variant="primary" className="html-reader__exit" data-testid="exit-html-reader" onClick={exit}
        aria-label="退出阅读模式" aria-keyshortcuts="Escape" title="退出阅读模式 (Esc)"
      >
        <svg aria-hidden="true" width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor"
          strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
          <path d="M3 9h6V3m12 6h-6V3M3 15h6v6m12-6h-6v6" />
        </svg>
      </NierButton>
      {loading && <p className="html-reader__status" role="status">正在读取 HTML……</p>}
      {error && <div className="html-reader__error">
        <p data-testid="html-reader-error" role="alert">{error.message}</p>
        <NierButton onClick={() => void navigate(error.target, error.push)}>重试</NierButton>
        {current.source === undefined
          ? <NierButton onClick={exit}>返回 Dock</NierButton>
          : <NierButton onClick={() => {
            if (!error.push) replaceReaderLocation({ dockId, path: current.path, scrollY: scroll.current?.flush() ?? current.scrollY })
            setError(null)
          }}>继续阅读</NierButton>}
      </div>}
      {current.source !== undefined && <HtmlDocumentFrame
        key={current.path}
        dock={dock}
        path={current.path}
        source={current.source}
        fragment={current.fragment}
        onEscape={exit}
        onNavigate={(path, fragment) => void navigate({ path, fragment, scrollY: fragment ? 0 : readerProgress(dockId, path) }, true)}
        onRead={scroller => {
          if (!current.fragment) scroller.scrollTop = current.scrollY
          scroll.current = trackReaderScroll(scroller, dockId, current.path)
          return () => {
            scroll.current?.stop()
            scroll.current = null
          }
        }}
      />}
    </dialog>
  )
}
