import { onBeforeUnmount, onMounted, ref } from 'vue'

declare global {
  interface Window {
    __cwOpacity?: (percent: number | null, sequence: number) => void
  }
}

let sequence = 0

export function useWindowOpacity() {
  const available = ref(false)
  const ready = ref(false)
  const failed = ref(false)
  const percent = ref(0)
  let requested = 0
  let timeout: number | undefined
  let confirmed = 0

  function request(value: number | null) {
    if (!window.__cwOpacity) return
    if (value !== null) percent.value = value
    failed.value = false
    clearTimeout(timeout)
    timeout = window.setTimeout(() => {
      percent.value = confirmed
      failed.value = true
    }, 3000)
    try {
      requested = ++sequence
      window.__cwOpacity(value, requested)
    } catch {
      clearTimeout(timeout)
      percent.value = confirmed
      failed.value = true
    }
  }

  function receive(event: Event) {
    const data = (event as CustomEvent).detail
    if (data?.sequence !== requested || !Number.isInteger(data.percent) || data.percent < 0 || data.percent > 80) return
    clearTimeout(timeout)
    confirmed = percent.value = data.percent
    failed.value = !!data.error
    ready.value = true
  }

  function connect() {
    if (available.value || !window.__cwOpacity) return
    available.value = true
    request(null)
  }

  onMounted(() => {
    window.addEventListener('cw-ready', connect)
    window.addEventListener('cw-opacity', receive)
    connect()
  })
  onBeforeUnmount(() => {
    window.removeEventListener('cw-ready', connect)
    window.removeEventListener('cw-opacity', receive)
    clearTimeout(timeout)
  })

  return { available, ready, failed, percent, request }
}
