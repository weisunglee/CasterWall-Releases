<script setup lang="ts">
import { resizingPane } from './paneWidths'
import { accessibleShortcut, shortcutTitle } from './shortcuts'
import { useSaved } from './useSaved'
import LargerSlotIcon from './LargerSlotIcon.vue'
import WindowPin from './WindowPin.vue'
import { locale, t } from './i18n'
import type { TileAudio } from './wall'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { MessageCircle } from 'pulsoicon-vue/icons/message-circle'
import { LayoutGrid } from 'pulsoicon-vue/icons/layout-grid'
import { Maximize } from 'pulsoicon-vue/icons/maximize'
import { Minimize } from 'pulsoicon-vue/icons/minimize'
import { Lock } from 'pulsoicon-vue/icons/lock'
import { LockOpen } from 'pulsoicon-vue/icons/lock-open'
import { Ban } from 'pulsoicon-vue/icons/ban'
import { Copy } from 'pulsoicon-vue/icons/copy'
import { Pencil } from 'pulsoicon-vue/icons/pencil'
import { Trash } from 'pulsoicon-vue/icons/trash'

import { Check } from 'pulsoicon-vue/icons/check'
import { Ellipsis } from 'pulsoicon-vue/icons/ellipsis'
import { parseChannel } from './wall'
import { surfaceParts } from './pluginSurface'
import { playbackState } from './playing'
import { enqueue, slotBadges, slotBase, zoomed, zoomRequest } from './playback'
import { preferences } from './chatPreferences'
import TileIdentity from './TileIdentity.vue'
import { Volume2 } from 'pulsoicon-vue/icons/volume-2'
import { VolumeX } from 'pulsoicon-vue/icons/volume-x'
import HlsPlayer from './HlsPlayer.vue'
import FramePlayer from './FramePlayer.vue'
import type { Frame } from './pluginFrames'
import ClipPlayer from './ClipPlayer.vue'
import { openChatLinkInBrowser, type WallClip } from './chatLinks'
import { Film } from 'pulsoicon-vue/icons/film'
import { ExternalLink } from 'pulsoicon-vue/icons/external-link'
import { X } from 'pulsoicon-vue/icons/x'
import { playerAvailable, playerPreferences, wallBinding, masterMuted, masterVolume, switchingWall } from './player'

const { saved, showSaved } = useSaved()
const props = defineProps<{
  pluginFrame?:Frame; wallMuted:boolean; offerFrame?:(slot:number,url:string)=>boolean
  clip?: WallClip; clipVersion?: number; clipMuted?: boolean; clipChannel?: string; clipTitle?: string; clipAvatar?: string; canEnlargePartially?: boolean; larger?: boolean; linkPreview?: boolean; focused:boolean; startPaused:boolean; guest:boolean; background:boolean; patrol:boolean; locked:boolean; blocked:boolean; silence:boolean; focusMute?:boolean; audio: TileAudio; slotNumber: number, channelTitle: string; streamTitle?: string; viewers?: number | null; channelAvatar?: string, chatOpen: boolean; smallerLayout?: number }>()
const counts = new Intl.NumberFormat(locale.value)
const windowCanMove = () => !!window.casterMoveSlot
const lockLabel = computed(() => props.locked ? t('Unlock channel') : t('Lock channel'))
const emit = defineEmits<{closeFrame: []; closeClip: []; toggleLarger: []; toggleLock: []; menuChange: []; select: [count: number]; toggleFocusAudio: [restore?: boolean]; volume: [number]; failed: [boolean]; suspend: [paused: boolean], move: [event: PointerEvent], nativeMove: [event: DragEvent], notify: [message: string], chat: [], follow: []; videoClick: [count: number, tile: HTMLElement], reduce: []}>()
const tile = ref<HTMLElement>()
const menuButton = ref<HTMLButtonElement>()
const menu = ref<HTMLElement>()
const menuOpen = ref(false)
const parts = computed(() => surfaceParts({ login: channel.value, slot: props.slotNumber }))
const avatarMark = computed(() => parts.value.flatMap(part => part.avatarClass ?? []).join(' '))
const extraCounts = computed(() => parts.value.flatMap(part => part.count ? [part.count] : []))
const actions = computed(() => parts.value.flatMap(part => part.action ? [part.action] : []))
const details = computed(() => {
  const lines = []
  if (props.viewers != null) lines.push(props.viewers === 1
    ? t('1 viewer')
    : t('{count} viewers', { count: counts.format(props.viewers) }))
  lines.push(...parts.value.flatMap(part => part.details ?? []))
  return lines.join(' · ')
})
const zoom = computed(() => !!tile.value && zoomed.value === tile.value)
watch(() => props.pluginFrame, (next,previous) => {
  if (!next && previous && zoom.value) zoomed.value = undefined
})
const zoomLabel = computed(() => zoom.value ? t('Restore layout') : (props.clip || props.pluginFrame || props.focused) ? t('Enlarge slot') :
  props.patrol ? t('Stop patrol to select a slot') : t('Select the slot first'))
