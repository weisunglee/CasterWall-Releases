import { nextTick, ref, shallowRef, toRaw, useId, type Ref } from 'vue'
import type { Line } from './ChatLine.vue'
import { messageLength, messageLimit } from './chatDraft'

function mentionAtCaret(editor: HTMLElement) {
  const selection = window.getSelection()
  if (!selection?.rangeCount || !selection.isCollapsed || !editor.contains(selection.anchorNode)) return
  const range = selection.getRangeAt(0).cloneRange()
  const container = range.startContainer
  const node = container instanceof Text ? container : container.childNodes[range.startOffset - 1]
  if (!(node instanceof Text)) return
  const offset = container === node ? range.startOffset : node.length
  let before = node.data.slice(0,offset)
  let first = node
  while (first.previousSibling instanceof Text && !/\s/u.test(before)) {
    first = first.previousSibling
    before = first.data + before
  }
  const token = before.match(/(?:^|[\s([{"'，。！？、：；（「『])([@＠][\p{L}\p{M}\p{N}_]*)$/u)?.[1]
  if (!token) return
  let start = before.length - token.length
  while (start >= first.length && first !== node && first.nextSibling instanceof Text) {
    start -= first.length
    first = first.nextSibling
  }
  range.setStart(first,start)
  let last = node
  let end = offset
  while (true) {
    end += last.data.slice(end).match(/^[\p{L}\p{M}\p{N}_]*/u)![0].length
    if (end < last.length || !(last.nextSibling instanceof Text)) break
    last = last.nextSibling
    end = 0
  }
  if (last.data[end] === ' ') end++
  range.setEnd(last,end)
  return {range,query:token.slice(1).toLowerCase()}
}

function recentSpeakers(lines: Line[]) {
  const seen = new Set<string>()
  const speakers = []
  for (let i = lines.length - 1; i >= 0; i--) {
    const {user,author,author_login} = lines[i]
    const login = author_login?.toLowerCase()
    if (!login || !/^[a-z0-9_]+$/.test(login) || seen.has(login) || (user && seen.has('#'+user))) continue
    seen.add(login)
    if (user) seen.add('#'+user)
    speakers.push({login,name:author || login})
  }
  return speakers
}

export function useMentions(editor: Ref<HTMLElement | undefined>, lines: () => Line[], message: Ref<string>) {
  const id = useId()
  const options = shallowRef<ReturnType<typeof recentSpeakers>>([])
  const index = ref(0)
  const cache = new WeakMap<Line[], typeof options.value>()
  let caret: Node | null = null
  let offset = 0

  function close() {
    if (options.value.length) options.value = []
    const selection = window.getSelection()
    caret = selection?.isCollapsed && editor.value?.contains(selection.anchorNode) ? selection.anchorNode : null
    offset = selection?.anchorOffset ?? 0
  }

  function refresh(input = false) {
    const box = editor.value
    if (!box || document.activeElement !== box) return
    const selection = window.getSelection()
    if (!input && selection?.isCollapsed && selection.anchorNode === caret && selection.anchorOffset === offset) return
    close()
    const token = mentionAtCaret(box)
    if (!token) return
    const current = toRaw(lines())
    const speakers = cache.get(current) ?? recentSpeakers(current)
    cache.set(current,speakers)
    const remaining = messageLimit - messageLength(message.value) + messageLength(token.range.toString())
    const matches = []
    for (const speaker of speakers) {
      if (speaker.login.length + 2 > remaining) continue
      if (!speaker.login.includes(token.query) && !speaker.name.toLowerCase().includes(token.query)) continue
      matches.push(speaker)
      if (matches.length === 12) break
    }
    options.value = matches
    index.value = 0
    nextTick(() => document.getElementById(id)?.scrollTo(0,0))
  }

  function choose(login: string) {
    const box = editor.value
    const token = box && mentionAtCaret(box)
    close()
    if (!token || !box || document.activeElement !== box) return
    const selection = window.getSelection()!
    selection.removeAllRanges()
    selection.addRange(token.range)
    document.execCommand('insertText',false,'@'+login+' ')
  }

  function handle(event: KeyboardEvent) {
    const count = options.value.length
    if (!count || !['ArrowUp','ArrowDown','Tab','Enter','Escape'].includes(event.key) ||
        (event.key === 'Tab' && (event.shiftKey || event.ctrlKey || event.metaKey || event.altKey))) return false
    event.preventDefault()
    event.stopPropagation()
    if (event.key === 'Escape') close()
    else if (event.key === 'ArrowUp' || event.key === 'ArrowDown') {
      index.value = (index.value + count + (event.key === 'ArrowUp' ? -1 : 1)) % count
      nextTick(() => document.getElementById(id+'-'+index.value)?.scrollIntoView({block:'nearest'}))
    } else if (!event.repeat) choose(options.value[index.value].login)
    return true
  }

  return {id,options,index,refresh,close,choose,handle}
}
