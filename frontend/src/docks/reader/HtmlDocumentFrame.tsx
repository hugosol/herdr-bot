import { useEffectEvent, useLayoutEffect, useMemo, useState } from 'react'

import { NierButton } from '../../app/NierButton'
import { readerAssetUrl } from '../../controllers/dockReaderController'
import { buildHtmlReaderDocument, classifyHtmlReaderLink } from './htmlReader'

export type HtmlPreviewProps = {
  dock: string
  path: string
  source: string
  fragment?: string
  onNavigate: (path: string, fragment: string) => void
}

// srcdoc 的 <base> 指向资源路由；让浏览器处理 # 会离开净化文档。
function scrollToFragment(doc: Document, hash: string) {
  let name = hash.slice(1)
  try {
    name = decodeURIComponent(name)
  } catch {
    // 裸 % 也可以是 id 的一部分。
  }
  const target = doc.getElementById(name) ?? doc.getElementsByName(name)[0]
  if (target) {
    for (let parent = target.parentElement; parent; parent = parent.parentElement) {
      if (parent.localName === 'details') parent.setAttribute('open', '')
    }
    target.scrollIntoView()
  } else if (name === '' || name.toLowerCase() === 'top') {
    const scroller = doc.scrollingElement ?? doc.documentElement
    scroller.scrollTop = 0
  }
}

export function HtmlDocumentFrame({ dock, path, source, fragment, onNavigate, onEscape, onRead }: HtmlPreviewProps & {
  onEscape?: () => void
  onRead?: (scroller: Element) => () => void
}) {
  const [doc, setDoc] = useState<Document | null>(null)
  const [notice, setNotice] = useState<string | null>(null)
  const documentUrl = useMemo(() => readerAssetUrl(dock, path), [dock, path])
  const srcDoc = useMemo(() => buildHtmlReaderDocument(source, documentUrl), [source, documentUrl])
  const open = useEffectEvent(onNavigate)
  const escape = useEffectEvent((event: KeyboardEvent) => {
    if (event.key !== 'Escape' || !onEscape) return
    event.preventDefault()
    onEscape()
  })
  const startReading = useEffectEvent((document: Document) => onRead?.(document.scrollingElement ?? document.documentElement))

  useLayoutEffect(() => {
    if (doc && fragment) scrollToFragment(doc, fragment)
  }, [doc, fragment])

  useLayoutEffect(() => {
    if (!doc) return
    const stopReading = startReading(doc)
    const onClick = (event: MouseEvent) => {
      const target = event.target as Element | null
      const link = target?.closest?.('a[href], area[href]')
      if (!link) return
      event.preventDefault()
      if (event.type === 'auxclick' && event.button !== 1) return
      setNotice(null)
      const href = link.getAttribute('href')!.trim()
      const action = classifyHtmlReaderLink(href, documentUrl)
      switch (action.kind) {
        case 'anchor':
          scrollToFragment(doc, href)
          break
        case 'dock':
          if (action.path === path) scrollToFragment(doc, action.fragment)
          else open(action.path, action.fragment)
          break
        case 'external':
          window.open(action.url, '_blank', 'noopener,noreferrer')
          break
        case 'blocked':
          setNotice(action.reason)
      }
    }
    doc.addEventListener('click', onClick)
    doc.addEventListener('auxclick', onClick)
    doc.addEventListener('keydown', escape)
    return () => {
      stopReading?.()
      doc.removeEventListener('click', onClick)
      doc.removeEventListener('auxclick', onClick)
      doc.removeEventListener('keydown', escape)
    }
  }, [doc, documentUrl, path])

  return <>
    <iframe
      className="html-document-frame"
      data-testid={onRead ? 'html-reader-frame' : 'html-preview-frame'}
      title={`${onRead ? 'HTML 阅读' : 'HTML 预览'}：${path}`}
      sandbox="allow-same-origin"
      referrerPolicy="no-referrer"
      srcDoc={srcDoc}
      onLoad={event => setDoc(event.currentTarget.contentDocument)}
    />
    {notice && <div className="html-reader__notice">
      <p data-testid="html-reader-notice" role="status">{notice}</p>
      <NierButton onClick={() => setNotice(null)}>关闭</NierButton>
    </div>}
  </>
}
