import { ref } from 'vue'
import { msg } from './i18n'

export const themes = [
  { id: 'gold', label: msg('Gold') },
  { id: 'slate', label: msg('Slate') },
  { id: 'fern', label: msg('Fern') },
  { id: 'paper', label: msg('Paper') },
  { id: 'cloud', label: msg('Cloud') },
  { id: 'mist', label: msg('Mist') },
] as const

export type Theme = typeof themes[number]['id']

export const colorKeys = ['background','surface','sidebar','border','text','muted','accent','tile-focus'] as const
export const chatColorKeys = ['message','nickname','highlight-border','mention-accent'] as const
export type ChatColorKey = typeof chatColorKeys[number]
export type ChatColors = Record<ChatColorKey,string>
export type ColorKey = typeof colorKeys[number] | ChatColorKey
export type Colors = Record<typeof colorKeys[number],string>
export interface Slot { base: Theme; name: string; colors: Colors }
export interface Typography { font:string; size:'small'|'medium'|'large'; bold:boolean; italic:boolean }
export interface ChatSlot { name:string; colors:ChatColors }
export interface ChatAppearance { selected:number|null; slots:(ChatSlot|null)[] }
export const defaultChatAppearance = ():ChatAppearance => ({selected:null,slots:[null,null,null]})
export interface Appearance { chat?:ChatAppearance; selected:number|null; slots:(Slot|null)[]; system:Typography }
export function defaultAppearance():Appearance {
  return { chat:defaultChatAppearance(), selected:null, slots:[null,null,null], system:{font:'system',size:'medium',bold:false,italic:false} }
}
declare global {
  interface Window { initialAppearance?:Appearance; applyPalette:(colors?:Colors,chat?:ChatColors) => void }
}
export const paletteRevision = ref(0)
export function presetColors(theme:Theme):Colors {
  const el = document.createElement('span')
  el.dataset.themePreview = theme
  document.body.append(el)
  const style = getComputedStyle(el)
  const colors = Object.fromEntries(colorKeys.map(key => [key,readHex(style,key)])) as Colors
  el.remove()
  return colors
}

function validTheme(value: unknown): value is Theme {
  return themes.some(theme => theme.id === value)
}

const root = document.documentElement
const initial = root.dataset.theme
export const activeTheme = ref<Theme>(validTheme(initial) ? initial : 'gold')
let chatBackgrounds: string[] = []

export function applyTheme(value: unknown, appearance?:Appearance) {
  activeTheme.value = validTheme(value) ? value : activeTheme.value
  root.dataset.theme = activeTheme.value
  const slot = appearance?.selected == null ? null : appearance.slots[appearance.selected]
  window.applyPalette(slot?.base === activeTheme.value ? slot.colors : undefined, selectedChatSlot(appearance)?.colors)
  chatBackgrounds = []
  paletteRevision.value++
}

export function chatThemeBackgrounds() {
  if (!chatBackgrounds.length) {
    const style = getComputedStyle(root)
    chatBackgrounds = ['--background', '--sidebar', '--surface', '--highlight-surface', '--mention-surface']
      .map(token => (style.getPropertyValue(token.replace(/^--(?=highlight|mention)/,'--chat-')) || style.getPropertyValue(token)).trim())
  }
  return chatBackgrounds
}

export function selectedChatSlot(appearance?:Appearance) {
  const chat = appearance?.chat
  return chat?.selected == null ? null : chat.slots[chat.selected]
}

function readHex(style:CSSStyleDeclaration, key:string) {
  return style.getPropertyValue('--'+key).trim().replace(/^#([0-9a-f])([0-9a-f])([0-9a-f])$/i,'#$1$1$2$2$3$3')
}

export function defaultChatColors():ChatColors {
  const style = getComputedStyle(root)
  const token = (name:string) => readHex(style,name)
  return {
    message:token('text'),
    nickname:activeTheme.value === 'gold' && !root.dataset.custom ? '#e9bf65' : token('accent'),
    'highlight-border':token('default-highlight-border') || token('highlight-border'),
    'mention-accent':token('default-mention-accent') || token('tile-focus')
  }
}
