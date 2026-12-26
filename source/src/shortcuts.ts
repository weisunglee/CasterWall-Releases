import { msg } from './i18n'

export const shortcutLabels = {
  mute: msg('Mute all / Unmute all'),
  zoom: msg('Enlarge slot / Restore layout'),
  chat: msg('Hide / Show chat'),
  toolbar: msg('Hide / Pin layout bar'),
  volumeUp: msg('Volume up'),
  volumeDown: msg('Volume down'),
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
  { label:msg('Stream wall'), actions:['mute','zoom','chat','toolbar','volumeUp','volumeDown'] },
  { label:msg('When a slot is selected · All walls'), actions:['solo','enlarge','follow'] },
  { label:msg('Select a slot'), actions:['left','right','up','down'] },
] as const satisfies ReadonlyArray<{label:string; actions:readonly ShortcutAction[]}>

export interface Chord { code:string; shift:boolean; ctrl?:boolean; alt?:boolean; meta?:boolean }
type ActionBindings = Partial<Record<ShortcutAction, Chord | null>>
export interface Shortcuts { version:1; bindings:ActionBindings & { extended?:Partial<Record<ShortcutAction, Chord>> } }
const defaults: Partial<Record<ShortcutAction, string>> = {mute:'KeyM', zoom:'KeyZ', chat:'KeyC', volumeUp:'Equal', volumeDown:'Minus', ...directions}
const arrows: Record<string, string> = {ArrowLeft:'←', ArrowRight:'→', ArrowUp:'↑', ArrowDown:'↓'}
export const macShortcuts = navigator.platform.includes('Mac')

const systemMac = new Set([
  '⌘ A', '⌘ C', '⌘ X', '⌘ V', '⌘ Z', '⇧ ⌘ Z',
  '⌘ W', '⌥ ⌘ W', '⇧ ⌘ W', '⌘ Q', '⌥ ⌘ Esc', '⌘ H', '⌥ ⌘ H', '⌘ M', '⌥ ⌘ M',
  '⌃ ⌘ F', '⌘ R', '⇧ ⌘ R', '⌥ ⌘ R', '⌘ P', '⌘ 0',
  '⌘ BracketLeft', '⌘ BracketRight', '⌘ ←', '⌘ →', '⌃ ←', '⌃ →', '⌃ ↑', '⌃ ↓',
  '⌥ ⌘ I', '⌥ ⌘ C', '⌥ ⌘ J', '⌘ G', '⇧ ⌘ G', '⌘ E',
  '⌃ Space', '⌃ ⌥ Space', '⌘ Space', '⌥ ⌘ Space', '⌃ ⌘ Space', '⌃ ⌘ Q',
  '⇧ ⌘ 3', '⇧ ⌘ 4', '⇧ ⌘ 5', '⇧ ⌘ 6',
  '⌘ Tab', '⇧ ⌘ Tab', '⌘ Backquote', '⇧ ⌘ Backquote', '⇧ ⌘ Q',
  '⌃ F1', '⌃ F2', '⌃ F3', '⌃ F4', '⌃ F5', '⌃ F6', '⌃ F7', '⌃ F8',
  '⌘ F5', '⌥ ⌘ F5', '⌥ ⌘ D', '⌃ ⌘ D', 'F11', '⌃ F11', '⌃ 1', '⌃ 2', '⌃ 3', '⌃ 4', '⌃ 5', '⌃ 6', '⌃ 7', '⌃ 8', '⌃ 9',
])

const systemWindows = new Set([
  'Ctrl A', 'Ctrl C', 'Ctrl X', 'Ctrl V', 'Ctrl Z', 'Ctrl Y', 'Ctrl Shift Z', 'Ctrl Shift V',
  'Ctrl W', 'Ctrl F4', 'Alt F4', 'Alt Space', 'Alt Tab', 'Alt Shift Tab',
  'F11', 'F5', 'Ctrl F5', 'Shift F5', 'Ctrl R', 'Ctrl Shift R', 'Ctrl P', 'Ctrl Shift P',
  'Ctrl 0',
  'Alt ←', 'Alt →', 'Alt Home', 'Ctrl Shift I', 'Ctrl Shift J', 'Ctrl Shift C', 'F12',
  'F1', 'F3', 'Shift F3', 'Ctrl G', 'Ctrl Shift G', 'F6', 'Shift F6', 'F7', 'F10', 'Shift F10',
  'Ctrl Shift Esc', 'Ctrl Esc',
])

export interface ChordProblem { message:string; action?:string }
export const combinationUnavailable = {message:msg('This key can’t be a shortcut.')}
const systemShortcut = {message:msg('{a} is a system shortcut. Try another.')}
const tooManyKeys = {message:msg('Use up to three keys.')}
const findSettings = msg('Search settings')
const fixedKeys: Record<string, string> = {
  Enter:msg('Confirm selection and enlarge'),
  NumpadEnter:msg('Confirm selection and enlarge'),
  Escape:msg('Clear outline'),
  Tab:msg('Fill command'),
  Home:msg('Jump to first or last item'),
  End:msg('Jump to first or last item'),
  Space:msg('Activate focused control'),
}

function fixedShortcut(action:string): ChordProblem {
  return {message:msg('{a} is already used by {b}.'),action}
}

