import { ref } from 'vue'

const pending = new Set<() => void>()
let starting = 0

function drain() {
  while (starting < 12 && pending.size) {
    const run = pending.values().next().value!
    pending.delete(run)
    starting++
    run()
  }
}

export function enqueue(start: () => void) {
  let released = false
  pending.add(start)
  queueMicrotask(drain)
  return () => {
    if (released) return
    released = true
    if (!pending.delete(start)) starting--
    queueMicrotask(drain)
  }
}

export const zoomed = ref<HTMLElement>()
export const zoomRequest = ref<{ slot: number }>()
export const slotBadges = ref(false)
export const slotBase = ref(0)
globalThis.window?.addEventListener('cw-slot-base', event => {
  const base = (event as CustomEvent<unknown>).detail
  if (typeof base === 'number' && Number.isInteger(base) && base >= 0) slotBase.value = base
})
export const streams = ref(0)

interface Variant { width: number; height: number }

export function qualityCap(levels: Variant[], width: number, height: number, density: number,
  count: number, stressed: boolean, previous = -1) {
  if (width <= 0 || height <= 0 || stressed) return 0
  const variants = levels.map(({ width, height }, index) => ({ width, height, index, pixels: width * height }))
    .filter(v => v.width > 0 && v.height > 0)
    .sort((a, b) => a.pixels - b.pixels)
  const source = variants.at(-1)
  if (!source) return 0
  const scale = Math.min(width / source.width, height / source.height) * density
  const targetWidth = source.width * scale
  const targetHeight = source.height * scale
  const budget = count > 4 ? 8_294_400 / count : Infinity
  const available = variants.filter(v => v.pixels <= budget)
  const choice = available.find(v => v.width >= targetWidth - 0.5 && v.height >= targetHeight - 0.5)
    ?? available.at(-1) ?? variants[0]
  const next = available.find(v => v.pixels > choice.pixels)
  if (next?.index === previous &&
      (targetWidth > choice.width * 0.95 || targetHeight > choice.height * 0.95)) return previous
  return choice.index
}