const zoomBinding = computed(() => props.focused && !props.patrol ? wallBinding('zoom') : null)
const zoomTitle = computed(() => shortcutTitle(zoomLabel.value,zoomBinding.value))
const zoomKeys = computed(() => accessibleShortcut(zoomBinding.value))
watch(() => props.focused, active => {
  if (!active && zoom.value && !props.clip) zoomed.value = undefined
})
const reduceLabel = computed(() => props.smallerLayout === 1 ? t('Switch to 1 slot') : t('Switch to {a} slots', { a: props.smallerLayout }))
watch(zoomRequest, request => {
  if (!request) return
  if (props.focused && request.slot === props.slotNumber && channel.value) {
    if (request.toggle) toggleZoom()
    else zoomed.value = tile.value
  }
})
const playerSpace = ref<HTMLElement>()
const fits = ref(false)
const native = computed(() => playerAvailable.value && playerPreferences.value.native)
const playable = computed(() => native.value || fits.value)
let observer: ResizeObserver
let menuOrigin: HTMLElement | undefined
async function openMenu(event?: MouseEvent, keyboardTarget?: HTMLElement) {
  if (!channel.value && !props.clip) return
  const trigger = (keyboardTarget ?? menuButton.value)?.getBoundingClientRect()
  const x = event?.clientX || event?.clientY ? event.clientX : trigger?.left ?? 0
  const y = event?.clientX || event?.clientY ? event.clientY : trigger?.bottom ?? 0
  if (!menuOpen.value) menuOrigin = props.clip && document.activeElement instanceof HTMLElement ? document.activeElement : menuButton.value
  menuOpen.value = true
  await nextTick()
  const panel = menu.value
  if (!panel) return
  if (panel.showPopover && !panel.matches(':popover-open')) panel.showPopover()
  const { width, height } = panel.getBoundingClientRect()
  panel.style.left = `${Math.max(0, Math.min(x, document.documentElement.clientWidth - width))}px`
  panel.style.top = `${Math.max(0, Math.min(y, document.documentElement.clientHeight - height))}px`
  const first = panel.querySelector<HTMLButtonElement>('button:enabled')
  first?.focus({ preventScroll: true })
}
function contextMenu(event: MouseEvent) {
  if ((!channel.value && !props.clip) || editing.value) return
  event.preventDefault()
  void openMenu(event)
}
function clipMenuKey(event: KeyboardEvent) {
  if (!props.clip || menuOpen.value || (event.key !== 'ContextMenu' && !(event.shiftKey && event.key === 'F10'))) return
  event.preventDefault()
  void openMenu(undefined, event.target as HTMLElement)
}
function keepClipSurfaceFocus(event: MouseEvent) {
  if (props.clip && (event.button === 2 || (event.button === 0 && !(event.target as Element).closest('input'))))
    event.preventDefault()
}
function closeMenu() {
  menu.value?.hidePopover?.()
  menuOpen.value = false
  if (menuOrigin?.isConnected) menuOrigin.focus({ preventScroll: true })
}
function browseClip(event: MouseEvent) {
  if (!props.clip) return
  if (menuOpen.value) closeMenu()
  openChatLinkInBrowser(event, props.clip.login, props.clip.url)
}
watch(() => props.clipVersion, () => {
  if (menuOpen.value) closeMenu()
})
async function toggleLarger() {
  const restoreFocus = tile.value?.contains(document.activeElement)
  if (menuOpen.value) closeMenu()
  emit('toggleLarger')
  if (!restoreFocus) return
  await nextTick()
  const direct = tile.value?.querySelector<HTMLButtonElement>(':is(.tile-heading, .tile-bar) .larger-action')
  const target = direct?.offsetWidth ? direct : props.clip ? tile.value?.querySelector<HTMLButtonElement>('.clip-controls .larger-action') : menuButton.value
  target?.focus({preventScroll:true})
}
function toggleZoom() {
  if (!props.pluginFrame && !props.clip && !props.focused && !zoom.value) return
  if (menuOpen.value) closeMenu()
  zoomed.value = zoom.value ? undefined : tile.value
}
function drag(event: PointerEvent) {
  if (zoom.value && event.button === 0) toggleZoom()
  emit('move', event)
}
function escape(event: KeyboardEvent) {
  if (event.key !== 'Escape' || event.defaultPrevented || document.fullscreenElement || document.querySelector('dialog[open]')) return
  if (!menuOpen.value && !zoom.value) return
  event.preventDefault()
  if (menuOpen.value) closeMenu()
  else zoomed.value = undefined
}
function dismissMenu() { menuOpen.value = false }
function outside(e: PointerEvent) {
  if (menuOpen.value && !menu.value?.contains(e.target as Node) && !menuButton.value?.contains(e.target as Node)) menuOpen.value = false
}
onMounted(() => {
  observer = new ResizeObserver(([entry]) => {
    const {width, height} = entry.contentRect
    if (!resizingPane.value) fits.value = width >= 400 && height >= 300
  })
  if (playerSpace.value) observer.observe(playerSpace.value)
  document.addEventListener('keydown', escape)
  document.addEventListener('pointerdown', outside)
  window.addEventListener('resize',dismissMenu)
  window.addEventListener('blur',dismissMenu)
})
onBeforeUnmount(() => {
  generation++
  if (zoomed.value === tile.value) zoomed.value = undefined
  observer.disconnect()
  document.removeEventListener('keydown', escape)
  document.removeEventListener('pointerdown', outside)
  window.removeEventListener('resize',dismissMenu)
  window.removeEventListener('blur',dismissMenu)
})
watch(resizingPane, active => {
  if (active || native.value || !playerSpace.value) return
  const { clientWidth, clientHeight } = playerSpace.value
  fits.value = clientWidth >= 400 && clientHeight >= 300
}, { flush: 'post' })
const frame = ref<HTMLIFrameElement>()
const frameActive = ref(false)
watch(frame, () => { frameActive.value = false }, {flush:'sync'})
watch([native, fits, () => props.patrol, () => props.background, frameActive, frame], ([builtin, , patrol, background, active], _, cleanup) => {
  if (builtin || !patrol || background) return
  const space = playerSpace.value
  const tooSmall = !!space && (space.clientWidth < 400 || space.clientHeight < 300)
  if (tooSmall) {
    emit('failed',true)
    return
  }
  if (active) {
    emit('failed',false)
    return
  }
  const timer = window.setTimeout(() => emit('failed',true), 7000)
  cleanup(() => clearTimeout(timer))
}, {flush:'post'})
const frameMuted = computed(() => switchingWall.value || masterMuted.value || props.background || props.silence || !fits.value)
function syncFrameAudio() {
  const space = playerSpace.value
  if (!space || !frame.value) return
  const muted = frameMuted.value || space.clientWidth < 400 || space.clientHeight < 300
  const focusMute = props.focusMute
  frame.value.contentWindow?.postMessage({type:'cw-master-mute', login:channel.value, muted, focusMute,
    patrol:props.patrol, gain:masterVolume.value / 100}, 'https://player.twitch.tv')
}
watch([frameMuted,masterVolume,() => props.focusMute, () => props.patrol],syncFrameAudio)
function receivePlayback(event: MessageEvent) {
  if (event.origin !== 'https://player.twitch.tv' || !frame.value || event.source !== frame.value.contentWindow ||
    event.data?.login !== channel.value) return
  if (event.data.type === 'cw-audio-ready') syncFrameAudio()
  if (event.data.type === 'cw-playback') {
    frameActive.value = event.data.active === true || event.data.playing === true
    if (event.data.failed === true) emit('failed',true)
    else if (frameActive.value && fits.value) emit('failed',false)
    playbackState(frame.value, event.data.playing === true && fits.value ? channel.value : undefined)
  }
}
onMounted(() => window.addEventListener('message', receivePlayback))
onBeforeUnmount(() => {
  window.removeEventListener('message', receivePlayback)
  if (frame.value) playbackState(frame.value)
})
watch(frame, (_, old) => {
  if (old) playbackState(old)
})
watch(fits, fitsNow => {
  if (!fitsNow && frame.value) playbackState(frame.value)
})
const started = ref('')
const input = ref<HTMLInputElement>()
const draft = ref('')
const error = ref(false)
const manual = defineModel<string>('manual', { required: true })
const channel = defineModel<string>({ required: true })
watch(channel, () => { started.value = '' })
watch(() => props.background, hidden => {
  if (hidden && zoom.value) zoomed.value = undefined
})
watch(switchingWall, active => {
  if (active) {
    menuOpen.value = editing.value = false
  }
})
let release: (() => void) | undefined
function loaded() {
  release?.()
  syncFrameAudio()
}
watch([native, fits, channel], (_,__,cleanup) => {
  if (native.value || !fits.value || !channel.value || started.value === channel.value) return
  let timeout: ReturnType<typeof setTimeout>
  const done = enqueue(() => {
    started.value = channel.value
    timeout = setTimeout(done, 10000)
  })
  release = done
  cleanup(() => {
    clearTimeout(timeout)
    done()
  })
}, {flush:'post',immediate:true})


