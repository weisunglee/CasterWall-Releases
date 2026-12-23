export const messageLimit = 500
export const messageLength = (text: string) => Array.from(text).length

function draftLimit(text: string) {
  return /^[\s\p{Cf}\p{Default_Ignorable_Code_Point}\u0085]*\//u.test(text) ? 1200 : messageLimit
}

type ResolveEmote = (code: string) => string | undefined

export function createChatDraft() {
  let selection: Range | undefined
  let lastNodes: Node[] = []
  let composing = false

  function codeOf(node: Node) {
    return node instanceof HTMLImageElement && node.classList.contains('chat-media') ? node.alt : undefined
  }

  function serialize(node: Node): string {
    if (node.nodeType === Node.TEXT_NODE) return node.textContent ?? ''
    const code = codeOf(node)
    if (code) return code
    let text = ''
    let afterEmote = false
    for (const child of Array.from(node.childNodes)) {
      const part = serialize(child)
      if (!part) continue
      const emote = !!codeOf(child)
      if ((afterEmote || emote) && /\S$/u.test(text) && /^\S/u.test(part)) text += ' '
      text += part
      afterEmote = emote
    }
    return text
  }

  function emoteElement(code: string, url: string) {
    const image = document.createElement('img')
    image.alt = code
    image.src = url
    image.className = 'chat-media'
    image.referrerPolicy = 'no-referrer'
    image.draggable = false
    return image
  }

  function parts(text: string, resolve: ResolveEmote, before = '', after = '') {
    return text.split(/(\s+)/u).filter(Boolean).map((code, index, tokens) => {
      if (/^\s/u.test(code) || (index === 0 && /\S$/u.test(before)) ||
          (index === tokens.length - 1 && /^\S/u.test(after))) return code
      const image = resolve(code)
      return image ? emoteElement(code, image) : code
    })
  }

  function restore(editor: HTMLElement, text: string, resolve: ResolveEmote) {
    editor.replaceChildren(...parts(text, resolve))
  }

  function replaceSelection(editor: HTMLElement, range: Range, contents: HTMLElement) {
    editor.focus()
    const active = window.getSelection()
    if (!active) return false
    active.removeAllRanges()
    active.addRange(range)
    return document.execCommand('insertHTML', false, contents.innerHTML)
  }

  function complete(editor: HTMLElement, resolve: ResolveEmote) {
    const active = window.getSelection()
    if (composing || !active?.rangeCount || !active.isCollapsed) return false
    const range = active.getRangeAt(0).cloneRange()
    if (!editor.contains(range.startContainer)) return false
    const container = range.startContainer
    const node = container instanceof Text ? container : container.childNodes[range.startOffset - 1]
    if (!(node instanceof Text)) return false
    const offset = container === node ? range.startOffset : node.length
    let before = node.data.slice(0, offset)
    let first = node
    while (!/\s/u.test(before) && first.previousSibling instanceof Text) {
      first = first.previousSibling
      before = first.data + before
    }
    const code = before.match(/(?:^|\s)(\S+)$/u)?.[1]
    let after = node.data.slice(offset)
    let last = node
    while (!after && last.nextSibling instanceof Text) {
      last = last.nextSibling
      after = last.data
    }
    if (!code || /^\S/u.test(after)) return false
    const image = resolve(code)
    if (!image) return false
    range.setStart(first, before.length - code.length)
    if (range.toString() !== code) return false
    const contents = document.createElement('div')
    contents.append(emoteElement(code, image))
    if (messageLength(serialize(editor)) < messageLimit) contents.append(' ')
    return replaceSelection(editor, range, contents)
  }

  function remember(editor: HTMLElement) {
    const active = window.getSelection()
    if (!active?.rangeCount) return
    const range = active.getRangeAt(0)
    if (editor.contains(range.commonAncestorContainer)) selection = range.cloneRange()
  }

  function update(editor: HTMLElement): string {
    const text = serialize(editor)
    if (composing) return text
    if (messageLength(text) > draftLimit(text)) {
      editor.replaceChildren(...lastNodes.map(node => node.cloneNode(true)))
      selection = undefined
      return serialize(editor)
    }
    remember(editor)
    lastNodes = Array.from(editor.childNodes, node => node.cloneNode(true))
    return text
  }

  function clear(editor?: HTMLElement) {
    editor?.replaceChildren()
    selection = undefined
    lastNodes = []
    composing = false
  }

  function insert(editor: HTMLElement, text: string, options: { image?: string; pad?: boolean; resolve?: ResolveEmote }) {
    if (composing) return null
    remember(editor)
    const range = selection && editor.contains(selection.commonAncestorContainer)
      ? selection : document.createRange()
    if (range !== selection) {
      range.selectNodeContents(editor)
      range.collapse(false)
    }
    const left = range.cloneRange()
    left.selectNodeContents(editor)
    left.setEnd(range.startContainer, range.startOffset)
    const right = range.cloneRange()
    right.selectNodeContents(editor)
    right.setStart(range.endContainer, range.endOffset)
    const { image, pad, resolve } = options
    const prefix = left.cloneContents()
    const suffix = right.cloneContents()
    prefix.normalize()
    suffix.normalize()
    const before = serialize(prefix)
    const after = serialize(suffix)
    const followsEmote = prefix.lastChild && codeOf(prefix.lastChild)
    const precedesEmote = suffix.firstChild && codeOf(suffix.firstChild)
    const leading = pad && /\S$/u.test(before) ? ' ' : ''
    const trailing = pad && !/^\s/u.test(after) ? ' ' : ''
    const current = serialize(editor)
    const limit = draftLimit(current)
    const available = limit - messageLength(current) + messageLength(rangeText(range))
    if ((pad || limit > messageLimit) && messageLength(leading + text + trailing) > available) return null
    const inserted = pad ? text : Array.from(text).slice(0, Math.max(0, available)).join('')
    if (!inserted) return null
    const contents = document.createElement('div')
    if (resolve) {
      const remaining = text.slice(inserted.length)
      contents.append(...parts(inserted, resolve, followsEmote ? '' : before, remaining + (precedesEmote ? '' : after)))
      if (followsEmote || precedesEmote) {
        prefix.append(...Array.from(contents.childNodes, node => node.cloneNode(true)), suffix)
        if (messageLength(serialize(prefix)) > limit) return null
      }
    } else contents.append(leading, image ? emoteElement(text, image) : inserted, trailing)
    if (!replaceSelection(editor, range, contents)) return null
    return update(editor)
  }

  function rangeText(range: Range) {
    if (range.collapsed) return ''
    return serialize(range.cloneContents())
  }

  function copy(editor: HTMLElement, cut: boolean) {
    const active = window.getSelection()
    if (!active?.rangeCount || active.isCollapsed) return null
    const range = active.getRangeAt(0)
    if (!editor.contains(range.commonAncestorContainer)) return null
    const text = rangeText(range)
    if (cut) {
      range.deleteContents()
      remember(editor)
    }
    return text
  }

  return { clear, complete, copy, insert, remember, restore, update, setComposing: (value: boolean) => { composing = value } }
}
