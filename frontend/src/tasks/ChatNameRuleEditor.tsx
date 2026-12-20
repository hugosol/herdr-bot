import { useLayoutEffect, useRef, useState, type KeyboardEvent } from 'react'

import { NAMING_FIELDS } from './chatNaming'

const TOKEN_PATTERN = /(\{(?:zone\.name|task\.name|agent|chat\.no)\})/

/** 从编辑器 DOM 还原规则；变量块按占位符序列化，删除按钮不进入规则。 */
function serializeNode(node: Node): string {
  if (node.nodeType === Node.TEXT_NODE) return node.textContent ?? ''
  if (node instanceof HTMLBRElement) return '\n'
  if (node instanceof HTMLElement && node.dataset.chatNameToken) return node.dataset.chatNameToken
  return Array.from(node.childNodes, serializeNode).join('')
}

function tokenNode(text: string, compact: boolean): HTMLSpanElement {
  const token = document.createElement('span')
  token.className = 'chat-name-token'
  token.dataset.chatNameToken = text
  token.dataset.testid = 'chat-name-token'
  token.contentEditable = 'false'
  token.spellcheck = false
  token.textContent = text
  const remove = document.createElement('button')
  remove.type = 'button'
  remove.className = 'chat-name-token__remove'
  remove.setAttribute('aria-label', `删除变量 ${text.slice(1, -1)}`)
  if (!compact) remove.textContent = '×'
  token.append(remove)
  return token
}

function currentRange(root: HTMLElement): Range {
  const selection = window.getSelection()
  if (selection?.rangeCount && root.contains(selection.getRangeAt(0).commonAncestorContainer)) {
    return selection.getRangeAt(0)
  }
  const range = document.createRange()
  range.selectNodeContents(root)
  range.collapse(false)
  return range
}

function selectRange(root: HTMLElement, range: Range) {
  root.focus()
  const selection = window.getSelection()
  selection?.removeAllRanges()
  selection?.addRange(range)
}

function renderValue(root: HTMLElement, value: string, compact: boolean, caret?: number) {
  root.replaceChildren()
  const range = caret === undefined ? null : document.createRange()
  for (const part of value.split(TOKEN_PATTERN)) {
    if (!part) continue
    const node = TOKEN_PATTERN.test(part) ? tokenNode(part, compact) : document.createTextNode(part)
    root.append(node)
    if (range && caret !== undefined) {
      if (caret <= part.length) {
        if (node instanceof Text) range.setStart(node, caret)
        else if (caret === 0) range.setStartBefore(node)
        else range.setStartAfter(node)
        caret = undefined
      } else caret -= part.length
    }
  }
  if (range) {
    if (!root.contains(range.startContainer)) range.setStart(root, root.childNodes.length)
    range.collapse(true)
    selectRange(root, range)
  }
}

/** A selection over a chip, or the chip immediately beside a collapsed caret. */
function deletionTarget(root: HTMLElement, backward: boolean) {
  const range = currentRange(root)
  const { startContainer: node, startOffset: offset } = range
  let candidate: Node | null
  if (!range.collapsed) {
    if (node !== root || range.endContainer !== root || range.endOffset !== offset + 1) return
    candidate = root.childNodes[offset]
  } else {
    if (node === root) candidate = root.childNodes[backward ? offset - 1 : offset]
    else if (offset === (backward ? 0 : node.textContent?.length)) {
      candidate = backward ? node.previousSibling : node.nextSibling
    } else return
    while (candidate instanceof Text && !candidate.length) {
      candidate = backward ? candidate.previousSibling : candidate.nextSibling
    }
  }
  if (candidate instanceof HTMLElement && candidate.dataset.chatNameToken) return candidate
}

