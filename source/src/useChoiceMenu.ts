import { nextTick, ref, useId, watch } from 'vue'

export function useChoiceMenu(config: {
  disabled: () => boolean
  selected: () => number
  count: () => number
  choose: (index: number) => void
  preferBelow?: boolean
}) {
  const id = useId()
  const trigger = ref<HTMLButtonElement>()
  const list = ref<HTMLElement>()
  const open = ref(false)
  const active = ref(0)

  function close() {
    open.value = false
  }

  function choose(index: number) {
    close()
    config.choose(index)
  }

  function reveal() {
    const menu = list.value
    const row = menu?.children[active.value] as HTMLElement | undefined
    if (!menu || !row) return
    if (row.offsetTop < menu.scrollTop) menu.scrollTop = row.offsetTop
    else if (row.offsetTop + row.offsetHeight > menu.scrollTop + menu.clientHeight)
      menu.scrollTop = row.offsetTop + row.offsetHeight - menu.clientHeight
  }

  function show() {
    if (config.disabled()) return
    active.value = config.selected()
    trigger.value?.focus({ preventScroll: true })
    open.value = true
  }

  function keydown(event: KeyboardEvent) {
    const key = event.key
    if (key === 'Tab') return close()
    if (!open.value && key !== 'ArrowDown' && key !== 'ArrowUp') return
    if (!['ArrowDown', 'ArrowUp', 'Home', 'End', 'Enter', ' ', 'Escape'].includes(key)) return
    event.preventDefault()
    event.stopPropagation()
    if (!open.value) return show()
    if (key === 'Escape') return close()
    if (key === 'Enter' || key === ' ') return choose(active.value)
    const last = config.count() - 1
    if (key === 'Home' || key === 'End') active.value = key === 'Home' ? 0 : last
    else active.value = Math.max(0, Math.min(last, active.value + (key === 'ArrowDown' ? 1 : -1)))
    void nextTick(reveal)
  }

  function geometry() {
    const rect = trigger.value!.getBoundingClientRect()
    const viewport = window.visualViewport
    return {
      x: rect.left, y: rect.top, right: rect.right, bottom: rect.bottom,
      left: viewport?.offsetLeft ?? 0, top: viewport?.offsetTop ?? 0,
      width: viewport?.width ?? document.documentElement.clientWidth,
      height: viewport?.height ?? document.documentElement.clientHeight,
      dpr: devicePixelRatio,
    }
  }

  watch(open, (visible, _, cleanup) => {
    const menu = list.value
    if (!visible || !menu) return
    const bounds = geometry()
    const { right, y, bottom, left, top, width, height } = bounds
    const above = y - top - 10
    const below = top + height - bottom - 10
    if (Math.max(above, below) < 32 || width < 44 || right <= left || bounds.x >= left + width ||
        bottom <= top || y >= top + height) return close()
    menu.style.maxWidth = (width - 12) + 'px'
    const up = config.preferBelow ? menu.offsetHeight > below && above > below : menu.offsetHeight <= above || above >= below
    menu.style.maxHeight = (up ? above : below) + 'px'
    const box = menu.getBoundingClientRect()
    menu.style.left = Math.max(left + 6, Math.min(right, left + width - 6) - box.width) + 'px'
    menu.style.top = (up ? y - 4 - box.height : bottom + 4) + 'px'
    reveal()
    function checkPosition() {
      const current = geometry()
      if ((Object.keys(current) as (keyof typeof current)[]).some(key => current[key] !== bounds[key])) return close()
      frame = requestAnimationFrame(checkPosition)
    }
    let frame = requestAnimationFrame(checkPosition)
    cleanup(() => cancelAnimationFrame(frame))
  }, { flush: 'post' })

  return { id, trigger, list, open, active, close, show, choose, keydown }
}
