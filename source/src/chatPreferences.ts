import { playerPreferences } from './player'
import { paletteRevision, selectedChatSlot } from './themes'
import { chatPreferenceColor } from './chatColor'
import samples from './fontSamples.json'
import { t } from './i18n'
import { computed, ref, watch, type Ref } from 'vue'
import type { Typography } from './themes'

export interface Preferences { emote_position?: [number, number]; timestamps: boolean; auto_open_chat: boolean; twitch: boolean; nickname: string; message: string; font: string; favorites: string[]; bold: boolean; italic: boolean; size: 'small' | 'medium' | 'large' }

let huninn: Promise<FontFace> | undefined
function loadHuninn() {
  return huninn ??= new FontFace('jf Open Huninn', 'url(/fonts/jf-openhuninn.ttf)').load().then(face => {
    (document.fonts as FontFaceSet & Set<FontFace>).add(face)
    return face
  }).catch(error => {
    huninn = undefined
    throw error
  })
}

let systemFamily = 'system'
const fontLoads = new Map<string, { link: HTMLLinkElement; loaded: Promise<void>; pending:boolean }>()
function trimStyles() {
  for (const [key,entry] of fontLoads) {
    if (fontLoads.size <= 32) break
    if (entry.pending || key === systemFamily || key === preferences.value.font || (preferences.value.font === 'huninn' && key === 'emfont:jfOpenHuninn')) continue
    entry.link.remove()
    fontLoads.delete(key)
  }
}
const provider = (font:string) => /^(emfont|google):([A-Za-z0-9_-]+)$/.exec(font)

export function localName(font:string) {
  if (!font.startsWith('local:')) return
  const name = font.slice(6)
  if (name === name.trim() && /^[\p{L}\p{M}\p{N} ._()&+-]+$/u.test(name) && new TextEncoder().encode(name).length <= 160) return name
}

export function familyFor(font:string) {
  const family = provider(font) ? 'cw-' + font.replace(':','-') : localName(font)
  return family ? `"${family}", "PingFang TC", "Microsoft JhengHei", sans-serif` : undefined
}

