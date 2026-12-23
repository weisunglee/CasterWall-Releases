import { flushColors } from './colorSave'

declare global {
  interface Window {
    casterColorPanel?:(session:number,color:number|null) => void
  }
}

let active:HTMLInputElement | undefined
let session = 0

export function openColorPanel(field:HTMLInputElement) {
  active = field
  window.casterColorPanel?.(++session,parseInt(field.value.slice(1),16))
}

export function closeColorPanel(field?:HTMLInputElement) {
  if (!active || field && field !== active) return
  active = undefined
  window.casterColorPanel?.(session,null)
  flushColors()
}

window.addEventListener('keydown',event => {
  if (event.key === 'Escape') closeColorPanel()
},true)

window.addEventListener('cw-color-panel',event => {
  const detail = (event as CustomEvent).detail
  if (!active || detail?.session !== session) return
  const {color} = detail
  if (color === null) {
    active = undefined
    flushColors()
    return
  }
  if (!active.isConnected || active.matches(':disabled') || !Number.isInteger(color) || color < 0 || color > 0xffffff) return
  const value = '#'+color.toString(16).padStart(6,'0')
  if (value === active.value) return
  active.value = value
  active.dispatchEvent(new Event('input',{bubbles:true}))
})
