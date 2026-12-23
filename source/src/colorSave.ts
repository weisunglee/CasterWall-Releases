import type { ColorKey } from './themes'

declare global {
  interface Window {
    casterPendingColor?:(kind:'chat_preferences'|'player_preferences',value:object) => void
  }
}

type Field = ColorKey | 'message' | 'nickname'
let pending: { field:Field; save:() => void; timer:number } | undefined

export function pendingColor(save:() => void) {
  return pending?.save === save ? pending.field : undefined
}

export function clearColor(save:() => void) {
  if (pending?.save !== save) return
  clearTimeout(pending.timer)
  pending = undefined
}

export function flushColors() {
  if (!pending) return
  const { save } = pending
  clearColor(save)
  save()
}

export function enterColor(field:Field) {
  if (pending && pending.field !== field) flushColors()
}

export function deferColor(field:Field, save:() => void) {
  enterColor(field)
  clearColor(save)
  pending = { field, save, timer:window.setTimeout(flushColors,180) }
}

window.addEventListener('pagehide',flushColors)
window.addEventListener('focus',flushColors)
window.addEventListener('cw-flush-colors',flushColors)
