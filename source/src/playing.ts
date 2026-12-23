import { shallowReactive } from 'vue'

declare global {
  interface Window { casterPlaying?: (logins: string[], backgroundPlaying: string[], firstPlayingSlot?: number) => void }
}

const active = shallowReactive(new Map<Element, { login: string; at: number; id: number }>())

export function isPlayerPlaying(id: number, login: string) {
  for (const [element, sample] of active) {
    if (sample.id === id && sample.login === login && element.isConnected && performance.now() - sample.at < 5000) return true
  }
  return false
}
let suspended = false

let players: Map<number, {slot:number; login:string; retained:boolean}> | undefined

export function wallPlayback(tiles: {id:number; slot:number; login:string; retained:boolean}[]) {
  players = new Map(tiles.map(tile => [tile.id, tile]))
  const {playing, backgroundPlaying} = snapshot()
  return {playing, backgroundPlaying}
}

function snapshot() {
  const now = performance.now()
  const logins = new Set<string>()
  const background = new Set<string>()
  let firstPlayingSlot: number | undefined
  for (const [element, sample] of active) {
    if (now - sample.at >= 5000 || element.isConnected === false) {
      active.delete(element)
      continue
    }
    const tile = players?.get(sample.id)
    if (players && tile?.login !== sample.login) continue
    if (!tile || tile.slot) {
      logins.add(sample.login)
      if (tile && (firstPlayingSlot === undefined || tile.slot < firstPlayingSlot)) firstPlayingSlot = tile.slot
    } else if (tile.retained) background.add(sample.login)
  }
  for (const login of logins) background.delete(login)
  return { playing: [...logins], backgroundPlaying: [...background], firstPlayingSlot }
}

export function publishPlaying() {
  const { playing, backgroundPlaying, firstPlayingSlot } = snapshot()
  window.casterPlaying?.(playing, backgroundPlaying, firstPlayingSlot)
}

export function playbackState(element: Element, login?: string) {
  if (suspended) return
  const previous = active.get(element)?.login
  if (login) {
    const id = Number(element.closest?.('[data-player-id]')?.getAttribute('data-player-id'))
    active.set(element, { login, at: performance.now(), id })
  } else active.delete(element)
  if (login !== previous) publishPlaying()
}

window.addEventListener('cw-ready', publishPlaying)
window.addEventListener('pagehide', () => {
  suspended = true
  active.clear()
  publishPlaying()
})
window.addEventListener('pageshow', () => {
  suspended = false
  publishPlaying()
})
window.setInterval(() => {
  if (active.size) publishPlaying()
}, 2000)
