import { computed, shallowRef } from 'vue'
import { t } from './i18n'
import { playerPreferences, savePlayerPreferences } from './player'
import { deferColor } from './colorSave'
import { applyTheme, defaultChatAppearance, type ColorKey, defaultAppearance, type Theme } from './themes'
import { localName, preferences, savePreferences } from './chatPreferences'

export type Target = 'system' | 'chat'
export interface Font { id:string; name:string; alias?:string; category?:string; languages?:string[]; author?:string }
export const sizes = [['small',t('Small')], ['medium',t('Medium')], ['large',t('Large')]] as const
const defaults = defaultAppearance()
export const appearance = computed(() => playerPreferences.value.appearance ?? defaults)
export const selectedSlot = computed(() => appearance.value.selected == null ? null : appearance.value.slots[appearance.value.selected])
export function editAppearance() {
  playerPreferences.value.appearance ??= defaultAppearance()
  return playerPreferences.value.appearance
}
export function commitTheme(base:Theme, index:number|null, field?:ColorKey) {
  playerPreferences.value.theme = base
  editAppearance().selected = index
  commitColors(field)
}

export function editChatAppearance() {
  const data = editAppearance()
  data.chat ??= defaultChatAppearance()
  return data.chat
}

export function commitColors(field?:ColorKey) {
  applyTheme(playerPreferences.value.theme,appearance.value)
  if (field) {
    deferColor(field,savePlayerPreferences)
    window.casterPendingColor?.('player_preferences',playerPreferences.value)
  } else savePlayerPreferences()
}

export function typography(target:Target) {
  return target === 'chat' ? preferences.value : appearance.value.system
}
export function updateFont(target:Target, change:Partial<typeof defaults.system>) {
  if (target === 'chat') {
    Object.assign(preferences.value,change)
    savePreferences()
  } else {
    Object.assign(editAppearance().system,change)
    savePlayerPreferences()
  }
}
const presets:Font[] = [
  { id:'system', name:t('System default') },
  { id:'sans', name:t('System Traditional Chinese sans serif'), category:'sans', languages:['han','chinese-traditional'] },
  { id:'serif', name:t('Noto Serif TC (offline)'), category:'serif', languages:['han','chinese-traditional','latin'], author:'Google · SIL OFL' }
]
export const fonts = shallowRef<Font[]>(presets)
const byId = computed(() => new Map(fonts.value.map(font => [font.id,font])))
export function findFont(id:string):Font | undefined {
  const name = localName(id)
  return name ? {id,name} : byId.value.get(id === 'huninn' ? 'emfont:jfOpenHuninn' : id)
}
export async function loadCatalog() {
  if (fonts.value !== presets) return
  const response = await fetch('/fonts/catalog.json')
  if (!response.ok) throw Error()
  fonts.value = [...presets,...await response.json()]
}
