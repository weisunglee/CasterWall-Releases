import type { ObjectDirective } from 'vue'
import { ensureFont, familyFor } from './chatPreferences'

const queue = new Map<HTMLElement,string>()
let running = 0
let timer = 0

function schedule() {
  clearTimeout(timer)
  timer = window.setTimeout(() => {
    for (const [element,id] of queue) {
      if (running >= 2) break
      queue.delete(element)
      if (!element.isConnected) continue
      running++
      ensureFont(id).then(() => {
        if (element.isConnected) element.style.fontFamily = familyFor(id) ?? ''
      }).catch(() => {}).finally(() => {
        running--
        if (queue.size) schedule()
      })
    }
  }, 160)
}

const observer = new IntersectionObserver(entries => {
  for (const entry of entries) {
    const element = entry.target as HTMLElement
    if (entry.isIntersecting && element.isConnected) queue.set(element, element.dataset.font!)
    else queue.delete(element)
  }
  schedule()
})

export const vFontPreview: ObjectDirective<HTMLElement,string> = {
  mounted(element, { value }) {
    if (value === 'serif') return
    element.dataset.font = value
    observer.observe(element)
  },
  unmounted(element) {
    observer.unobserve(element)
    queue.delete(element)
  }
}
