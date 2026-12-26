import { msg } from './i18n'

export const shortcutLabels = {
  mute: msg('Mute all / Unmute all'),
  zoom: msg('Enlarge slot / Restore layout'),
  chat: msg('Hide / Show chat'),
  toolbar: msg('Hide / Pin layout bar'),
  solo: msg('Play audio from this slot only'),
  enlarge: msg('Enlarge selected slot'),
  follow: msg('Switch chat to its channel'),
  left: msg('Select left'),
  right: msg('Select right'),
  up: msg('Select up'),
  down: msg('Select down'),
}

export type ShortcutAction = keyof typeof shortcutLabels
export const directions = {left:'ArrowLeft', right:'ArrowRight', up:'ArrowUp', down:'ArrowDown'} as const
export const shortcutGroups = [
  { label:msg('Stream wall'), actions:['mute','zoom','chat','toolbar'] },
  { label:msg('When a slot is selected · All walls'), actions:['solo','enlarge','follow'] },
  { label:msg('Select a slot'), actions:['left','right','up','down'] },
] as const satisfies ReadonlyArray<{label:string; actions:readonly ShortcutAction[]}>

export interface Chord { code:string; shift:boolean }
export interface Shortcuts { version:1; bindings:Partial<Record<ShortcutAction, Chord | null>> }
const defaults: Partial<Record<ShortcutAction, string>> = {mute:'KeyM', zoom:'KeyZ', chat:'KeyC', ...directions}
const arrows: Record<string, string> = {ArrowLeft:'←', ArrowRight:'→', ArrowUp:'↑', ArrowDown:'↓'}
export const macShortcuts = navigator.platform.includes('Mac')

export function binding(shortcuts:Shortcuts | undefined, action:ShortcutAction) {
  const saved = shortcuts?.version === 1 ? shortcuts.bindings?.[action] : undefined
  const code = defaults[action]
  return saved === undefined ? (code ? {code,shift:false} : null) : saved
}

export function composingKey(event:KeyboardEvent) {
  return event.isComposing || event.keyCode === 229 || ['Dead','Process','AltGraph'].includes(event.key)
}

export function chordFor(event:KeyboardEvent): Chord | undefined {
  if (composingKey(event) || event.ctrlKey || event.altKey || event.metaKey || event.getModifierState('AltGraph')) return
  if (!event.shiftKey && Object.hasOwn(arrows,event.key)) return {code:event.key,shift:false}
  if (/^Key[A-Z]$/.test(event.code)) {
    return {code:event.code,shift:event.shiftKey}
  }
}

export function allowedChord(action:ShortcutAction, chord:Chord) {
  return !Object.hasOwn(arrows,chord.code) || Object.hasOwn(directions,action)
}

export function sameChord(a:Chord | null, b:Chord | null) {
  return a?.code === b?.code && a?.shift === b?.shift
}

export function shortcutLegend(chord:Chord) {
  return (chord.shift ? (macShortcuts ? '⇧ ' : 'Shift ') : '') + (arrows[chord.code] ?? chord.code.slice(3))
}

export function accessibleShortcut(chord:Chord | null) {
  if (chord) return (chord.shift ? 'Shift+' : '') + (arrows[chord.code] ? chord.code : chord.code.slice(3))
}

export function shortcutTitle(label:string, chord:Chord | null) {
  return chord ? label + ' (' + shortcutLegend(chord) + ')' : label
}

const enter = macShortcuts ? 'Return' : 'Enter'
const fixedWall = [
  [msg('Confirm selection and enlarge'), enter],
  [msg('Clear outline'), 'Esc'],
  [msg('Restore layout / Pin layout bar'), 'Esc'],
  [msg('Search settings'), macShortcuts ? '⌘ F' : 'Ctrl F'],
]
const fixedChat = [
  [msg('Send message'), enter],
  [msg('Recall recent messages'), '↑ ↓'],
  [msg('Fill command'), 'Tab'],
  [msg('Choose mention'), '↑ ↓'],
  [msg('Fill mention'), 'Tab'],
  [msg('Cycle pinned messages'), '← →'],
  [msg('Close current docked chat tab'), 'Esc'],
  [msg('Close whispers'), 'Esc'],
]
const fixedMenus = [
  [msg('Move through menu items'), '↑ ↓'],
  [msg('Jump to first or last item'), 'Home / End'],
  [msg('Activate focused control'), enter + ' / Space'],
  [msg('Close menu'), 'Esc'],
]
export const fixedShortcutGroups = [[msg('Fixed shortcuts'),fixedWall],[msg('Chat and whispers'),fixedChat],[msg('Menus and lists'),fixedMenus]] as const