const editButton = ref<HTMLButtonElement>()
const editing = ref(false)
const copied = ref(false)
const address = computed(() => channel.value ? `https://www.twitch.tv/${channel.value}` : '')
let feedbackTimer: ReturnType<typeof setTimeout> | undefined
let generation = 0

watch(channel, () => {
  generation++
  clearTimeout(feedbackTimer)
  copied.value = false
  draft.value = address.value
  error.value = false
  editing.value = false
})
onBeforeUnmount(() => clearTimeout(feedbackTimer))

let press: PointerEvent | undefined
function cancelFollow() {
  press = undefined
}
watch([channel, zoom, () => props.background, () => preferences.value.auto_open_chat], cancelFollow, {flush:'sync'})
onBeforeUnmount(cancelFollow)
function startFollow(event: PointerEvent) {
  cancelFollow()
  if ((zoomed.value && !zoom.value) || !event.isTrusted || !event.isPrimary || event.button !== 0 || (!channel.value && !props.clip) || editing.value ||
      props.background || document.querySelector('.tile-menu')) return
  if (!(event.target instanceof Element) || event.target.closest('button, a, input, select, textarea, label, [contenteditable], .player-controls, .tile-menu, form, iframe')) return
  press = event
}
function trackFollow(event: MouseEvent) {
  if (press && Math.hypot(event.clientX - press.clientX, event.clientY - press.clientY) >= 6) press = undefined
}
function follow(event: MouseEvent) {
  trackFollow(event)
  const start = press
  press = undefined
  if (!start || !event.isTrusted || event.defaultPrevented || event.button !== 0 || event.detail < 1 ||
      event.ctrlKey || event.metaKey || event.shiftKey || event.altKey || start.target !== event.target) return
  if (event.target instanceof HTMLVideoElement && tile.value) {
    emit('videoClick', event.detail, tile.value)
    return
  }
  if (props.clip) return
  emit('select', event.detail)
  if (event.detail === 1) emit('follow')
}

