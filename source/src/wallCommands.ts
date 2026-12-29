import { onBeforeUnmount, onMounted, type ComputedRef, type Ref } from 'vue'
import { slotBadges, zoomed, zoomRequest } from './playback'
import { layouts, parseChannel, vacantSlot } from './wall'

export interface WallApi {
  mark: (plugin?:string, position?:number) => void
  ready: Ref<boolean>
  running: ComputedRef<boolean>
  layout: Ref<number>
  clipSlot: ComputedRef<number>
  occupiedSlots: ComputedRef<string[]>
  layoutLocked: Ref<boolean>
  layoutRefusal: (login: string, user?: boolean) => void
  slots: Ref<string[]>
  locks: Ref<Set<number>>
  positions: Ref<number[]>
  setTileVolume: (index: number, volume: number) => void
  focusedId: ComputedRef<number | undefined>
  resize: (size: number) => void
  select: (slot: number) => void
  choose: (login: string) => void
  prepareGrow: (login: string, plugin: string, ticket: string) => void
  approveGrow: (ticket: string, plugin: string | null, expires: number | null) => void
  commitGrow: (ticket: string, committed: boolean) => void
  refuseEdit: () => boolean
  prepareSwap: (ticket:number, index:number, expected:string) => void
  cancelSwap: (ticket:number) => void
  replaceSwap: (ticket:number, index: number, login: string, revision: number, focus: boolean) => void
  swap: (from: number, to: number) => void
  makeLarger: (slot: number) => void
  restoreLarger: () => void
  focusForZoom: (slot: number) => void
  focusAdded: (slot: number) => void
  set: (index: number, login: string) => void
}

type WallCommand = { kind: 'layoutrefused'; login: string; user?: boolean } | { kind: 'badges' } | { kind: 'add'; vacant?:boolean; plugin?:string; login: string; slot: number | null } | { kind: 'preparegrow'; login:string; plugin:string; ticket:string } | { kind: 'growresult'; plugin:string | null; ticket:string; expires:number | null } | { kind: 'growcommitted'; ticket:string; committed:boolean } | { kind: 'remove'; slot: number; expected?:string } | { kind: 'layout'; number: number } | { kind: 'volume'; slot: number; percent: number } | { kind: 'zoom'; slot: number; fill?: boolean } | { kind: 'focus' | 'larger'; slot: number } | { kind: 'unzoom' } | { kind: 'restore' } | { kind:'prepareswap'; ticket:number; slot:number; expected:string } | { kind:'cancelswap'; ticket:number } | { kind: 'replaceswap'; ticket:number; slot:number; login:string; expected:string; revision:number; focus:boolean } | { kind: 'swap'; from: number; to: number }

export function useWallCommands(wall: WallApi) {
  let badgeTimer = 0
  const handle = (event: Event) => {
    const command = (event as CustomEvent<WallCommand>).detail
    if (command.kind === 'badges') {
      slotBadges.value = true
      clearTimeout(badgeTimer)
      badgeTimer = window.setTimeout(() => { slotBadges.value = false }, 3000)
      return
    }
    if (command.kind === 'layoutrefused') return wall.layoutRefusal(command.login, command.user)
    if (command.kind === 'preparegrow') return wall.prepareGrow(command.login, command.plugin, command.ticket)
    if (command.kind === 'growcommitted') return wall.commitGrow(command.ticket, command.committed)
    if (command.kind === 'growresult') return wall.approveGrow(command.ticket, command.plugin, command.expires)
    if (command.kind === 'prepareswap') return wall.prepareSwap(command.ticket, command.slot - 1, command.expected)
    if (command.kind === 'cancelswap') return wall.cancelSwap(command.ticket)
    if (command.kind === 'replaceswap') {
      return wall.replaceSwap(command.ticket, command.slot - 1, command.login, command.revision, command.focus)
    }
    if (!wall.ready.value || wall.refuseEdit()) return
    wall.mark()
    if (command.kind === 'layout') {
      if (layouts[command.number - 1]) wall.resize(layouts[command.number - 1])
      return
    }
    if (command.kind === 'unzoom' || command.kind === 'restore') {
      zoomRequest.value = undefined
      zoomed.value = undefined
      if (command.kind === 'restore') {
        if (document.fullscreenElement) void document.exitFullscreen().catch(() => {})
        if (!wall.running.value) wall.restoreLarger()
      }
      return
    }
    if (wall.running.value) return
    if (command.kind === 'focus') return wall.select(command.slot)
    if (command.kind === 'add' && command.slot === null) return wall.choose(command.login)
    if (command.kind === 'swap') {
      if ([command.from, command.to].some(slot=>wall.occupiedSlots.value[slot-1] === '/frame')) return
      if (wall.locks.value.has(command.from) || wall.locks.value.has(command.to)) return
      const [from, to] = wall.slots.value[command.from - 1] ? [command.from - 1, command.to - 1] : [command.to - 1, command.from - 1]
      if (from !== to && [from,to].every(i => Number.isInteger(i) && i >= 0 && i < wall.layout.value) && wall.slots.value[from]) {
        zoomed.value = undefined
        wall.swap(from, to)
      }
      return
    }
    const index = command.slot! - 1
    if (!Number.isInteger(index) || index < 0 || index >= wall.layout.value) return
    if (command.kind === 'larger') return wall.makeLarger(command.slot)
    if (command.kind === 'zoom') {
      if (command.fill && !wall.slots.value[index]) return
      if (wall.focusedId.value !== wall.positions.value.indexOf(command.slot)) {
        wall.focusForZoom(command.slot)
        if (!command.fill) return
      }
      zoomRequest.value = { slot: command.slot }
      return
    }
    if (command.kind !== 'volume' && wall.locks.value.has(command.slot!)) return
    if (wall.occupiedSlots.value[index] === '/frame' && !(command.kind === 'add' && command.vacant)) return
    if (command.kind === 'remove') {
      if (!command.expected || command.expected === wall.slots.value[index]) wall.set(index, '')
      return
    }
    if (command.kind === 'add') {
      if (!command.login || parseChannel('https://www.twitch.tv/' + command.login) !== command.login) return
      let placement = index
      if (command.vacant) {
        if (wall.slots.value[index] || wall.slots.value.includes(command.login)) return
        if (wall.occupiedSlots.value[index] === '/frame' || (wall.layoutLocked.value && wall.clipSlot.value === index + 1)) {
          const vacancy = vacantSlot(wall.occupiedSlots.value, wall.layout.value, wall.locks.value, wall.clipSlot.value, true)
          if (!vacancy) return wall.layoutRefusal(command.login)
          placement = vacancy.index
        }
        wall.mark(command.plugin, placement + 1)
      }
      wall.set(placement, command.login)
      wall.focusAdded(placement + 1)
      return
    }
    if (command.kind !== 'volume' || !Number.isFinite(command.percent) || command.percent < 0 || command.percent > 100) return
    wall.setTileVolume(index, command.percent / 100)
  }
  onMounted(() => window.addEventListener('cw-wall-command', handle))
  onBeforeUnmount(() => {
    window.removeEventListener('cw-wall-command', handle)
    clearTimeout(badgeTimer)
  })
}
