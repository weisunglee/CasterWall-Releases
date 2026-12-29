import { onBeforeUnmount, onMounted, ref, type Ref } from 'vue'
import { zoomed } from './playback'
import { parseChannel } from './wall'

const fields = 'input, textarea, select, [contenteditable], [role=textbox]'
const uri = 'text/uri-list'
const plain = 'text/plain'
export const slotDrag = 'application/x-casterwall-slot'
export const followedChannelDrag = 'application/x-casterwall-channel'

function readLink(data: DataTransfer) {
  const list = data.getData(uri)
  const lines = list ? list.split(/[\r\n]+/).map(line => line.trim()).filter(line => line && !line.startsWith('#'))
    : [data.getData(plain).trim()]
  return lines.length === 1 ? lines[0] : ''
}
function readChannel(value:string) {
  if (!/^https:\/\/(?:www\.)?twitch\.tv\/[a-z0-9_]+\/?(?:[?#][^\s]*)?$/i.test(value)) return ''
  return parseChannel(value)
}

export function useChannelLinks(wall: Readonly<Ref<HTMLElement | null>>, locked: (slot:number) => boolean, enabled: () => boolean,
  place: (slot: number, login: string, url?:string) => void, canAdd: () => boolean, add: (login: string) => void, move: (slot: number, token: string) => void) {
  const target = ref(0)
  const background = ref(false)
  let local = false
  let timer = 0

  function clear() {
    clearTimeout(timer)
    target.value = 0
    background.value = false
  }
  function available() {
    return enabled() && !document.fullscreenElement &&
      !document.querySelector('dialog[open], .tile-menu, [role=menu]')
  }
  function slotAt(element: Element) {
    const tile = element.closest<HTMLElement>('.tile[data-slot]')
    if (!tile || !wall.value?.contains(tile) || !available() || tile.matches('.editing, [inert]') ||
        (zoomed.value && zoomed.value !== tile)) return 0
    return Number(tile.dataset.slot)
  }
  function paste(event: ClipboardEvent) {
    const element = event.target
    if (event.defaultPrevented || !event.clipboardData || !(element instanceof HTMLElement) ||
        element !== document.activeElement) return
    const empty = element.matches('.link-paste textarea')
    if (!empty && element.closest(fields)) return
    const tile = element === wall.value ? element.querySelector('.tile.focused[data-slot]') : element
    if (!tile || (element !== wall.value && !empty && !element.matches('h2, video'))) return
    const slot = slotAt(tile)
    if (!slot || locked(slot) || (!empty && !tile.closest('.tile.focused'))) return
    event.preventDefault()
    const url = readLink(event.clipboardData)
    place(slot, readChannel(url),url)
  }
  function preview(element: Element, followed = false, timed = true, slotOnly = false) {
    clear()
    if (local && !followed) return
    target.value = slotAt(element)
    background.value = !slotOnly && element === wall.value && available() && !zoomed.value
    if (timed && (target.value || background.value)) timer = window.setTimeout(clear, 1200)
  }
  function commit(login: () => string, url?:string) {
    const slot = target.value
    const addToWall = background.value && canAdd()
    clear()
    if (slot && !locked(slot)) {
      place(slot, login(),url)
      return true
    }
    if (addToWall) add(login())
    return false
  }
  function drag(event: DragEvent) {
    const element = event.target
    const data = event.dataTransfer
    clear()
    if (!wall.value || !(element instanceof Element) || element.closest(fields) || !data) return
    event.preventDefault()
    const moving = data.types.includes(slotDrag)
    if (moving || data.types.includes(uri) || data.types.includes(plain)) {
      preview(element, data.types.includes(followedChannelDrag))
    }
    if (locked(target.value)) {
      data.dropEffect = 'none'
      if (event.type === 'drop') clear()
      return
    }
    const linkOnly = data.effectAllowed === 'link' || data.effectAllowed === 'linkMove'
    if (moving && local) return
    data.dropEffect = (target.value || (background.value && canAdd())) ? (moving ? 'move' : linkOnly ? 'link' : 'copy') : 'none'
    if (event.type !== 'drop') return
    if (moving) {
      if (target.value || (background.value && canAdd())) move(target.value, data.getData(slotDrag))
      clear()
    } else {
      const followed = data.types.includes(followedChannelDrag) && !local
      const accepted = target.value || (background.value && canAdd())
      const url = accepted ? readLink(data) : ''
      const login = readChannel(url)
      commit(() => login,url)
      if (followed && login && new URLSearchParams(location.search).has('wall')) window.casterAccount?.('focusmain')
    }
  }
  function leave(event: DragEvent) {
    if (!(event.relatedTarget instanceof Node) || !wall.value?.contains(event.relatedTarget)) clear()
  }
  function start(event: DragEvent) { local = !event.defaultPrevented }
  function end() { local = false; clear() }
  function key(event: KeyboardEvent) {
    if (event.key !== 'Escape' || (!target.value && !background.value)) return
    event.stopPropagation()
    clear()
  }
  const controller = new AbortController()
  onMounted(() => {
    const options = {capture:true, signal:controller.signal}
    window.addEventListener('dragstart', start, {signal:controller.signal})
    window.addEventListener('pointerdown', end, options)
    window.addEventListener('dragend', end, options)
    window.addEventListener('dragenter', drag, options)
    window.addEventListener('dragover', drag, options)
    window.addEventListener('dragleave', leave, options)
    window.addEventListener('drop', drag, options)
    window.addEventListener('blur', end, {signal:controller.signal})
    window.addEventListener('keydown', key, options)
  })
  onBeforeUnmount(() => {
    controller.abort()
    clear()
  })
  return { target, background, paste, preview, clear, commit }
}