function openChat() {
  if (zoom.value) toggleZoom()
  emit('chat')
}

async function beginEdit() {
  if (!editing.value) {
    draft.value = address.value
    editing.value = true
  }
  await nextTick()
  input.value?.focus()
  input.value?.select()
}

async function finishEdit() {
  editing.value = false
  error.value = false
  draft.value = address.value
  await nextTick()
  const target = editButton.value?.offsetWidth ? editButton.value : menuButton.value
  target?.focus()
}

async function copy() {
  const current = generation
  try {
    await navigator.clipboard.writeText(address.value)
    if (current !== generation) return
    copied.value = true
    clearTimeout(feedbackTimer)
    feedbackTimer = setTimeout(() => copied.value = false, 2000)
  } catch {
    if (current === generation) {
      copied.value = false
      emit('notify', t('Could not copy the URL'))
    }
  }
}

async function remove(fromMenu = false) {
  if (fromMenu) emit('menuChange')
  if (zoom.value) toggleZoom()
  menuOpen.value = false
  channel.value = ''
  emit('notify', t('Stream closed'))
  await nextTick()
  if (!document.activeElement?.matches('input, textarea, [contenteditable=true]')) input.value?.focus()
}

const initialMute = ref(false)
watch([started,native], () => {
  initialMute.value = frameMuted.value || (props.focusMute ?? false) || masterVolume.value < 100
}, {immediate:true})
const playerUrl = computed(() => {
  const url = new URL('https://player.twitch.tv/')
  url.search = new URLSearchParams({
    channel: channel.value,
    parent: window.location.hostname,
    muted: String(initialMute.value),
    autoplay: 'true',
  }).toString()
  return url.href
})

