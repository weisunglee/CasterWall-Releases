import { computed, nextTick, onBeforeUnmount, ref, watch } from 'vue'

export function useTabOrder(tabs: () => string[], commit: (order: string[]) => void) {
  const dragging = ref('')
  const destination = ref(-1)
  const order = computed(() => {
    const from = tabs().indexOf(dragging.value)
    if (from < 0 || destination.value < 0 || destination.value === from) return tabs()
    const preview = tabs().slice()
    preview.splice(from, 1)
    preview.splice(destination.value, 0, dragging.value)
    return preview
  })
  let cancel: (() => void) | undefined
  let suppressClick = false

  function start(event: PointerEvent, login: string) {
    if (!event.isPrimary || event.button !== 0 || cancel || tabs().length < 2) return
    const button = (event.currentTarget as HTMLElement).parentElement!
    const origin = button.getBoundingClientRect()
    const group = button.parentElement!
    const vertical = group.classList.contains('chat-grid')
    const initial = [group.scrollLeft, group.scrollTop] as const
    const { pointerId, clientX, clientY } = event
    let frame = 0
    let x = clientX
    let y = clientY

    function preview() {
      const rect = group.getBoundingClientRect()
      if (x < rect.left || x >= rect.right || y < rect.top || y >= rect.bottom) {
        destination.value = -1
        return 0
      }
      const localX = x - rect.left - group.clientLeft
      const localY = y - rect.top - group.clientTop
      let nearest = -1
      let distance = Infinity
      Array.from(group.children).forEach((child, index) => {
        const tab = child as HTMLElement
        const dx = localX + group.scrollLeft - tab.offsetLeft - tab.offsetWidth / 2
        const dy = localY + group.scrollTop - tab.offsetTop - tab.offsetHeight / 2
        const squared = dx * dx + dy * dy
        if (squared < distance) {
          distance = squared
          nearest = index
        }
      })
      destination.value = nearest
      const position = vertical ? localY : localX
      const size = vertical ? group.clientHeight : group.clientWidth
      return position < 20 ? -5 : position > size - 20 ? 5 : 0
    }

    function update() {
      const step = preview()
      nextTick(() => {
        if (cancel !== stop) return
        const rect = group.getBoundingClientRect()
        const dx = origin.left + x - clientX - rect.left - group.clientLeft - button.offsetLeft + group.scrollLeft
        const dy = origin.top + y - clientY - rect.top - group.clientTop - button.offsetTop + group.scrollTop
        button.style.translate = `${dx}px ${dy}px`
      })
      if (!step) return
      const axis = vertical ? 'scrollTop' : 'scrollLeft'
      const before = group[axis]
      group[axis] += step
      if (before !== group[axis]) frame = requestAnimationFrame(update)
    }

    function move(e: PointerEvent) {
      if (e.pointerId !== pointerId) return
      x = e.clientX
      y = e.clientY
      if (!dragging.value) {
        if (Math.hypot(x - clientX, y - clientY) < 5) return
        group.setPointerCapture(pointerId)
        dragging.value = login
        suppressClick = true
      }
      cancelAnimationFrame(frame)
      update()
    }

    function finish(e: PointerEvent) {
      if (e.pointerId !== pointerId) return
      x = e.clientX
      y = e.clientY
      if (dragging.value) preview()
      const result = order.value
      const valid = destination.value >= 0
      if (valid) {
        const slot = group.children[destination.value] as HTMLElement
        const left = slot.offsetLeft
        const top = slot.offsetTop
        group.scrollLeft = Math.max(left + slot.offsetWidth + 3 - group.clientWidth, Math.min(group.scrollLeft, left - 3))
        group.scrollTop = Math.max(top + slot.offsetHeight + 3 - group.clientHeight, Math.min(group.scrollTop, top - 3))
      }
      stop(valid)
      if (valid && result !== tabs()) commit(result)
    }

    function escape(e: KeyboardEvent) {
      if (e.key !== 'Escape') return
      e.stopPropagation()
      suppressClick = true
      stop()
    }

    function blur() { stop() }

    function abort(e: PointerEvent) {
      if (e.pointerId === pointerId && (e.type === 'pointercancel' || e.target === group)) stop()
    }

    function stop(keepScroll = false) {
      cancelAnimationFrame(frame)
      window.removeEventListener('pointermove', move)
      window.removeEventListener('pointerup', finish)
      window.removeEventListener('pointercancel', abort)
      window.removeEventListener('keydown', escape, true)
      window.removeEventListener('blur', blur)
      group.removeEventListener('lostpointercapture', abort)
      if (group.hasPointerCapture(pointerId)) group.releasePointerCapture(pointerId)
      if (dragging.value && !keepScroll) group.scrollTo(...initial)
      button.style.translate = ''
      dragging.value = ''
      destination.value = -1
      cancel = undefined
    }

    cancel = stop
    window.addEventListener('pointermove', move)
    window.addEventListener('pointerup', finish)
    window.addEventListener('pointercancel', abort)
    window.addEventListener('keydown', escape, true)
    window.addEventListener('blur', blur)
    group.addEventListener('lostpointercapture', abort)
  }

  function guardClick(event: MouseEvent) {
    if (suppressClick && event.detail) event.stopPropagation()
  }

  watch(() => tabs().slice(), () => cancel?.())
  onBeforeUnmount(() => cancel?.())
  return { order, dragging, start, guardClick, resetClick: () => { suppressClick = false } }
}