export function storedBinding(shortcuts:Shortcuts | undefined, action:ShortcutAction) {
  const bindings = shortcuts?.version === 1 ? shortcuts.bindings : undefined
  const saved = bindings?.extended?.[action] ?? bindings?.[action]
  const code = defaults[action]
  return saved === undefined ? (code ? {code,shift:false} : null) : saved
}

export function binding(shortcuts:Shortcuts | undefined, action:ShortcutAction) {
  const chord = storedBinding(shortcuts,action)
  return chord && !chordProblem(action,chord) ? chord : null
}

export function writeBinding(bindings:Shortcuts['bindings'], action:ShortcutAction, chord:Chord | null) {
  const next = {...bindings}
  const extended = {...next.extended}
  delete extended[action]
  if (sameChord(chord,storedBinding(undefined,action))) delete next[action]
  else if (chord && (chord.ctrl || chord.alt || chord.meta || isPlusOrMinus(chord.code) || /^(Digit|F)/.test(chord.code))) {
    next[action] = null
    extended[action] = chord
  } else next[action] = chord
  if (Object.keys(extended).length) next.extended = extended
  else delete next.extended
  return next
}

export function composingKey(event:KeyboardEvent) {
  return event.isComposing || event.keyCode === 229 || ['Dead','Process','AltGraph'].includes(event.key)
}

function isPlusOrMinus(code:string) {
  return code === 'Minus' || code === 'Equal'
}

export function chordFor(event:KeyboardEvent): Chord {
  const code = event.code === 'NumpadAdd' ? 'Equal' : event.code === 'NumpadSubtract' ? 'Minus'
    : Object.hasOwn(arrows,event.key) ? event.key : event.code
  return {
    code,
    shift: event.shiftKey && code !== 'Equal',
    ...(event.ctrlKey && {ctrl:true}),
    ...(event.altKey && {alt:true}),
    ...(event.metaKey && {meta:true}),
  }
}

function reservedChord(chord:Chord) {
  if (isPlusOrMinus(chord.code) && !chord.alt && !!chord.ctrl !== !!chord.meta) return systemShortcut
  const legend = shortcutLegend(chord)
  if ((macShortcuts ? systemMac : systemWindows).has(legend)) return systemShortcut
  if (legend === 'Ctrl F' || (macShortcuts && (legend === '⌘ F' || legend === '⌃ F'))) return fixedShortcut(findSettings)
  if (!modifierLabels(chord).length && Object.hasOwn(fixedKeys,chord.code)) return fixedShortcut(fixedKeys[chord.code])
}

export function eventChordProblem(chord:Chord, event:KeyboardEvent) {
  const key = event.key.toUpperCase()
  if (modifierLabels(chord).length && /^[A-Z]$/.test(key)) {
    return reservedChord({...chord,code:'Key' + key})
  }
}

export function chordProblem(action:ShortcutAction, chord:Chord) {
  if (modifierLabels(chord).length > 2) return tooManyKeys
  const reserved = reservedChord(chord)
  if (reserved) return reserved
  if (!macShortcuts && (chord.meta || (chord.ctrl && chord.alt))) return combinationUnavailable
  if (isPlusOrMinus(chord.code)) return chord.code === 'Equal' && chord.shift ? combinationUnavailable : undefined
  if (Object.hasOwn(arrows,chord.code)) {
    if (modifierLabels(chord).length || !Object.hasOwn(directions,action)) return combinationUnavailable
  } else if (!/^(Key[A-Z]|Digit[0-9]|F(?:[1-9]|1[0-9]|2[0-4]))$/.test(chord.code)) {
    return combinationUnavailable
  }
}

export function sameChord(a:Chord | null, b:Chord | null) {
  return a?.code === b?.code && a?.shift === b?.shift && !!a?.ctrl === !!b?.ctrl &&
    !!a?.alt === !!b?.alt && !!a?.meta === !!b?.meta
}

function modifierLabels(chord:Chord, meta = macShortcuts ? '⌘' : 'Cmd') {
  return [
    chord.ctrl && (macShortcuts ? '⌃' : 'Ctrl'),
    chord.alt && (macShortcuts ? '⌥' : 'Alt'),
    chord.shift && (macShortcuts ? '⇧' : 'Shift'),
    chord.meta && meta,
  ].filter(Boolean)
}

export function heldModifiers(event:KeyboardEvent) {
  return modifierLabels(chordFor(event),macShortcuts ? '⌘' : 'Win').join(' ')
}

function keyName(code:string) {
  if (code === 'Equal') return '+'
  if (code === 'Minus') return '-'
  if (code === 'Escape') return 'Esc'
  return code.replace(/^(Key|Digit)/,'')
}

export function shortcutLegend(chord:Chord) {
  return [...modifierLabels(chord), arrows[chord.code] ?? keyName(chord.code)].join(' ')
}

export function accessibleShortcut(chord:Chord | null) {
  if (chord) return [
    chord.ctrl && 'Control', chord.alt && 'Alt', chord.shift && 'Shift', chord.meta && 'Meta', keyName(chord.code),
  ].filter(Boolean).join('+')
}

export function shortcutTitle(label:string, chord:Chord | null) {
  return chord ? label + ' (' + shortcutLegend(chord) + ')' : label
}

const enter = macShortcuts ? 'Return' : 'Enter'
const fixedWall = [
  [msg('Confirm selection and enlarge'), enter],
  [msg('Clear outline'), 'Esc'],
  [msg('Restore layout / Pin layout bar'), 'Esc'],
  [findSettings, macShortcuts ? '⌘ F' : 'Ctrl F'],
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
