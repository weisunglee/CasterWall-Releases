import { onBeforeUnmount, onMounted, ref } from 'vue'

const enabled = ref<boolean>()
const due = ref(false)

export const starReminderEnabled = enabled
export const showStarReminder = due

export function setStarReminder(next: boolean) {
  window.casterAccount?.(next ? 'starreminderenable' : 'starreminderdisable')
}

export function snoozeStarReminder() {
  window.casterAccount?.('starreminderclose')
}

export function openStarRepository() {
  window.casterAccount?.('starreminderopen')
}

export function useStarReminder(windowKind: 'main' | 'settings') {
  const main = windowKind === 'main'
  let timer: number | undefined
  function schedule() {
    window.clearTimeout(timer)
    const now = Date.now()
    const midnight = new Date(now)
    midnight.setHours(24, 0, 0, 0)
    timer = window.setTimeout(refresh, Math.max(1, midnight.getTime() - now))
  }
  function receive(event: Event) {
    const state = (event as CustomEvent<{enabled: boolean; due: boolean}>).detail
    enabled.value = state.enabled
    due.value = state.due
    if (main) schedule()
  }
  function refresh() {
    if (main) schedule()
    window.casterAccount?.(main ? 'starreminderuse' : 'starreminderread')
  }
  function visible() {
    if (!document.hidden) refresh()
  }
  onMounted(() => {
    window.addEventListener('cw-star-reminder', receive)
    window.addEventListener('cw-ready', refresh)
    if (main) {
      window.addEventListener('focus', refresh)
      document.addEventListener('visibilitychange', visible)
    }
    refresh()
  })
  onBeforeUnmount(() => {
    window.removeEventListener('cw-star-reminder', receive)
    window.removeEventListener('cw-ready', refresh)
    window.removeEventListener('focus', refresh)
    document.removeEventListener('visibilitychange', visible)
    window.clearTimeout(timer)
  })
}
