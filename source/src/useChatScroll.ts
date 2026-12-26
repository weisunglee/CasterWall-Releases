import { onBeforeUnmount, onMounted, ref } from 'vue'

export interface ScrollAnchor { id: string; offset: number }

export function useChatScroll() {
  const log = ref<HTMLElement>()
  const rows = ref<HTMLElement>()
  const following = ref(true)
  let latestTop = 0

  function atBottom(element: HTMLElement) {
    return element.scrollHeight - element.scrollTop - element.clientHeight <= 2
  }

  function shouldFollow(element: HTMLElement) {
    return atBottom(element) || (following.value && element.scrollTop >= latestTop - 2)
  }

  function updateFollowing() {
    const element = log.value
    if (!element) return
    following.value = shouldFollow(element)
    if (atBottom(element)) latestTop = element.scrollTop
  }

  function readAnchor(): ScrollAnchor | null {
    const element = log.value
    if (!element || !rows.value || shouldFollow(element)) return null
    const top = element.getBoundingClientRect().top
    for (const row of Array.from(rows.value.children)) {
      const rect = row.getBoundingClientRect()
      const id = (row as HTMLElement).dataset.lineId
      if (id && rect.bottom > top) return { id, offset: rect.top - top }
    }
    return null
  }

  function jumpToLatest() {
    following.value = true
    const element = log.value
    if (!element) return
    element.scrollTop = element.scrollHeight
    latestTop = element.scrollTop
  }

  function restoreAnchor(anchor?: ScrollAnchor | null) {
    const element = log.value
    if (!element) return
    if (!anchor) return jumpToLatest()
    following.value = false
    const row = element.querySelector(`[data-line-id="${CSS.escape(anchor.id)}"]`)
    if (row) element.scrollTop += row.getBoundingClientRect().top - element.getBoundingClientRect().top - anchor.offset
    else element.scrollTop = 0
  }

  let beforeResize: ScrollAnchor | null
  let resizeDrag: object | undefined
  function captureResize(event: Event) {
    const drag = (event as CustomEvent<object | undefined>).detail
    if (!drag || drag !== resizeDrag) beforeResize = readAnchor()
    resizeDrag = drag
  }
  function preserveResize() {
    if (log.value?.clientHeight) restoreAnchor(beforeResize)
  }

  const observer = new ResizeObserver(() => {
    if (following.value && log.value && shouldFollow(log.value)) jumpToLatest()
  })
  onMounted(() => {
    if (log.value) {
      observer.observe(log.value)
      log.value.addEventListener('cw-pane-before-resize', captureResize)
      log.value.addEventListener('cw-pane-after-resize', preserveResize)
    }
    if (rows.value) observer.observe(rows.value)
  })
  onBeforeUnmount(() => {
    observer.disconnect()
    log.value?.removeEventListener('cw-pane-before-resize', captureResize)
    log.value?.removeEventListener('cw-pane-after-resize', preserveResize)
  })

  return { log, rows, following, updateFollowing, readAnchor, restoreAnchor, jumpToLatest }
}
