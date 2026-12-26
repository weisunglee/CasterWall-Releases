import { nextTick, onBeforeUnmount, onMounted, ref, type Ref } from 'vue'
import { currentWallNumber } from './wallNames'

type Pane = 'chat' | 'sidebar'
type Widths = Partial<Record<Pane, number | null>>
const ranges = { chat: [286, 640], sidebar: [200, 420] } as const
const storageKey = 'casterwall.panes.' + currentWallNumber

declare global {
  interface Window {
    casterPaneWidths?: Widths
    casterSavePaneWidths?: (pane_widths: Widths) => void
  }
}

export const resizingPane = ref(false)

export function usePaneWidths(workspace: Readonly<Ref<HTMLElement | null>>) {
  let saved: Widths = {}
  let dragAnchor: object | undefined
  let finishDrag: (() => void) | undefined

  function apply(pane: Pane, width: number | null | undefined) {
    const root = workspace.value
    if (!root) return
    const name = '--saved-' + pane
    const value = width == null ? '' : width + 'px'
    if (root.style.getPropertyValue(name) === value) return
    const log = root.querySelector<HTMLElement>('.chat-pane:not([inert]) [role="log"]')
    log?.dispatchEvent(new CustomEvent('cw-pane-before-resize', { detail: dragAnchor }))
    if (value) root.style.setProperty(name, value)
    else root.style.removeProperty(name)
    log?.dispatchEvent(new Event('cw-pane-after-resize'))
  }

  function restore() {
    if (resizingPane.value) return
    let raw: Widths | undefined
    try {
      raw = window.ipc ? window.casterPaneWidths : JSON.parse(localStorage.getItem(storageKey) ?? 'null')
    } catch {}
    for (const pane of ['chat', 'sidebar'] as const) {
      const value = raw?.[pane]
      const [min, max] = ranges[pane]
      saved[pane] = typeof value === 'number' && Number.isInteger(value) && value >= min && value <= max ? value : null
      apply(pane, saved[pane])
    }
  }

  function save(pane: Pane, value: number | null) {
    saved = { ...saved, [pane]: value }
    try {
      if (window.ipc) {
        window.casterPaneWidths = saved
        window.casterSavePaneWidths?.(saved)
      } else localStorage.setItem(storageKey, JSON.stringify(saved))
    } catch {}
  }

  function bind(handle: HTMLElement, pane: Pane) {
    const events = new AbortController()
    const options = { signal: events.signal }
    const [min, max] = ranges[pane]
    const direction = pane === 'chat' ? -1 : 1
    const target = handle.closest('.workspace')?.querySelector<HTMLElement>(pane === 'chat' ? '#chat-pane' : '#channels')
    if (!target) return
    const width = () => Math.round(target.getBoundingClientRect().width)
    function report() {
      handle.setAttribute('aria-valuemin', String(Math.min(min, width())))
      handle.setAttribute('aria-valuemax', String(max))
      handle.setAttribute('aria-valuenow', String(width()))
    }
    const observer = new ResizeObserver(report)
    observer.observe(target)
    const limit = (value: number) => Math.round(Math.max(min, Math.min(max, value)))

    handle.addEventListener('keydown', event => {
      if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return
      event.preventDefault()
      event.stopPropagation()
      if (resizingPane.value) return
      const start = width()
      const step = 10 * direction * (event.key === 'ArrowRight' ? 1 : -1)
      if (start < min && step < 0) return
      apply(pane, limit(start + step))
      if (start !== width()) save(pane, width())
      else apply(pane, saved[pane])
    }, options)

    handle.addEventListener('dblclick', event => {
      event.preventDefault()
      event.stopPropagation()
      apply(pane, null)
      save(pane, null)
    }, options)

    handle.addEventListener('pointerdown', event => {
      if (event.button !== 0 || !event.isPrimary || resizingPane.value) return
      event.preventDefault()
      event.stopPropagation()
      const dragEvents = new AbortController()
      const capture = { signal: dragEvents.signal, capture: true }
      const previouslyFocused = document.activeElement
      const pointer = event.pointerId
      const start = width()
      const origin = event.clientX
      let x = origin
      let frame = 0
      dragAnchor = {}
      resizingPane.value = true
      handle.setPointerCapture(pointer)
      handle.dataset.resizing = ''
      const shield = document.createElement('div')
      shield.className = 'pane-resize-shield'
      document.body.append(shield)

      function update() {
        frame = 0
        const delta = (x - origin) * direction
        apply(pane, !delta || (delta < 0 && start < min) ? saved[pane] : limit(start + delta))
      }

      function finish(cancel: boolean) {
        dragEvents.abort()
        cancelAnimationFrame(frame)
        if (cancel) apply(pane, saved[pane])
        else {
          update()
          if (width() !== start && x !== origin && width() >= min) save(pane, width())
          apply(pane, saved[pane])
        }
        delete handle.dataset.resizing
        shield.remove()
        if (handle.hasPointerCapture(pointer)) handle.releasePointerCapture(pointer)
        dragAnchor = undefined
        resizingPane.value = false
        finishDrag = undefined
        if (previouslyFocused instanceof HTMLElement && previouslyFocused !== document.activeElement) {
          void nextTick(() => {
            if (previouslyFocused.isConnected) previouslyFocused.focus({ preventScroll: true })
          })
        }
      }
      finishDrag = () => finish(true)

      window.addEventListener('pointermove', move => {
        if (move.pointerId !== pointer) return
        if (!(move.buttons & 1)) return finish(false)
        x = move.clientX
        if (!frame) frame = requestAnimationFrame(update)
      }, capture)
      window.addEventListener('pointerup', up => {
        if (up.pointerId !== pointer) return
        up.stopPropagation()
        if (x !== origin || Math.abs(up.clientX - origin) > 2) x = up.clientX
        finish(false)
      }, capture)
      window.addEventListener('pointercancel', cancel => {
        if (cancel.pointerId === pointer) finish(false)
      }, capture)
      handle.addEventListener('lostpointercapture', () => finish(false), capture)
      window.addEventListener('blur', () => finish(false), { signal: dragEvents.signal })
      window.addEventListener('dragstart', drag => drag.preventDefault(), capture)
      window.addEventListener('keydown', key => {
        if (key.key !== 'Escape') return
        key.preventDefault()
        key.stopImmediatePropagation()
        finish(true)
      }, capture)
    }, options)
    return () => {
      if (handle.hasAttribute('data-resizing')) finishDrag?.()
      events.abort()
      observer.disconnect()
    }
  }

  const bindings = new WeakMap<HTMLElement, () => void>()
  const vPaneResize = {
    mounted(handle: HTMLElement, { value }: { value: Pane }) {
      const dispose = bind(handle, value)
      if (dispose) bindings.set(handle, dispose)
    },
    beforeUnmount(handle: HTMLElement) { bindings.get(handle)?.() },
  }
  onMounted(() => {
    restore()
    window.addEventListener('cw-ready', restore)
  })
  onBeforeUnmount(() => {
    finishDrag?.()
    window.removeEventListener('cw-ready', restore)
  })
  return vPaneResize
}
