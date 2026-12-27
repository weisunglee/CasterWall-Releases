export const layouts = [1, 2, 3, 4, 6, 8, 9, 12, 16, 25, 36, 49, 64]
export const columns = [1, 2, 2, 2, 3, 4, 3, 4, 4, 5, 6, 7, 8]
const reserved = new Set('directory downloads inventory jobs login search settings signup subscriptions turbo videos'.split(' '))

export function parseChannel(value: string) {
  try {
    const url = new URL(value.trim())
    const login = /^\/([a-z0-9_]{1,25})\/?$/i.exec(url.pathname)?.[1].toLowerCase()
    if (['https://www.twitch.tv', 'https://twitch.tv'].includes(url.origin) &&
      !url.username && !url.password && login && !reserved.has(login)) return login
  } catch {}
  return ''
}

export interface TileAudio { volume: number; muted: boolean; previous: number }
export interface SavedWall {
  largerSlot?: number
  layoutLocked?: boolean
  locks?: number[]
  toolbarCollapsed?: boolean
  sidebarCollapsed?: boolean
  chatHidden?: boolean
  masterVolume?: number
  channelAudio?: Record<string, TileAudio>
  groups?: Group[]
  seconds?: number
  manual?: string[]
  layout: number
  urls: string[]
  audio: TileAudio[]
  masterMuted: boolean
}

function restoreAudio(slot?: TileAudio, preset = false): TileAudio {
  const volume = slot && Number.isFinite(slot.volume) && slot.volume >= 0 && slot.volume <= 1 ? slot.volume : 1
  const previous = slot && Number.isFinite(slot.previous) && slot.previous > 0 && slot.previous <= 1 ? slot.previous : 1
  return { volume, muted: slot?.muted === true || (!preset && volume === 0), previous: volume || previous }
}

function restoreSlots(value?: Partial<SavedWall> | null, preset = false) {
  const layout = layouts.includes(Number(value?.layout)) ? Number(value?.layout) : 4
  const slots = Array.from({length: 64}, (_, i) => {
    const url = Array.isArray(value?.urls) && value.urls[i]
    return typeof url === 'string' ? parseChannel(url) : ''
  })
  const audio = slots.map((_, i) => restoreAudio(value?.audio?.[i], preset))
  const manual = slots.map((login,i) => login ? quality(value?.manual?.[i]) : '')
  return { layout, slots, audio, manual, masterMuted: value?.masterMuted === true }
}

export interface Group {
  audioSlot?: number
  largerSlot?: number
  name: string
  layout: number
  urls: string[]
  audio: TileAudio[]
  manual: string[]
  masterMuted: boolean
}

export function quality(value: unknown) {
  return typeof value === 'string' && new TextEncoder().encode(value).length <= 128 ? value : ''
}

export function channelUrl(login: string) {
  return login ? 'https://www.twitch.tv/' + login : ''
}

export function compactOrder(slots: string[], layout: number, locks = new Set<number>()) {
  const occupied: number[] = []
  const empty: number[] = []
  for (let i = 0; i < layout; i++) {
    if (locks.has(i + 1)) continue
    if (slots[i]) occupied.push(i)
    else empty.push(i)
  }
  const movable = [...occupied, ...empty]
  let next = 0
  const order = Array.from({length:layout}, (_,i) => locks.has(i + 1) ? i : movable[next++])
  if (order.every((source, target) => source === target)) return
  return slotOrder(slots, order)
}

function slotOrder(slots: string[], order: number[]) {
  const destination = slots.map((_, i) => i)
  order.forEach((source, target) => { destination[source] = target })
  return {
    destination,
    reorder<T>(values: T[]) {
      return [...order.map(i => values[i]), ...values.slice(order.length)]
    }
  }
}

export function swapWithFirst(slots: string[], slot: number) {
  return slotOrder(slots, Array.from({length:slot}, (_, i) => i === 0 ? slot - 1 : i === slot - 1 ? 0 : i))
}

function restoreSlotOrder(value?: Partial<SavedWall> | null, preset = false) {
  const wall = restoreSlots(value, preset)
  const locks = new Set(Array.isArray(value?.locks) ? value.locks.filter(slot => Number.isInteger(slot) && wall.slots[slot - 1]) : [])
  const slot = restoreLargerSlot(wall.layout, value?.largerSlot)
  if (!slot || slot === 1) return {...wall, locks, largerSlot:slot, movedLargerSlot:undefined}
  const {destination, reorder} = slotOrder(wall.slots, [slot - 1, ...Array.from({length:slot - 1}, (_, i) => i)])
  return {...wall, slots:reorder(wall.slots), audio:reorder(wall.audio), manual:reorder(wall.manual),
    locks:new Set([...locks].map(slot => destination[slot - 1] + 1)), largerSlot:1, movedLargerSlot:slot}
}

export function playerKeys(slots: string[]) {
  const counts = new Map<string, number>()
  return slots.map(login => {
    const count = counts.get(login) ?? 0
    counts.set(login, count + 1)
    return login + ':' + count
  })
}

const channelLimit = 8192

export function rememberChannels(memory: Map<string, TileAudio>, slots: string[], audio: TileAudio[]) {
  const additions = new Map<string, TileAudio>()
  slots.forEach((login,i) => {
    if (!login || memory.has(login)) return
    const current = additions.get(login)
    const next = audio[i]
    if (!current || (next.muted !== current.muted ? next.muted : next.volume < current.volume)) {
      additions.set(login, {...next})
    }
  })
  for (const [login, state] of additions) {
    if (memory.size >= channelLimit) {
      for (const key of memory.keys()) {
        if (!slots.includes(key)) {
          memory.delete(key)
          break
        }
      }
    }
    memory.set(login, state)
  }
}

