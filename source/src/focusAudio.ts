import { computed, ref } from 'vue'

export type AudioFocusSource = 'user' | 'command'

type Patrol = {patrol: boolean}
type Move = {from:number; to:number}
type Selection = {wall:number; slot:number; muted:boolean} | null

declare global {
  interface Window {
    casterAudioFocus?: (slot: number | null | Move | Patrol | {clip:boolean} | {command:number}) => void
    __cwAudioFocus?: Selection
    __cwPatrolAudioWall?: number
    __cwClipAudioWall?: number
  }
}

const wall = Number(new URLSearchParams(location.search).get('wall') ?? 1)
export const clipAudioWall = ref(window.__cwClipAudioWall)
export const patrolAudioWall = ref(window.__cwPatrolAudioWall)
const current = ref<Selection>(window.__cwAudioFocus ?? null)
window.addEventListener('cw-audio-focus', event => {
  clipAudioWall.value = window.__cwClipAudioWall
  patrolAudioWall.value = window.__cwPatrolAudioWall
  current.value = (event as CustomEvent<Selection>).detail
})

export const audioSelection = computed(() => {
  const selection = current.value
  return selection ? `${selection.wall}:${selection.slot}:${selection.muted}` : ''
})

export const audioSlot = computed(() => current.value?.wall === wall ? current.value.slot : undefined)
export const focusedAudioMuted = computed(() => current.value?.muted ?? false)

export function setAudioFocus(slot: number | null, source: AudioFocusSource = 'user') {
  clipAudioWall.value = undefined
  if (window.casterAudioFocus) window.casterAudioFocus(source === 'command' && slot !== null ? {command:slot} : slot)
  else if (slot) {
    patrolAudioWall.value = undefined
    current.value = {wall, slot, muted:false}
  }
  else if (current.value) current.value.muted = true
}

export function moveAudioFocus(from: number, to: number) {
  if (current.value?.wall !== wall || current.value.slot !== from) return
  current.value = to ? {...current.value,slot:to} : null
  window.casterAudioFocus?.({from,to})
}

export function reportPatrolAudio(active: boolean) {
  if (window.casterAudioFocus) window.casterAudioFocus({patrol:active})
  else if (active || patrolAudioWall.value === wall) patrolAudioWall.value = active ? wall : undefined
}


export function reportClipAudio(active: boolean) {
  if (active) clipAudioWall.value = wall
  else if (clipAudioWall.value === wall) clipAudioWall.value = undefined
  window.casterAudioFocus?.({clip:active})
}