function offerLink(event:ClipboardEvent|DragEvent) {
  if (!props.offerFrame || channel.value || editing.value || props.locked || props.patrol) return
  const data = 'clipboardData' in event ? event.clipboardData : event.dataTransfer
  const link = data?.getData('text/plain').trim()
  if (!link || parseChannel(link)) return
  if (props.offerFrame(props.slotNumber,link)) event.preventDefault()
}
function browseFrame(event:MouseEvent) {
  if (!event.isTrusted || !props.pluginFrame?.browse) return
  const {session,token} = props.pluginFrame
  window.casterFrame?.({action:'browse',session,token,slot:props.slotNumber})
}

function submit() {
  const nextChannel = parseChannel(draft.value)
  if (!nextChannel && !editing.value && props.offerFrame?.(props.slotNumber,draft.value.trim())) {
    draft.value = ''
    error.value = false
    return
  }
  error.value = !nextChannel
  if (nextChannel) {
    if (editing.value) showSaved(nextChannel)
    channel.value = nextChannel
    void finishEdit()
  } else {
    emit('notify', t('Enter a valid Twitch channel URL.'))
    input.value?.focus()
  }
}
</script>

<template>
  <section ref="tile" class="tile" :class="[{zoom, focused, blocked, editing, cinema: !pluginFrame && zoom && native && !editing, menuOpen}, parts.map(part => part.tileClass)]" @contextmenu="contextMenu" @keydown="clipMenuKey" @mousedown="keepClipSurfaceFocus"
    @keydown.enter="!clip && ($event.target as Element).closest('h2') && !zoomed && emit('select', 0)"
    @pointerdown.capture="startFollow" @pointermove="trackFollow" @pointercancel="cancelFollow" @click="follow" :aria-label="t('Slot {a}', { a: slotNumber + slotBase })">
    <Ban v-if="blocked" class="no-drop" :size="30" aria-hidden="true"/>
    <div v-if="pluginFrame" class="tile-heading frame-heading">
      <button v-if="!locked" class="tile-drag" type="button" :title="t('Drag the stream to another slot')" :aria-label="t('Drag the stream to another slot')" @pointerdown="drag">⠿</button>
      <span v-if="slotBadges">{{ slotNumber + slotBase }}</span>
      <h2 class="clip-heading-title" :title="pluginFrame.title">{{ pluginFrame.title }}</h2>
      <button v-if="pluginFrame.browse" class="tile-action" type="button" :aria-label="t('Open in browser')" :title="t('Open in browser')" @click="browseFrame"><ExternalLink :size="16" aria-hidden="true"/></button>
      <span :title="wallMuted ? t('Mute all is on. Turn it off to interact if the player is waiting for confirmation.') : t('Use the player for volume. Mute all applies.')" :aria-label="wallMuted ? t('Mute all is on. Turn it off to interact if the player is waiting for confirmation.') : t('Use the player for volume. Mute all applies.')" role="img"><component :is="wallMuted ? VolumeX : Volume2" :size="14"/></span>
      <button type="button" class="tile-action" :title="lockLabel" :aria-label="lockLabel" @click="emit('toggleLock')"><component :is="locked ? Lock : LockOpen" :size="16"/></button>
      <button type="button" class="tile-action" :aria-label="zoomLabel" :title="zoomLabel" @click="toggleZoom"><component :is="zoom ? Minimize : Maximize" :size="16"/></button>
      <button v-if="!locked" type="button" class="tile-action" :aria-label="t('Close')" :title="t('Close')" @click="emit('closeFrame')"><X :size="16"/></button>
    </div>
    <div v-else-if="clip" class="tile-heading clip-heading">
      <button class="tile-drag" type="button" :aria-label="t('Drag clip to another slot')" :title="t('Drag clip to another slot')" @pointerdown="drag">⠿</button>
      <span class="clip-marker" aria-hidden="true"><Film :size="14"/></span>
      <TileIdentity v-if="clipChannel" :name="clipChannel" :avatar="clipAvatar" :locked="false" :details="clipTitle || ''" :obscured="!!zoomed && !zoom" prioritize-name/>
      <component v-if="clipTitle || !clipChannel" :is="clipChannel ? 'span' : 'h2'" class="clip-heading-title"
        :tabindex="clipChannel ? undefined : 0" :title="clipTitle || t('Clip')">{{ clipTitle || t('Clip') }}</component>
      <button ref="menuButton" class="tile-action clip-browse" type="button" :aria-label="t('Open in browser')" :title="t('Open in browser')" @click="browseClip"><ExternalLink :size="16" aria-hidden="true"/></button>
      <button class="tile-action" type="button" :aria-label="t('Close')" :title="t('Close')" @click="emit('closeClip')"><X :size="16" aria-hidden="true"/></button>
    </div>
    <form v-else-if="!patrol && !locked && (editing || !channel)" class="tile-bar" novalidate @submit.prevent="submit">
      <input
        ref="input"
        v-model="draft"
        type="url"
        required
        @paste="offerLink" @drop="offerLink"
        :aria-label="offerFrame && !editing ? t('Channel or video link') : t('Twitch channel URL')"
        :placeholder="offerFrame && !editing ? t('Channel or video link') : t('Paste a Twitch channel URL')"
        :aria-invalid="error"
        @input="error = false"
        @keydown.esc.prevent.stop="finishEdit"
      />
      <button class="tile-action" type="submit" :aria-label="editing ? t('Save URL') : t('Load URL')" :title="t('Save URL (Enter)')"><Check :size="16"/></button>
      <button v-if="editing" type="button" class="tile-action" :aria-label="t('Cancel editing')" @click="finishEdit">×</button>
      <button v-if="canEnlargePartially && !editing" class="tile-action larger-action" type="button" :aria-pressed="larger"
        :aria-label="t('Larger slot')" :title="t('Larger slot')" @click="toggleLarger"><LargerSlotIcon/></button>
    </form>
    <div v-else-if="channel" class="tile-heading">
      <button v-if="!patrol && !locked" class="tile-drag" type="button" :draggable="!!windowCanMove()" @dragstart="emit('nativeMove',$event)" :title="t('Drag the stream to another slot')" :aria-label="t('Drag the stream to another slot')" @pointerdown="drag">⠿</button>
      <TileIdentity :key="channel" :locked="locked" :name="channelTitle" :details="details" :mark="avatarMark" :title="streamTitle" :avatar="channelAvatar" :obscured="!!zoomed && !zoom"/>
      <span v-if="viewers != null || extraCounts.length" class="tile-counts" :class="{alternating: viewers != null && extraCounts.length}" :title="details" aria-hidden="true">
        <span v-if="viewers != null" class="audience"><i></i><span>{{ counts.format(viewers) }}</span></span>
        <component v-for="(count, index) in extraCounts" :key="index" :is="count.component" v-bind="count.props"/>
      </span>
      <button ref="menuButton" class="tile-action" :class="{'larger-menu-trigger': larger && canEnlargePartially}" :aria-label="t('Stream actions')" :title="t('More stream actions')" :aria-expanded="menuOpen" @click="menuOpen ? closeMenu() : openMenu()"><Check v-if="copied || saved === channel" class="compact-feedback" :aria-label="copied ? t('URL copied') : t('Saved')" :size="16"/><Ellipsis :size="16"/></button>
      <button v-if="canEnlargePartially" class="tile-action larger-action" type="button" :aria-pressed="larger"
        :aria-label="t('Larger slot')" :title="t('Larger slot')" @click="toggleLarger"><LargerSlotIcon/></button>
      <button class="tile-action chat-trigger" type="button" :aria-expanded="chatOpen"
        :aria-label="t('Open {a} chat', { a: channel })" :title="t('Open {a} chat', { a: channel })" @click="openChat"><MessageCircle :size="16" aria-hidden="true"/></button>
      <button v-for="action in actions" :key="action.name" type="button" class="tile-action" :class="action.name" :aria-pressed="action.pressed"
        :aria-label="action.label" :title="action.label" @click.stop="action.run()"><component :is="action.icon" :size="17" aria-hidden="true"/></button>
      <button v-if="!patrol" class="tile-action lock-action" type="button" :aria-pressed="locked" :aria-label="lockLabel" :title="lockLabel"
        @click.stop="emit('toggleLock')"><component :is="locked ? Lock : LockOpen" :size="16" aria-hidden="true"/></button>
      <button class="tile-action secondary" type="button" :aria-label="copied ? t('URL copied') : t('Copy URL')" :title="copied ? t('URL copied') : t('Copy URL')" @click="copy"><Check v-if="copied" :size="16"/><Copy v-else :size="16"/></button>
      <button v-if="!native && focusMute !== undefined" type="button" class="tile-action" :disabled="masterMuted || silence" :aria-pressed="focusMute"
        :aria-label="focusMute ? t('Unmute') : t('Mute')" :title="focusMute ? t('Unmute') : t('Mute')" @click="emit('toggleFocusAudio')"><component :is="focusMute ? VolumeX : Volume2" :size="16"/></button>
      <button v-if="!patrol && !locked" ref="editButton" class="tile-action secondary" type="button" :aria-label="t('Edit URL')" :title="t('Edit URL')" @click="beginEdit"><Check v-if="saved === channel" :aria-label="t('Saved')" :size="16"/><Pencil v-else :size="16"/></button>
      <button v-if="!patrol && !locked" class="tile-action secondary remove" type="button" :aria-label="t('Close stream')" :title="t('Close stream')" @click="remove()"><Trash :size="16"/></button>
      <template v-if="zoom">
        <WindowPin/>
        <button class="tile-action" type="button" :title="zoomTitle" :aria-keyshortcuts="zoomKeys" :aria-label="zoomLabel" @click="toggleZoom"><Minimize :size="16"/></button>
      </template>
    </div>
    <div v-else></div>
    <div v-if="menuOpen" ref="menu" :popover="typeof menuButton?.showPopover === 'function' ? 'manual' : undefined" class="tile-menu" :aria-label="clip ? t('Clip actions') : t('Stream actions')">
      <template v-if="clip">
        <button type="button" @click="browseClip"><ExternalLink :size="16" aria-hidden="true"/>{{ t('Open in browser') }}</button>
        <button type="button" @click="closeMenu(); emit('closeClip')"><X :size="16" aria-hidden="true"/>{{ t('Close') }}</button>
      </template>
      <template v-else>
      <button :disabled="!focused" type="button" :title="zoomTitle" :aria-keyshortcuts="zoomKeys" @click="toggleZoom"><component :is="zoom ? Minimize : Maximize" :size="16"/>{{ zoomLabel }}</button>
      <button v-if="canEnlargePartially" class="larger-action" type="button" :aria-pressed="larger" @click="toggleLarger"><LargerSlotIcon/>{{ t('Larger slot') }}</button>
      <button type="button" @click="closeMenu(); openChat()"><MessageCircle :size="16"/>{{ t('Chat') }}</button>
      <button v-for="action in actions" :key="action.name" type="button" :aria-pressed="action.pressed" @click="closeMenu(); action.run()"><component :is="action.icon" :size="16"/>{{ action.label }}</button>
      <button v-if="!patrol" class="lock-action" type="button" :aria-pressed="locked" @click="closeMenu(); emit('menuChange'); emit('toggleLock')"><component :is="locked ? Lock : LockOpen" :size="16"/>{{ lockLabel }}</button>
      <button type="button" @click="closeMenu(); copy()"><Copy :size="16"/>{{ t('Copy URL') }}</button>
      <button v-if="!patrol && !locked" type="button" @click="closeMenu(); beginEdit()"><Pencil :size="16"/>{{ t('Edit URL') }}</button>
      <button v-if="!patrol && !locked" type="button" @click="remove(true)"><Trash :size="16"/>{{ t('Close stream') }}</button>
      </template>
    </div>
    <div ref="playerSpace" class="player-space">
    <span v-if="linkPreview && !pluginFrame" class="channel-drop-label slot-drop-label">{{ channel || clip ? t('Replace slot') : t('Add stream') }}</span>
    <FramePlayer v-if="pluginFrame" :key="pluginFrame.token" :frame="pluginFrame" :slot="slotNumber" :muted="wallMuted">
      <button type="button" :aria-label="zoomLabel" @click="toggleZoom"><span>{{ zoomLabel }}</span><component :is="zoom ? Minimize : Maximize" :size="14"/></button>
      <button v-if="smallerLayout && !zoom" type="button" :aria-label="reduceLabel" @click="emit('reduce')"><span>{{ reduceLabel }}</span><LayoutGrid :size="12"/></button>
    </FramePlayer>
    <ClipPlayer v-else-if="clip" :key="clipVersion" :slug="clip.slug" :duration="clip.preview?.duration" :initial-volume="audio.volume"
      :muted-by-wall="!!clipMuted" :zoom="zoom" :zoom-label="zoomLabel" :zoom-title="zoomTitle"
      :can-enlarge-partially="canEnlargePartially" :larger="larger" @toggle-larger="toggleLarger"
      @close="emit('closeClip')" @zoom="toggleZoom"/>
    <HlsPlayer :slot-number="slotNumber" :focused="focused" :zoom-label="zoomLabel" :zoom-title="zoomTitle" :zoom-keys="zoomKeys" :start-paused="startPaused" @suspend="emit('suspend',$event)" :patrol="patrol" v-model:manual="manual" v-else-if="channel && native" :audio="audio" :focus-mute="focusMute" @toggle-focus-audio="emit('toggleFocusAudio',$event)" @volume="emit('volume',$event)" @failed="emit('failed',$event)" :background="background" :silence="silence" :login="channel" :zoom="zoom" @zoom="toggleZoom"/>
    <iframe
      v-else-if="channel && started === channel"
      ref="frame" @load="loaded"
      v-show="fits"
      :key="channel"
      :src="playerUrl"
      :title="t('Twitch player · {a}', { a: channel })"
      sandbox="allow-scripts allow-same-origin allow-presentation"
      allow="autoplay; fullscreen"
      allowfullscreen
    ></iframe>
    <div v-if="!pluginFrame && !clip && (!channel || !playable)" class="empty" :class="{ 'size-warning': channel }">
      <div v-if="!channel && patrol">{{ t('Empty slot') }}</div>
      <label v-else-if="!channel" class="link-paste">
        <textarea maxlength="0" autocomplete="off" spellcheck="false" @beforeinput.prevent></textarea>
        <span><span aria-hidden="true" class="add-mark">+</span><strong>{{ t('Add stream') }}</strong><small>{{ offerFrame ? t('Drop a channel or video link, or click here and paste') : t('Drop a channel link or click here and paste') }}</small></span>
      </label>
      <div v-else>
        <span>{{ t('Not enough space') }}</span>
        <button type="button" :disabled="!focused" :title="zoomTitle" :aria-keyshortcuts="zoomKeys" :aria-label="zoomLabel" @click="toggleZoom">
          <span>{{ zoomLabel }}</span><component :is="zoom ? Minimize : Maximize" :size="14" aria-hidden="true"/>
        </button>
        <button v-if="smallerLayout && !zoom" type="button" :title="reduceLabel" :aria-label="reduceLabel" @click="emit('reduce')">
          <span>{{ reduceLabel }}</span><span aria-hidden="true"><LayoutGrid :size="12"/>{{ smallerLayout }}</span>
        </button>
      </div>
    </div>
    </div>
    <div v-if="!pluginFrame && slotBadges && slotNumber > 0" class="slot-badge" aria-hidden="true">{{ slotNumber + slotBase }}</div>
  </section>
</template>


<style scoped>
.clip-heading-title { flex:1 0 0; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; color:var(--muted); }
.frame-heading h2.clip-heading-title, .clip-heading h2.clip-heading-title { display:block; }
.clip-marker { display:grid; place-items:center; flex:none; width:24px; height:18px; border-radius:4px; background:var(--accent); color:var(--accent-text); }
.clip-heading :deep(.priority-identity) { overflow:hidden; }
@container (max-width: 130px) {
  .clip-marker { width:18px; }
  .clip-heading .tile-action { width:16px; }
}
@container (max-width: 105px) {
  .clip-heading :deep(.priority-identity) { min-width:16px; }
}
@container (width < 78px) {
  .clip-heading { column-gap:0; }
}
@container (max-width: 74px) {
  .clip-marker { width:14px; height:16px; }
  .clip-heading :deep(.priority-identity) { min-width:14px; }
}
@container (width < 96px) {
  .clip-heading .clip-browse { display:none; }
}
@container (width < 58px) {
  .clip-heading .tile-action { display:none; }
}
@container (width < 42px) {
  .clip-heading :deep(.priority-identity) { display:none; }
}
</style>
