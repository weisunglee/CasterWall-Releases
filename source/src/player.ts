import { clearColor, pendingColor } from './colorSave'
import { ref } from 'vue'
import { activeTheme, applyTheme, type Appearance, type Theme } from './themes'

export interface PlaybackFailure {
  slot: number
  reason: string
  errorType: string
  fatal: boolean
  httpClass: number
  retry: number
  quality: 'auto' | 'manual' | 'focused' | 'native' | 'unavailable'
}
declare global { interface Window { casterPlaybackFailure?: (failure: PlaybackFailure) => void } }

export interface PlayerPreferences { volume_follow: 'tile' | 'channel'; audio_follows_selection: boolean; enlarge_selected_slot: boolean; native: boolean; debug: boolean; raid: 'auto' | 'ask' | 'off'; live_alert: boolean; live_sound: boolean; theme: Theme; appearance?:Appearance }
declare global { interface Window { casterPlayer?: { base: string; preferences: PlayerPreferences; save: (preferences: PlayerPreferences) => void } } }

export const playerAvailable = ref(false)
export const playerPreferences = ref({ volume_follow: 'tile', audio_follows_selection: false, enlarge_selected_slot: false, native: false, debug: false, raid: 'auto', live_alert: true, live_sound: true, theme: activeTheme.value, appearance:window.initialAppearance } as PlayerPreferences)

function hydrate() {
  const player = window.casterPlayer
  if (!player || playerAvailable.value) return
  playerPreferences.value = { ...playerPreferences.value, ...player.preferences }
  applyTheme(playerPreferences.value.theme, playerPreferences.value.appearance)
  playerAvailable.value = true
}
hydrate()
window.addEventListener('cw-ready', hydrate)

export function savePlayerPreferences() {
  clearColor(savePlayerPreferences)
  window.casterPlayer?.save({ ...playerPreferences.value })
}

export function playbackPath(login: string) {
  const base = window.casterPlayer?.base ?? '/play/'
  if (base === '/play/') return `${base}${login}/`
  const player = crypto.randomUUID().replaceAll('-', '')
  return `${base}${login}/${player}/`
}

window.addEventListener('cw-player-preferences', event => {
  const preferences = (event as CustomEvent<PlayerPreferences>).detail
  const local = playerPreferences.value
  if (pendingColor(savePlayerPreferences) && local.appearance) {
    const { selected, slots, chat } = local.appearance
    playerPreferences.value = { ...preferences, theme:local.theme, appearance:{system:preferences.appearance?.system ?? local.appearance.system,selected,slots,chat} }
    window.casterPendingColor?.('player_preferences',playerPreferences.value)
    return
  }
  applyTheme(preferences.theme, preferences.appearance)
  playerPreferences.value = { ...preferences, theme: activeTheme.value }
})

export const masterVolume = ref(100)
export const masterMuted = ref(false)
export const switchingWall = ref(false)