function loadProvider(font:string, source:string, id:string) {
  const pending = fontLoads.get(font)
  if (pending) return pending.loaded
  const family = `cw-${source}-${id}`
  const link = document.createElement('link')
  link.rel = 'stylesheet'
  link.href = `/fonts/${source}/${id}/style.css`
  const loaded = new Promise<void>((resolve, reject) => {
    link.onload = () => resolve()
    link.onerror = reject
    document.head.append(link)
  }).then(async () => {
    const faces = [...(document.fonts as FontFaceSet & Set<FontFace>)]
      .filter(face => face.family.replace(/^['"]|['"]$/g, '') === family)
    const ranges = faces.flatMap(face => face.unicodeRange.split(',').map(range =>
      range.trim().slice(2).split('-').map(value => Number.parseInt(value, 16))))
    const probe = [...samples.emfont].find(character => {
      const point = character.codePointAt(0)!
      return ranges.some(([start, end = start]) => point >= start && point <= end)
    }) || (ranges.length ? String.fromCodePoint(ranges[0][0]) : '')
    if (!probe || !(await document.fonts.load(`16px "${family}"`, probe)).length) {
      throw new Error('No loadable font face')
    }
  }).catch(error => {
    link.remove()
    if (fontLoads.get(font)?.link === link) fontLoads.delete(font)
    throw error
  })
  const entry = {link,loaded,pending:true}
  fontLoads.set(font,entry)
  loaded.then(() => {
    entry.pending = false
    trimStyles()
  },trimStyles)
  return loaded
}

export async function ensureFont(font:string) {
  const match = provider(font)
  if (match) await loadProvider(font, match[1], match[2])
  if (font === 'serif' && !(await document.fonts.load('13px "Noto Serif TC"', samples.serif)).length) throw new Error()
}

const defaults: Preferences = { timestamps:true, auto_open_chat:true, twitch:true, nickname:'#e9bf65', message:'#f5f0e7', font:'system', bold:false, italic:false, favorites:[], size:'medium' }
export const preferences = ref({ ...defaults })
export const chatPreferencesReady = ref(false)
window.addEventListener('cw-chat-preferences', event => {
  preferences.value = { ...defaults, ...(event as CustomEvent<Preferences>).detail }
  chatPreferencesReady.value = true
})
function requestPreferences() {
  window.casterLiveChat?.({ action: 'preferences', value: null })
}
window.addEventListener('cw-ready', requestPreferences)
requestPreferences()

export function savePreferences(event?:Event | number) {
  window.casterLiveChat?.({ action: 'preferences', value: preferences.value, shortcutRequest:typeof event === 'number' ? event : undefined })
}

function resolvedColor(field:'message'|'nickname', token:string) {
  void paletteRevision.value
  const appearance = playerPreferences.value.appearance
  const slot = selectedChatSlot(appearance)
  if (slot) return chatPreferenceColor(slot.colors[field],'',token)
  return chatPreferenceColor(appearance?.chat ? defaults[field] : preferences.value[field],defaults[field],token)
}

export const messageColor = computed(() => resolvedColor('message','var(--text)'))
export const nicknameColor = computed(() => resolvedColor('nickname','var(--accent)'))

export function applySystemFont(style?:Typography) {
  const root = document.documentElement
  const font = style?.font ?? 'system'
  root.style.setProperty('--interface-scale',style?.size === 'small' ? '0.875' : style?.size === 'large' ? '1.15' : '1')
  root.style.setProperty('--ui-weight',style?.bold ? '700' : '400')
  root.style.setProperty('--ui-style',style?.italic ? 'italic' : 'normal')
  if (systemFamily === font) return
  systemFamily = font
  root.style.removeProperty('--ui-family')
  ensureFont(font).then(() => {
    if (systemFamily !== font) return
    const family = font === 'serif' ? '"Noto Serif TC",serif' : font === 'sans' ? '"PingFang TC","Microsoft JhengHei",sans-serif' : familyFor(font)
    if (family) root.style.setProperty('--ui-family',family)
  }).catch(() => {})
}

export function useChatPreferences() {
  return { preferences, savePreferences, messageColor, nicknameColor, ...useTypography(preferences) }
}

export function useTypography(style:Ref<Typography>) {
  const fontStatus = ref('')
  const activeFont = ref('system')
  watch(() => style.value.font, async (font, _, onCleanup) => {
    let current = true
    onCleanup(() => { current = false })
    const id = provider(font)
    activeFont.value = id || font === 'huninn' || font === 'serif' ? 'system' : font
    fontStatus.value = ''
    if (!id && font !== 'huninn' && font !== 'serif') return
    fontStatus.value = t('Loading font…')
    try {
      let loaded = font
      if (font === 'huninn') {
        try { await loadHuninn() }
        catch { loaded = 'emfont:jfOpenHuninn' }
      }
      if (loaded !== 'huninn') await ensureFont(loaded)
      if (current) {
        activeFont.value = loaded
        fontStatus.value = t('The selected font is applied. Missing characters use the system font.')
      }
    } catch {
      if (current) fontStatus.value = t('The selected font cannot be loaded right now. Using the system font.')
    }
  }, { immediate:true })
  const fontClass = computed(() => {
    const { size, bold, italic } = style.value
    const font = activeFont.value
    const type = provider(font)?.[1] ?? (localName(font) ? 'local' : font)
    return [`chat-size-${size}`, `chat-font-${type}`, bold && 'chat-bold', italic && 'chat-italic'].filter(Boolean).join(' ')
  })
  const fontFamily = computed(() => familyFor(activeFont.value))
  return { fontClass, fontFamily, fontStatus }
}
