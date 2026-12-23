import { onBeforeUnmount, ref } from 'vue'

export function useSaved() {
  const saved = ref('')
  let timer: number | undefined
  function reset() {
    clearTimeout(timer)
    saved.value = ''
    window.removeEventListener('cw-save-error', reset)
  }
  function showSaved(key = '') {
    reset()
    if (!key) return
    saved.value = key
    window.addEventListener('cw-save-error', reset)
    timer = window.setTimeout(reset, 1800)
  }
  onBeforeUnmount(reset)
  return { saved, showSaved }
}