/** Task shows the whole palette; the launch dialog opens it only on demand. */
export function ChatNameRuleEditor({ value, onChange, disabled = false, compact = false }: {
  value: string
  onChange: (value: string) => void
  disabled?: boolean
  compact?: boolean
}) {
  const id = compact ? 'chat-name-rule' : 'task-chat-name'
  const editor = useRef<HTMLDivElement>(null)
  const savedRange = useRef<Range | null>(null)
  const [open, setOpen] = useState(false)
  // DOM range edits (including ×) are not part of the browser's typing undo stack.
  const undo = useRef<string[]>([])
  const redo = useRef<string[]>([])

  useLayoutEffect(() => {
    const root = editor.current!
    if (serializeNode(root) !== value) {
      renderValue(root, value, compact)
      undo.current.length = redo.current.length = 0
    }
    for (const button of root.querySelectorAll('button')) button.disabled = disabled
    if (disabled) setOpen(false)
  }, [value, disabled, compact])

  function emit() {
    if (disabled) return
    const root = editor.current!
    if (root.childNodes.length === 1 && root.firstChild instanceof HTMLBRElement) root.replaceChildren()
    const next = serializeNode(root).replace(/\u00a0/g, ' ')
    if (compact && next !== value) {
      undo.current.push(value)
      if (undo.current.length > 100) undo.current.shift()
      redo.current.length = 0
    }
    // A typed or pasted placeholder becomes atomic without interrupting IME composition.
    if (compact && Array.from(root.childNodes).some(node => node instanceof Text && TOKEN_PATTERN.test(node.data))) {
      const prefix = currentRange(root).cloneRange()
      prefix.setStart(root, 0)
      renderValue(root, next, true, prefix.toString().length)
    }
    onChange(next)
  }

  function restore(forward: boolean) {
    const previous = (forward ? redo : undo).current.pop()
    if (previous === undefined) return
    const destination = forward ? undo : redo
    destination.current.push(value)
    let suffix = 0
    while (suffix < Math.min(value.length, previous.length) && value.at(-1 - suffix) === previous.at(-1 - suffix)) suffix++
    renderValue(editor.current!, previous, true, previous.length - suffix)
    setOpen(false)
    onChange(previous)
  }

  function removeToken(token: HTMLElement) {
    const range = document.createRange()
    range.selectNode(token)
    range.deleteContents()
    selectRange(editor.current!, range)
    emit()
  }

  function insert(node: Node) {
    const root = editor.current!
    const range = open && savedRange.current ? savedRange.current : currentRange(root)
    range.deleteContents()
    range.insertNode(node)
    range.setStartAfter(node)
    range.collapse(true)
    selectRange(root, range)
    setOpen(false)
    emit()
  }

  function onKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    if (disabled || event.nativeEvent.isComposing || event.target !== editor.current) return
    if (compact && (event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'z') {
      event.preventDefault()
      restore(event.shiftKey)
    } else if (event.key === 'Enter') {
      event.preventDefault()
    } else if (event.key === 'Backspace' || event.key === 'Delete') {
      const token = deletionTarget(event.currentTarget, event.key === 'Backspace')
      if (token) {
        event.preventDefault()
        removeToken(token)
      }
    }
  }

  return (
    <div className="chat-name-editor" onBlur={event => {
      if (!event.currentTarget.contains(event.relatedTarget)) setOpen(false)
    }} onKeyDown={event => {
      if (open && event.key === 'Escape') {
        event.preventDefault()
        setOpen(false)
        editor.current?.focus()
      }
    }}>
      <label id={`${id}-label`} className="zone-form__label" onClick={() => editor.current?.focus()}>
        {compact ? '标题' : '单行 chat-name 命名规则'}
      </label>
      <div
        ref={editor}
        id={id}
        className="chat-name-editor__surface"
        data-testid={id}
        data-placeholder={compact ? '输入标题或插入变量' : '输入固定文字，或插入下方变量'}
        role="textbox"
        aria-labelledby={`${id}-label`}
        aria-describedby={compact ? undefined : `${id}-hint`}
        aria-multiline="false"
        aria-disabled={disabled}
        contentEditable={!disabled}
        spellCheck={false}
        tabIndex={disabled ? -1 : 0}
        onMouseDown={event => { if (event.target instanceof HTMLButtonElement) event.preventDefault() }}
        onClick={event => {
          if (disabled || !(event.target instanceof Element)) return
          const token = event.target.closest<HTMLElement>('[data-chat-name-token]')
          if (!token) return
          if (event.target instanceof HTMLButtonElement) removeToken(token)
          else if (compact) {
            const range = document.createRange()
            range.selectNode(token)
            selectRange(event.currentTarget, range)
          }
        }}
        onInput={event => { if (!(event.nativeEvent as InputEvent).isComposing) emit() }}
        onCompositionEnd={emit}
        onKeyDown={onKeyDown}
        onPaste={event => {
          event.preventDefault()
          if (!disabled) insert(document.createTextNode(event.clipboardData.getData('text/plain').replace(/[\r\n]+/g, ' ')))
        }}
        onDrop={event => {
          event.preventDefault()
          if (!disabled) insert(document.createTextNode(event.dataTransfer.getData('text/plain').replace(/[\r\n]+/g, ' ')))
        }}
      />
      {compact ? <button type="button" className="chat-name-add" disabled={disabled}
        aria-label="插入命名字段" title="插入命名字段" aria-expanded={open} aria-controls={`${id}-fields`}
        onMouseDown={event => event.preventDefault()}
        onClick={event => {
          savedRange.current = currentRange(editor.current!).cloneRange()
          event.currentTarget.focus()
          setOpen(!open)
        }}>＋</button> : (
        <p id={`${id}-hint`} className="task-hint">
          文字可直接编辑；点击变量旁的 ×，或把光标放在变量后按退格，可整块删除。先定位光标再插入变量。
        </p>
      )}
      <fieldset id={`${id}-fields`} className="task-fields" hidden={compact && !open}>
        <legend>插入命名字段</legend>
        <div className="task-field-buttons">
          {NAMING_FIELDS.map(field => (
            <button key={field.key} type="button" data-testid={`insert-${field.key}`} disabled={disabled}
              aria-controls={id} onMouseDown={event => event.preventDefault()}
              onClick={() => insert(tokenNode(field.token, compact))}>
              ＋ {field.token}
            </button>
          ))}
          {compact && <button type="button" disabled={disabled || !undo.current.length}
            onMouseDown={event => event.preventDefault()} onClick={() => restore(false)}>撤销</button>}
        </div>
      </fieldset>
    </div>
  )
}
