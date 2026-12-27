import { nextTick, onBeforeUnmount, onMounted, ref, shallowRef } from 'vue'
import { followedChannelDrag, slotDrag } from './useChannelLinks'
import type { DragItem, GroupTarget } from './channelGroups'

type SlotMove =
  | { phase: 'start'; token: string; slot: number; login: string }
  | { phase: 'drop'; token: string; slot: number }
  | { phase:'cancel' | 'reject'; token:string }
  | { phase: 'finish'; token: string; slot: number }

declare global { interface Window { casterMoveSlot?: (request: SlotMove) => void } }

type Point = { x:number; y:number }

export interface SlotDragLifecycle {
  start: () => void
  allowsTarget?: (point: Point) => boolean
  touchPanY?: boolean
  finish: (placed: boolean, dragged: boolean, pointer: Point) => void
}

const scrollArea = '.channel-list:not(.searching), .channel-list.searching .group-contents'

export function editingChat() {
  return !!document.activeElement?.closest('#chat-pane :is(input, textarea, [contenteditable=true])')
}

export function useChannelDrag(locked: (index:number) => boolean, drop: (index:number, item:DragItem, group?:GroupTarget, slotOnly?:boolean) => boolean | void,
  preview: (hit: Element | null, item: DragItem | null, slotOnly?:boolean) => void) {
  const grabbing = ref(false)
  const nativeDragging = ref(false)
  const ghost = shallowRef<DragItem | null>(null)
  const position = ref({ x: 0, y: 0 })
  const target = ref(-1)
  const groupTarget = shallowRef<GroupTarget>()
  let press: { id: number; x: number; y: number; button: HTMLElement; item: DragItem; scroll:number; lifecycle?:SlotDragLifecycle } | null = null
  let pointer = {x:0, y:0}
  let nativeToken: string | undefined
  function endNativeMove() {
    if (nativeToken) window.casterMoveSlot?.({phase:'cancel', token:nativeToken})
    nativeToken = undefined
  }
  let suppressClick = false
  let frame = 0

  function locate(x:number,y:number) {
    const hit = press?.lifecycle?.allowsTarget?.({x,y}) === false ? null : document.elementFromPoint(x,y)
    const slot = hit?.closest<HTMLElement>('[data-slot]')?.dataset.slot
    const block = hit?.closest<HTMLElement>('[data-channel-group]')
    const id = block?.dataset.channelGroup
    const member = hit?.closest<HTMLElement>('[data-member]')?.dataset.member
    target.value = slot ? Number(slot)-1 : -1
    groupTarget.value = !press?.lifecycle && id && ghost.value?.type !== 'tile' ? {id,member} : undefined
    const list = hit?.closest<HTMLElement>(scrollArea)
    const sameGroup = press?.item.type === 'channel' && press.item.from === id && member
    if (press && (press.item.type === 'group' || sameGroup) && block && list && id) {
      const selector = sameGroup ? '[data-member]' : '[data-channel-group]'
      const source = press.button.closest<HTMLElement>(selector)
      const destination = hit?.closest<HTMLElement>(selector)
      if (source?.parentElement && destination && source.parentElement === destination.parentElement) {
        const siblings = Array.from(source.parentElement.children)
        const range = sameGroup ? siblings.filter(row => row.getAttribute('data-live') === source.dataset.live) : siblings
        const first = range[0]
        const last = range[range.length-1]
        const from = siblings.indexOf(source)
        const to = Math.max(siblings.indexOf(first),Math.min(siblings.indexOf(last),siblings.indexOf(destination)))
        const top = first.getBoundingClientRect().top
        const bottom = last.getBoundingClientRect().bottom
        const rect = source.getBoundingClientRect()
        const delta = Math.max(top - rect.top, Math.min(bottom - rect.bottom, y - press.y + list.scrollTop - press.scroll))
        groupTarget.value = {id,member:sameGroup ? siblings[to].getAttribute('data-member')! : undefined,sort:{from,to,height:source.offsetHeight,delta}}
      }
    }
    if (!nativeDragging.value) preview(hit,ghost.value,!!press?.lifecycle)
    return list
  }

  function grab(event: PointerEvent, item: DragItem, lifecycle?: SlotDragLifecycle) {
    if (!event.isPrimary || event.button !== 0 || press) return
    const button = event.currentTarget as HTMLElement
    if (item.type === 'group' && editingChat()) event.preventDefault()
    else button.focus({ preventScroll: true })
    grabbing.value = true
    if (!button.draggable) button.setPointerCapture(event.pointerId)
    pointer = {x:event.clientX, y:event.clientY}
    press = { id: event.pointerId, x: event.clientX, y: event.clientY, button, item, scroll:button.closest(scrollArea)?.scrollTop ?? 0, lifecycle }
    return true
  }

  function track(x:number,y:number) {
    const list = locate(x,y)
    if (!list) return
    const {top,bottom} = list.getBoundingClientRect()
    const edge = Math.min(32,(bottom-top)/3)
    const speed = y < top+edge ? -10 : y > bottom-edge ? 10 : 0
    if (!speed) return
    const before = list.scrollTop
    list.scrollTop += speed
    if (list.scrollTop !== before) frame = requestAnimationFrame(() => track(x,y))
  }

  function move(event: PointerEvent) {
    if (!press || event.pointerId !== press.id) return
    pointer = {x:event.clientX, y:event.clientY}
    press.lifecycle?.allowsTarget?.(pointer)
    if (!ghost.value) {
      const dx = event.clientX - press.x
      const dy = event.clientY - press.y
      if (Math.hypot(dx,dy) < 6) return
      if (event.pointerType === 'touch' && press.lifecycle?.touchPanY && Math.abs(dy) > Math.abs(dx)) {
        suppressClick = true
        return stop(false,true)
      }
    }
    const started = !ghost.value
    const current = press
    ghost.value = current.item
    suppressClick = true
    position.value = {
      x: event.clientX + (event.clientX > window.innerWidth - 230 ? -230 : 12),
      y: event.clientY + (event.clientY > window.innerHeight - 150 ? -150 : 10)
    }
    cancelAnimationFrame(frame)
    if (started && current.lifecycle) {
      current.lifecycle.start()
      void nextTick(() => {
        if (press === current) track(event.clientX,event.clientY)
      })
    } else track(event.clientX,event.clientY)
  }

  function stop(committed = false, retainCapture = false) {
    const previous = press
    const dragged = !!ghost.value
    cancelAnimationFrame(frame)
    if (previous && dragged && !committed) {
      const list = previous.button.closest(scrollArea)
      if (list) list.scrollTop = previous.scroll
    }
    nativeDragging.value = false
    grabbing.value = false
    press = null
    ghost.value = null
    preview(null,null)
    target.value = -1
    groupTarget.value = undefined
    if (!retainCapture && previous?.button.hasPointerCapture(previous.id)) previous.button.releasePointerCapture(previous.id)
    previous?.lifecycle?.finish(committed, dragged, pointer)
  }

  function cancel() { stop() }

  function finish(event: PointerEvent) {
    if (!press || event.pointerId !== press.id) return
    pointer = {x:event.clientX, y:event.clientY}
    if (ghost.value) {
      locate(event.clientX,event.clientY)
      if (press.lifecycle) return stop(drop(target.value,ghost.value,undefined,true) === true)
      drop(target.value,ghost.value,groupTarget.value)
    }
    stop(!!groupTarget.value || target.value >= 0)
  }
  function nativeGrab(event: DragEvent, item: DragItem) {
    const data = event.dataTransfer
    if (!data || item.type === 'group') return
    stop(true)
    if (item.type === 'tile') {
      if (!window.casterMoveSlot) return
      const token = crypto.randomUUID()
      nativeToken = token
      window.casterMoveSlot({phase:'start',token,slot:item.source + 1,login:item.login})
      data.effectAllowed = 'move'
      data.setData(slotDrag,token)
    } else {
      const url = 'https://www.twitch.tv/' + item.channel.login
      data.effectAllowed = 'copy'
      data.setData('text/uri-list',url)
      data.setData('text/plain',url)
      data.setData(followedChannelDrag,url)
    }
    nativeDragging.value = true
    grabbing.value = true
    ghost.value = item
  }
  function nativeMove(event: DragEvent) {
    if (!nativeDragging.value) return
    cancelAnimationFrame(frame)
    track(event.clientX,event.clientY)
    if (!event.dataTransfer) return
    if (ghost.value?.type === 'tile' && target.value >= 0) {
      event.preventDefault()
      event.dataTransfer.dropEffect = locked(target.value) ? 'none' : 'move'
    } else if (groupTarget.value) {
      event.preventDefault()
      event.dataTransfer.dropEffect = 'copy'
    }
  }
  function nativeDrop(event: DragEvent) {
    if (!nativeDragging.value || !ghost.value) return
    locate(event.clientX,event.clientY)
    if (ghost.value.type === 'tile') {
      endNativeMove()
      drop(target.value,ghost.value)
    }
    else if (groupTarget.value) drop(-1,ghost.value,groupTarget.value)
    cancel()
  }
  function nativeEnd(event:DragEvent) {
    if (event.dataTransfer?.dropEffect !== 'move') endNativeMove()
    nativeToken = undefined
    cancel()
  }
  function nativeLeave(event: DragEvent) {
    if (!nativeDragging.value || event.relatedTarget) return
    cancelAnimationFrame(frame)
    groupTarget.value = undefined
    target.value = -1
  }
  function resetClick() { suppressClick = false }
  function click(event:MouseEvent) {
    if (suppressClick && event.detail) {
      event.preventDefault()
      event.stopImmediatePropagation()
    }
  }
  function interrupted(event: PointerEvent) { if (event.pointerId === press?.id) cancel() }
  function key(event: KeyboardEvent) {
    if (event.key !== 'Escape') return
    if (nativeDragging.value) {
      endNativeMove()
      return cancel()
    }
    if (!press) return
    if (press.lifecycle) {
      event.preventDefault()
      event.stopImmediatePropagation()
      suppressClick = true
    } else if (press.item.type === 'group' && editingChat()) event.stopPropagation()
    stop(false,true)
  }
  onMounted(() => {
    window.addEventListener('pointerdown', resetClick, true)
    window.addEventListener('click',click,true)
    window.addEventListener('pointermove', move)
    window.addEventListener('dragover', nativeMove)
    window.addEventListener('drop', nativeDrop)
    window.addEventListener('dragleave', nativeLeave)
    window.addEventListener('dragend', nativeEnd)
    window.addEventListener('pointerup', finish)
    window.addEventListener('pointercancel', interrupted)
    window.addEventListener('lostpointercapture', interrupted)
    window.addEventListener('blur', cancel)
    window.addEventListener('keydown', key, true)
  })
  onBeforeUnmount(() => {
    endNativeMove()
    cancel()
    window.removeEventListener('pointerdown', resetClick, true)
    window.removeEventListener('click',click,true)
    window.removeEventListener('pointermove', move)
    window.removeEventListener('dragover', nativeMove)
    window.removeEventListener('drop', nativeDrop)
    window.removeEventListener('dragleave', nativeLeave)
    window.removeEventListener('dragend', nativeEnd)
    window.removeEventListener('pointerup', finish)
    window.removeEventListener('pointercancel', interrupted)
    window.removeEventListener('lostpointercapture', interrupted)
    window.removeEventListener('blur', cancel)
    window.removeEventListener('keydown', key, true)
  })
  return { grabbing, ghost, position, target, groupTarget, grab, nativeGrab, nativeDragging, cancel }
}
