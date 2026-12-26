import { computed, ref, type InjectionKey, type Ref } from 'vue'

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
export const zoomRequest = ref<{ slot: number; toggle?:boolean }>()
export const slotBadges = ref(false)
export const slotBase = ref(0)
globalThis.window?.addEventListener('cw-slot-base', event => {
  const base = (event as CustomEvent<unknown>).detail
  if (typeof base === 'number' && Number.isInteger(base) && base >= 0) slotBase.value = base
})
export const streams = ref(0)

interface Variant { width: number; height: number }
interface Picture {
  levels: Variant[]
  width: number
  height: number
  density: number
  previous?: number
  larger?: boolean
}

const wallPixels = 8_294_400
export const largerQualitySlot: InjectionKey<Readonly<Ref<number | undefined>>> = Symbol()

function qualityBudget(count: number) {
  return count > 4 ? wallPixels / count : Infinity
}

function orderedLevels(levels: Variant[]) {
  return levels.map(({ width, height }, index) => ({ width, height, index, pixels: width * height }))
    .filter(v => v.width > 0 && v.height > 0)
    .sort((a, b) => a.pixels - b.pixels)
}

function fittedSize(source: Variant, width: number, height: number, density: number) {
  const scale = Math.min(width / source.width, height / source.height) * density
  return { width: source.width * scale, height: source.height * scale }
}

function fittingLevel(levels: ReturnType<typeof orderedLevels>, target: Variant, previous = -1) {
  const choice = levels.find(v => v.width >= target.width - 0.5 && v.height >= target.height - 0.5) ?? levels.at(-1)
  if (!choice) return
  const next = levels.find(v => v.pixels > choice.pixels)
  if (next?.index === previous &&
      (target.width > choice.width * 0.95 || target.height > choice.height * 0.95)) return next
  return choice
}

export function pictureBudgets(pictures: (Picture | undefined)[]) {
  const equal = qualityBudget(pictures.length)
  if (!Number.isFinite(equal)) return pictures.map(() => equal)
  const fallback = pictures.find(picture => picture?.levels.length)?.levels ?? []
  let larger = -1
  let upgrade: ReturnType<typeof orderedLevels> = []
  const budgets = pictures.map((picture, index) => {
    if (!picture) return Math.floor(equal)
    const levels = orderedLevels(picture.levels.length ? picture.levels : fallback)
    const source = levels.at(-1)
    if (!source || picture.width <= 0 || picture.height <= 0) return 0
    const target = fittedSize(source, picture.width, picture.height, picture.density)
    const current = fittingLevel(levels.filter(v => v.pixels <= equal), target, picture.previous)
    const reserve = current?.pixels ?? (picture.levels.length ? Math.floor(equal) : 0)
    if (picture.larger && picture.levels.length) {
      larger = index
      const desired = fittingLevel(levels, target, picture.previous)!
      upgrade = levels.filter(v => v.pixels > reserve && v.pixels <= desired.pixels)
    }
    return reserve
  })
  if (larger < 0) return pictures.map(() => Math.floor(equal))
  const remaining = wallPixels - budgets.reduce((sum, reserve) => sum + reserve, 0)
  const reserve = budgets[larger]
  const previous = pictures[larger]?.previous
  const previousPixels = upgrade.find(v => v.index === previous)?.pixels ?? reserve
  const limit = reserve + remaining
  const choice = upgrade.reverse().find(v =>
    v.pixels <= limit && (v.pixels <= previousPixels || v.pixels + (v.pixels - reserve) * 0.01 <= limit))
  budgets[larger] = choice?.pixels ?? reserve
  return budgets
}

type ReadPicture = () => Picture | undefined
const qualityPictures = new Set<ReadPicture>()
export const qualityGeometry = ref(0)
globalThis.window?.addEventListener('resize', () => qualityGeometry.value++)

export function registerQualityPicture(read: ReadPicture) {
  qualityPictures.add(read)
  qualityGeometry.value++
  return () => {
    qualityPictures.delete(read)
    qualityGeometry.value++
  }
}

let density = globalThis.window?.devicePixelRatio
export function checkQualityDensity(next: number) {
  if (next === density) return
  density = next
  qualityGeometry.value++
}

export const qualityBudgets = computed(() => {
  void qualityGeometry.value
  const readers = [...qualityPictures]
  const pictures = readers.map(read => read())
  if (!pictures.some(picture => picture?.larger && picture.width > 0 && picture.height > 0)) return
  const budgets = pictureBudgets(pictures)
  return new Map(readers.map((read, index) => [read, budgets[index]]))
})

export function qualityCap(levels: Variant[], width: number, height: number, density: number,
  count: number, stressed: boolean, previous = -1, budget = qualityBudget(count)) {
  if (width <= 0 || height <= 0 || stressed) return 0
  const variants = orderedLevels(levels)
  const source = variants.at(-1)
  if (!source) return 0
  const target = fittedSize(source, width, height, density)
  const available = variants.filter(v => v.pixels <= budget)
  return (fittingLevel(available, target, previous) ?? variants[0]).index
}