export function restore(value?: Partial<SavedWall> | null, preset = false) {
  const groups: Group[] = []
  let legacyLargerSlot = false
  if (Array.isArray(value?.groups)) {
    for (const group of value.groups.slice(0,64)) {
      if (typeof group?.name !== 'string' || !group.name.trim() || !layouts.includes(group.layout)) continue
      const {layout, slots, audio, manual, masterMuted, largerSlot, movedLargerSlot} = restoreSlotOrder(group, true)
      legacyLargerSlot ||= movedLargerSlot !== undefined
      const validSlot = (slot: number) => Number.isInteger(slot) && slot > 0 && slot <= layout
      const movedSlot = (slot: number) => {
        if (movedLargerSlot === undefined) return slot
        if (slot === movedLargerSlot) return 1
        return slot < movedLargerSlot ? slot + 1 : slot
      }
      const slot = group.audioSlot
      const audioSlot = slot !== undefined && validSlot(slot) ? movedSlot(slot) : undefined
      groups.push({largerSlot, audioSlot, name:group.name.trim().slice(0,60),layout,masterMuted,urls:slots.slice(0,layout).map(channelUrl),
        audio:audio.slice(0,layout),manual:manual.slice(0,layout)})
    }
  }
  const seconds = value?.seconds ?? 30
  const volume = value?.masterVolume ?? 100
  const channelAudio = new Map<string, TileAudio>()
  for (const [login,state] of Object.entries(value?.channelAudio ?? {})) {
    if (channelAudio.size >= channelLimit) break
    if (login && parseChannel(channelUrl(login)) === login) channelAudio.set(login, restoreAudio(state, true))
  }
  const wall = restoreSlotOrder(value, preset)
  return {...wall, groups, channelAudio, legacyLargerSlot:legacyLargerSlot || wall.movedLargerSlot !== undefined,
    masterVolume:Number.isInteger(volume) && volume >= 1 && volume <= 100 ? volume : 100,
    toolbarCollapsed:value?.toolbarCollapsed === true,
    layoutLocked:value?.layoutLocked === true,
    sidebarCollapsed:value?.sidebarCollapsed === true,
    chatHidden:value?.chatHidden === true,
    seconds:Number.isInteger(seconds) && seconds >= 5 && seconds <= 3600 ? seconds : 30}
}

export function planGroup(slots: string[], layout: number, start: number, live: string[], layoutLocked = false) {
  const pending = new Set(live.filter(login => login && parseChannel(channelUrl(login)) === login))
  const restored: number[] = []
  let minimum = layout
  for (const [index, login] of (layoutLocked ? slots.slice(0,layout) : slots).entries()) {
    if (pending.delete(login) && index >= layout) {
      restored.push(index)
      minimum = index + 1
    }
  }
  const additions: {index: number; login: string}[] = []
  for (const size of layouts) {
    if (size < minimum) continue
    const free = []
    for (let offset = 0; offset < size; offset++) {
      const index = (start + offset) % size
      if (!slots[index]) free.push(index)
    }
    if (layoutLocked || free.length >= pending.size) {
      for (const login of [...pending].slice(0,free.length)) additions.push({index: free[additions.length], login})
      return {size, additions, restored, missing: pending.size - additions.length}
    }
    if (size === 64) return {size:layout, additions, restored:[], missing:pending.size - free.length}
  }
  throw new RangeError('Invalid wall size')
}

export function adjacentSlot(rects: Map<number, DOMRect>, slots: string[], current: number, direction: string) {
  const origin = rects.get(current)
  if (!origin) return
  const horizontal = direction === 'ArrowLeft' || direction === 'ArrowRight'
  const forward = direction === 'ArrowRight' || direction === 'ArrowDown'
  const start = horizontal ? 'left' : 'top'
  const end = horizontal ? 'right' : 'bottom'
  const crossStart = horizontal ? 'top' : 'left'
  const crossEnd = horizontal ? 'bottom' : 'right'
  let best: {slot:number; aligned:boolean; distance:number} | undefined
  for (const [slot, rect] of rects) {
    if (slot === current || !slots[slot - 1]) continue
    if (forward ? rect[start] < origin[end] : rect[end] > origin[start]) continue
    const aligned = rect[crossStart] < origin[crossEnd] && rect[crossEnd] > origin[crossStart]
    const distance = Math.round(Math.hypot(
      rect.left + rect.width / 2 - origin.left - origin.width / 2,
      rect.top + rect.height / 2 - origin.top - origin.height / 2
    ))
    if (!best || (aligned && !best.aligned) || (aligned === best.aligned &&
        (distance < best.distance || (distance === best.distance && slot < best.slot)))) {
      best = {slot, aligned, distance}
    }
  }
  return best?.slot
}

export function supportsLargerSlot(count: number) {
  return count >= 2 && count <= 36 && layouts.includes(count)
}

export function restoreLargerSlot(count: number, slot: unknown) {
  return supportsLargerSlot(count) && typeof slot === 'number' && Number.isInteger(slot) && slot > 0 && slot <= count ? slot : undefined
}

export function vacantSlot(slots: readonly string[], layout: number, locks: ReadonlySet<number>, occupied = 0, layoutLocked = false) {
  const index = slots.findIndex((login, index) => !login && index + 1 !== occupied && !locks.has(index + 1))
  if (index < 0 || (layoutLocked && index >= layout)) return
  const last = slots.reduce((last, login, index) => login ? index : last, index)
  return {index, layout:index < layout ? layout : layouts.find(size => size > Math.max(last, index))!}
}
