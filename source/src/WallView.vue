<script setup lang="ts">
import { resizingPane, usePaneWidths } from './paneWidths'
import { accessibleShortcut, chordFor, composingKey, directions, eventChordProblem, sameChord, shortcutLabels, shortcutTitle, type Chord, type ShortcutAction } from './shortcuts'
import WallName from './WallName.vue'
import { ArrowLeftRight } from 'pulsoicon-vue/icons/arrow-left-right'
import { currentWallNumber, wallName } from './wallNames'
import ChatChannelAvatar from './ChatChannelAvatar.vue'
import WindowPin from './WindowPin.vue'
import { msg, t } from './i18n'
import type { DragItem, GroupTarget } from './channelGroups'
import { computed, nextTick, reactive, onBeforeUnmount, onMounted, provide, ref, useSlots, useTemplateRef, watch, type Ref } from 'vue'
import { editingChat, useChannelDrag } from './useChannelDrag'
import { useFrames } from './pluginFrames'
import { useChannelLinks } from './useChannelLinks'
import { audioSelection, audioSlot, focusedAudioMuted, moveAudioFocus, patrolAudioWall, reportPatrolAudio, setAudioFocus, type AudioFocusSource } from './focusAudio'
import StreamTile from './StreamTile.vue'
import { browseChatLink, clipChannelLogin, clipSlug, type WallClip } from './chatLinks'
import { largerSlotLayout } from './largerSlot'
import { largerQualitySlot, slotBase, zoomed, zoomRequest } from './playback'
import { layoutLockStatus, pluginLayoutLockStatus, onceStatus } from './notifications'
import { chatPreferencesReady, preferences, savePreferences } from './chatPreferences'
import ChatTabs from './ChatTabs.vue'
import { useSharedChat } from './sharedChat'
import GuestChat from './GuestChat.vue'
import LiveChat from './LiveChat.vue'
import { chatStripes } from './chatStripes'
import type ProfileCards from './ProfileCards.vue'
import PanelLeft from './PanelLeft.vue'
import RaidInvitations from './RaidInvitations.vue'
import PatrolDrawer from './PatrolDrawer.vue'
import { usePatrol } from './usePatrol'
import { useChatTabs, type OpenRooms } from './useChatTabs'
import { useRaids, type Raid, type RaidLimit, type RaidWithdrawal } from './useRaids'
import { GalleryHorizontalEnd } from 'pulsoicon-vue/icons/gallery-horizontal-end'
import { PanelTopClose } from 'pulsoicon-vue/icons/panel-top-close'
import { PanelTopOpen } from 'pulsoicon-vue/icons/panel-top-open'
import { SkipBack } from 'pulsoicon-vue/icons/skip-back'
import { SkipForward } from 'pulsoicon-vue/icons/skip-forward'
import { Play } from 'pulsoicon-vue/icons/play'
import { Pause } from 'pulsoicon-vue/icons/pause'
import { Square } from 'pulsoicon-vue/icons/square'
import { masterMuted, masterVolume, playerAvailable, playerPreferences, toggleSelectionPreference, wallBinding } from './player'
import { useWallCommands } from './wallCommands'
import MasterVolume from './MasterVolume.vue'
import { Lock } from 'pulsoicon-vue/icons/lock'
import { LockOpen } from 'pulsoicon-vue/icons/lock-open'
import { CircleStop } from 'pulsoicon-vue/icons/circle-stop'
import { X } from 'pulsoicon-vue/icons/x'
import { Volume2 } from 'pulsoicon-vue/icons/volume-2'
import { VolumeX } from 'pulsoicon-vue/icons/volume-x'
import { Maximize2 } from 'pulsoicon-vue/icons/maximize-2'
import { MessageSquare } from 'pulsoicon-vue/icons/message-square'
import { MessageSquareShare } from 'pulsoicon-vue/icons/message-square-share'

import {vacantSlot, adjacentSlot, channelUrl, columns, layouts, swapWithFirst, planGroup, quality, parseChannel, restore, restoreLargerSlot, supportsLargerSlot, type Group, type SavedWall, type TileAudio} from './wall'
import { isPlayerPlaying, publishPlaying, wallPlayback } from './playing'

function layoutName(n: number) {
  if (n === 1) return t('1 slot, even grid')
  return [3, 6, 8].includes(n) ? t('{a} slots, main and side', { a: n }) : t('{a} slots, even grid', { a: n })
}
const storageKey = 'casterwall.wall.v1'
const desktop = !!window.ipc
type WallStream = { title: string; viewer_count: number | null }
declare global { interface Window {
  ipc?: { postMessage: (body: string) => void }
  casterGuestChatters?: (nonce:string) => void
  casterGuestMounted?: () => void
  casterPinView?: (login: string) => void
  casterChat?: (action: 'dock' | 'popout' | 'retire', login: string) => void
  casterStreamRemoved?: (login:string, owner:string, id:number) => void
  casterTabs?: (state: {tabs: string[]; selected: string}, selected: string, detached: string[], open: {tabs: string[]; selected: string; detached: string[]}) => void
  casterConfirmGrow?: (ticket: string) => void
  casterSaveWall?: (state: SavedWall | null, visible: string[], patrol: boolean, playback: ReturnType<typeof wallPlayback>, channel_audio?: Record<string, {audio: TileAudio; replace: boolean}>, audio_revision?: number, change_source?: ChangeSource, shortcutRequest?:number) => void
  casterWallTitles?: Record<string, WallStream>
  casterWallNames?: Record<string, { display_name: string; profile_image_url: string }>
  __cwWallRevision?: number
  casterInitialWall?: SavedWall | null
  casterRaid?: (id: string, answer: 'follow' | 'skip') => void
} }
export interface WallNotices {
  notify: (text: string, options?: { status?: string }) => void
  remove: (status: string) => void
  clearPersonal?: () => void
}
export interface WallNames {
  title: (login: string, fallback?: string) => string
  avatar: (login: string) => string | undefined
  known: (login: string) => { is_live?: boolean; viewer_count?: number | null } | undefined
}
export interface WallSidebar {
  expanded: Ref<boolean>
  drawerOpen: Readonly<Ref<boolean>>
  showSidebar: Readonly<Ref<boolean>>
  remember: (login: string) => void
  liveLogins: (id: string) => string[] | undefined
  drop: (group: GroupTarget, item: DragItem) => void
}
export interface WallHost {
  notices: WallNotices
  names: WallNames
  sidebar?: WallSidebar
}
const { host } = defineProps<{ host: WallHost }>()
const bare = !useSlots().sidebar
const emit = defineEmits<{ profile: Parameters<InstanceType<typeof ProfileCards>['open']> }>()
const { notify, remove } = host.notices
const { title: channelTitle, avatar: channelAvatar } = host.names
const sidebar = host.sidebar
const expanded = sidebar?.expanded ?? ref(false)
const drawerOpen = sidebar?.drawerOpen
const showSidebar = sidebar?.showSidebar
const initial = (() => {
  try { return restore(desktop ? window.casterInitialWall : JSON.parse(localStorage.getItem(storageKey) || 'null')) }
  catch { return restore() }
})()
const layoutLocked = ref(initial.layoutLocked)
const layoutLockLabel = computed(() => layoutLocked.value ? t('Unlock layout') : t('Lock layout'))
const drawer = ref<InstanceType<typeof PatrolDrawer>>()
const patrolOpen = ref<HTMLButtonElement>()
const patrolPause = ref<HTMLButtonElement>()
function focusPatrol() {
  nextTick(() => (patrolOpen.value ?? patrolPause.value)?.focus({preventScroll:true}))
}
function snapshotAudio(memory: Map<string, TileAudio>) {
  return new Map([...memory].map(([login, audio]) => [login, {...audio}]))
}
let savedAudio = snapshotAudio(initial.channelAudio)
let lastAudio = savedAudio
let audioRevision = 0
type WallWrite = {ticket:number} | {token:string; index:number; login:string; layout:number; submitted:string}
type HostChange = {raid:Raid; owner:string|null} | {slot:number; login:string}
let pendingWrite: (WallWrite & {guard:AbortController; timer:number; hostChanges:HostChange[]}) | undefined
const pendingAudio = new Map<string, number>()
const wallNumber = Number(new URLSearchParams(location.search).get('wall')) || 1
function sameAudio(previous: TileAudio | undefined, audio: TileAudio) {
  return previous?.volume === audio.volume && previous.muted === audio.muted && previous.previous === audio.previous
}
const patrol = usePatrol(initial)
const {layout,slots,locks:channelLocks,savedSlots,manual,positions,groups,seconds,changedAt,index,current,running,
  paused,remaining,groupMuted,tiles} = patrol
const clip = ref<{id: number; request: WallClip; version: number; restore?: number}>()
const clipMuted = ref(false)
const clipSlot = computed(() => clip.value ? positions.value[clip.value.id] : 0)
type ClipProfile = {slug: string; channelId?: string | null; login: string; name: string; avatar: string; title?: string | null}
const clipProfile = ref<ClipProfile>()
const clipLogin = computed(() => {
  if (!clip.value) return ''
  if (clipProfile.value?.login) return clipProfile.value.login
  const {url, preview} = clip.value.request
  const login = clipChannelLogin(url)
  const name = clipProfile.value?.name || preview?.channel
  return !name || name.toLowerCase() === login || channelTitle(login) === `${name}（${login}）` ? login : ''
})
const clipTitle = computed(() => {
  const login = clipLogin.value
  if (!login) return clipProfile.value?.name || clip.value?.request.preview?.channel || ''
  return channelTitle(login, clipProfile.value?.name)
})
const clipHeadingTitle = computed(() => clip.value?.request.preview?.title || clipProfile.value?.title || '')
const clipAvatar = computed(() => channelAvatar(clipLogin.value) || clipProfile.value?.avatar)
const {frames, available:framesAvailable, at:frameAt, locks, offer:offerFrame, close:closeFrame, pending:pendingFrames} = useFrames(positions,slots,layout,channelLocks,clipSlot,running,
  () => !!pendingWrite || !!grow || !!drawerOpen?.value,() => layoutLocked.value,notify)
const occupied = (slot: number) => slots.value[slot - 1] || (slot > 0 && slot === clipSlot.value ? '/clip' : !running.value && frameAt(slot) ? '/frame' : '')
const occupiedSlots = computed(() => slots.value.map((_, i) => occupied(i + 1)))
let version = 0
let openingClip = false
watch([layout, slots, positions, locks, patrol.largerSlot], () => {
  if (!clip.value || openingClip) return
  clip.value.restore = undefined
}, {deep:true, flush:'sync'})
watch([clipSlot, layout, running, () => playerPreferences.value.native, () => slots.value[clipSlot.value - 1]], ([slot, size, active, native, login]) => {
  if (clip.value && (!slot || slot > size || active || !native || login)) closeClip(!native)
})
function closeClip(restore = true) {
  const opened = clip.value
  if (!opened) return
  const tile = wallElement.value?.querySelector(`[data-slot="${clipSlot.value}"]`)
  if (tile && tile === zoomed.value) zoomed.value = undefined
  const restoreFocus = tile?.contains(document.activeElement)
  clip.value = undefined
  clipProfile.value = undefined
  if (restoreFocus) void nextTick(() => wallElement.value?.focus({preventScroll:true}))
  if (restore && opened.restore && !pendingWrite) layout.value = opened.restore
}
function openWallClip(event: Event) {
  const request = (event as CustomEvent<WallClip>).detail
  if (!request || clipSlug(request.url) !== request.slug) return
  const browse = () => browseChatLink(request.login, request.url)
  if (!ready.value || !playerAvailable.value || !playerPreferences.value.native || running.value || refuseEdit()) return browse()
  const current = clip.value
  const vacancy = vacantSlot(occupiedSlots.value, layout.value, locks.value, clipSlot.value, layoutLocked.value)
  const target = current ? {index:clipSlot.value - 1, layout:layout.value} : vacancy
  if (!target || (!current && allLocked.value)) {
    if (allLocked.value && layoutLocked.value) layoutRefusal()
    else if (!layoutLocked.value) notify(allLocked.value ? t('All stream slots are locked.') : t('All 64 slots are in use.'))
    return browse()
  }
  const restore = current?.restore ?? (target.layout > layout.value ? layout.value : undefined)
  openingClip = true
  layout.value = target.layout
  const preview = request.preview ?? (current?.request.slug === request.slug ? current.request.preview : undefined)
  if (current?.request.slug !== request.slug || current.request.url !== request.url) clipProfile.value = undefined
  if (current && document.activeElement?.closest('.clip-player')) wallElement.value?.focus({preventScroll:true})
  clip.value = {id:positions.value.indexOf(target.index + 1), request:{...request, preview}, version:++version, restore}
  openingClip = false
  clipMuted.value = false
}
function openWallFrameLink(event: Event) {
  const {login,url} = (event as CustomEvent<{login:string;url:string}>).detail
  if (ready.value && !running.value && !refuseEdit() && !allLocked.value) {
    const slots = occupiedSlots.value.map((login,index) => login || (pendingFrames.value.has(index + 1) ? '/frame' : ''))
    const target = vacantSlot(slots, layout.value, locks.value, clipSlot.value, layoutLocked.value)
    if (target && offerFrame(target.index + 1, url, {login,layout:target.layout})) return
  }
  browseChatLink(login,url)
}
function receiveClipProfile(event: Event) {
  const profile = (event as CustomEvent<ClipProfile>).detail
  const request = clip.value?.request
  if (profile.slug !== request?.slug) return
  const broadcaster = request.preview?.channelId
  const login = clipChannelLogin(request.url)
  if (broadcaster ? broadcaster === profile.channelId : !!profile.channelId || !login || login === profile.login) {
    if (!profile.channelId && request.preview?.channel && request.preview.channel.toLowerCase() !== profile.name.toLowerCase()) return
    if (!profile.login && clipProfile.value?.login && clipProfile.value.channelId === profile.channelId) return
    clipProfile.value = profile
  }
}
onMounted(() => {
  window.addEventListener('cw-wall-clip', openWallClip)
  window.addEventListener('cw-wall-frame-link', openWallFrameLink)
  window.addEventListener('cw-clip-profile', receiveClipProfile)
})
onBeforeUnmount(() => {
  window.removeEventListener('cw-wall-clip', openWallClip)
  window.removeEventListener('cw-wall-frame-link', openWallFrameLink)
  window.removeEventListener('cw-clip-profile', receiveClipProfile)
})
let restoredAt = changedAt[0]
const focus = ref<{id:number; login:string}>()
const focusedId = computed(() => {
  const target = focus.value
  if (!target || running.value) return
  const slot = positions.value[target.id]
  if (slot <= layout.value && slots.value[slot - 1] === target.login) return target.id
})
watch([focusedId, running], ([id, active]) => {
  if (!active && id === undefined) focus.value = undefined
})
const pendingAddedAudio = ref<{target: NonNullable<typeof focus.value>; selection: string; source: AudioFocusSource}>()
const candidate = ref<number>()
let enlargeClickTimer: ReturnType<typeof setTimeout> | undefined
function clearCandidate() { candidate.value = undefined }
function clearCandidateOnFocusOut(event: FocusEvent) {
  if (!(event.relatedTarget instanceof HTMLElement) ||
      (event.relatedTarget !== wallElement.value && !event.relatedTarget.matches('.tile h2, .tile video'))) {
    clearCandidate()
    finishVolumeShortcut()
  }
}
function focusSlot(slot: number) {
  candidate.value = undefined
  clearTimeout(enlargeClickTimer)
  const login = slots.value[slot - 1]
  if (running.value || !login || slot > layout.value) return
  const id = positions.value.indexOf(slot)
  if (id === focusedId.value) return
  pendingAddedAudio.value = undefined
  zoomed.value = undefined
  focus.value = {id, login}
}
function chooseAudioSlot(slot: number, source: AudioFocusSource = 'user') {
  if (running.value || slot < 1 || slot > layout.value || !slots.value[slot - 1]) return
  pendingAddedAudio.value = undefined
  focusSlot(slot)
  setAudioFocus(slot, source)
}
watch(audioSlot, slot => {
  if (slot && focusedId.value === undefined) focusSlot(slot)
}, {immediate:true})
function focusForZoom(slot: number) {
  if (playerPreferences.value.audio_follows_selection && focusedId.value !== positions.value.indexOf(slot)) chooseAudioSlot(slot, 'command')
  else focusSlot(slot)
}
function focusAddedSlot(slot: number, source: AudioFocusSource = 'user') {
  focusSlot(slot)
  if (playerPreferences.value.audio_follows_selection && focus.value && focusedId.value === positions.value.indexOf(slot)) {
    pendingAddedAudio.value = {target:focus.value, selection:audioSelection.value, source}
  }
}
watch(audioSelection, selection => {
  if (pendingAddedAudio.value?.selection !== selection) pendingAddedAudio.value = undefined
}, {flush:'sync'})
watch(() => {
  const pending = pendingAddedAudio.value
  if (!pending) return
  const {target} = pending
  const eligible = playerPreferences.value.audio_follows_selection && focusedId.value === target.id &&
    focus.value === target && !focusedAudioMuted.value
  return {eligible, source:pending.source, slot:positions.value[target.id], playing:eligible && isPlayerPlaying(target.id, target.login)}
}, state => {
  if (!state || (state.eligible && !state.playing)) return
  pendingAddedAudio.value = undefined
  if (state.playing) setAudioFocus(state.slot, state.source)
}, {flush:'post'})
const failedPlayers = reactive(new Map<number, string>())
const patrolMuted = ref(false)
const patrolAudibleSlot = computed(() => {
  if (!running.value || patrolMuted.value || patrolAudioWall.value !== wallNumber) return
  const preferred = current.value?.audioSlot ?? 1
  const chosen = tiles.value.find(tile => tile.slot === preferred && tile.login)
  if (chosen && failedPlayers.get(chosen.id) !== chosen.login) return preferred
  let first: number | undefined
  for (const tile of tiles.value) {
    if (!tile.slot || !tile.login || !isPlayerPlaying(tile.id, tile.login)) continue
    if (first === undefined || tile.slot < first) first = tile.slot
  }
  return first
})
watch(running, active => {
  patrolMuted.value = false
  reportPatrolAudio(active)
}, {immediate:true})
function touchPatrolAudio() {
  reportPatrolAudio(true)
}
function choosePatrolAudio(slot: number) {
  if (!slots.value[slot - 1] || !current.value) return
  touchPatrolAudio()
  if (!playerPreferences.value.audio_follows_selection) return
  current.value.audioSlot = slot
  patrolMuted.value = false
}
function slotAudioMute(slot: number) {
  if (!playerPreferences.value.audio_follows_selection) return
  if (running.value) return patrolAudibleSlot.value !== slot
  if (patrolAudioWall.value !== undefined) return true
  return audioSlot.value !== slot || focusedAudioMuted.value ||
    (pendingAddedAudio.value !== undefined && positions.value[pendingAddedAudio.value.target.id] === slot)
}
function snapshotPreset(name: string) {
  const size = clip.value?.restore ?? layout.value
  if (effectiveMute.value) return patrol.snapshot(name, undefined, size)
  const playing = tiles.value.filter(tile =>
    tile.slot && tile.login && tile.audio.volume > 0 && isPlayerPlaying(tile.id, tile.login) &&
    !(slotAudioMute(tile.slot) ?? tile.audio.muted))
  const audible = playing.reduce<number | undefined>((first, tile) =>
    first === undefined || tile.slot < first ? tile.slot : first, undefined)
  return patrol.snapshot(name, audible, size)
}
function toggleSlotAudio(slot: number, restore = false) {
  const muted = slotAudioMute(slot)
  if (muted === undefined) return
  if (running.value) {
    if (muted || restore) choosePatrolAudio(slot)
    else patrolMuted.value = true
    return
  }
  if (muted) chooseAudioSlot(slot)
  else setAudioFocus(null)
}
function setSlot(index: number, login: string, moved = false) {
  if (refuseEdit()) return
  if (running.value || locks.value.has(index + 1)) return
  const previous = slots.value[index]
  if (!moved && frameAt(index+1)) closeFrame(index+1)
  if (!moved && login) sidebar?.remember(login)
  patrol.beforeRaid.delete(index)
  if (slots.value[index] !== login) manual.value[index] = ''
  if (!moved && login && clipSlot.value === index + 1) closeClip(false)
  changedAt[index] = Date.now()
  slots.value[index] = savedSlots.value[index] = login
  if (!moved && !login && audioSlot.value === index + 1) moveAudioFocus(index + 1, 0)
  return previous
}

const effectiveMute = computed(() => masterMuted.value || groupMuted.value)
watch([masterMuted, groupMuted], ([master, group]) => { clipMuted.value = master || group }, {flush:'sync'})
const wallMuted = computed(() => effectiveMute.value && (!clip.value || clipMuted.value))
function setWallVolume(level:number) {
  patrol.setVolume(level)
  clipMuted.value = level === 0
}
function toggleWallMute() {
  masterMuted.value = clipMuted.value = !wallMuted.value
  groupMuted.value = false
}
const ready = ref(!desktop || window.casterInitialWall !== undefined)
const visibleLogins = computed(() => [...new Set(slots.value.slice(0,layout.value).filter(Boolean))].sort())
const identityLogins = computed(() => clipLogin.value && !visibleLogins.value.includes(clipLogin.value)
  ? [...visibleLogins.value, clipLogin.value] : visibleLogins.value)
const streams = ref(new Map<string, WallStream>())
function receiveTitles() {
  if (guest.value) return
  streams.value = new Map(Object.entries(window.casterWallTitles ?? {}).filter(([login]) => visibleLogins.value.includes(login)))
}
watch(visibleLogins, logins => {
  for (const login of streams.value.keys()) if (!logins.includes(login)) streams.value.delete(login)
})
function viewers(login: string) {
  if (!guest.value) return streams.value.get(login)?.viewer_count
  const row = host.names.known(login)
  return row?.is_live ? row.viewer_count : undefined
}
const guest = ref(false)
let account:string|null = null
function session(active:boolean,owner:string|null) {
  if (active !== guest.value || account !== owner) resetNotifications()
  if (active !== guest.value || (account && account !== owner)) clearChat()
  if (active || (account && account !== owner)) streams.value.clear()
  guest.value = active
  account = owner
  void nextTick(recoverRaids)
}
const chat = useChatTabs(guest, {
  live: request => window.casterLiveChat?.(request),
  window: (action, login) => window.casterChat?.(action, login),
  detachable: () => !!window.casterChat,
  leaving: () => { window.dispatchEvent(new Event('cw-chat-transfer')) },
  report: (state, selected, detached, open) => window.casterTabs?.(state, selected, detached, open),
  restore: () => {
    if (!window.casterAccount) return false
    window.casterAccount('restorewindows')
    return true
  },
}, kind => kind === 'unavailable' ? t('Open detached chats from the installed CasterWall app.')
  : kind === 'opening' ? t('Opening detached chat…') : t('The detached chat did not respond. Try again.'))
const { tabs, chatLogin, popoutTimers, popoutError } = chat
const roomStripes = new Map<string, ReturnType<typeof chatStripes<string>>>()
const activeStripes = computed(() => {
  const login = chatLogin.value
  const stripes = roomStripes.get(login) ?? chatStripes<string>()
  if (login) roomStripes.set(login, stripes)
  return stripes
})
watch(tabs, current => {
  for (const login of roomStripes.keys()) if (!current.includes(login)) roomStripes.delete(login)
}, { deep: 1 })
const rosters = useSharedChat(() => tabs.value, () => visibleLogins.value)
const chatHidden = ref(initial.chatHidden)
function toggleChat() { chatHidden.value = !chatHidden.value }
const chatToggleLabel = computed(() => chatHidden.value ? t('Show chat') : t('Hide chat'))
const closeButton = useTemplateRef<HTMLButtonElement>('closeButton')
const popoutButton = useTemplateRef<HTMLButtonElement>('popoutButton')
function closeChat() {
  cancelFollows()
  const login = chatLogin.value
  chat.close(login)
  if (!chatLogin.value) nextTick(() => document.querySelector<HTMLButtonElement>(`[data-slot="${slots.value.indexOf(login) + 1}"] .chat-trigger`)?.focus())
}
function receiveElsewhere(event: Event) {
  chat.held((event as CustomEvent<string[]>).detail)
}
const zoomChat = ref(false)
function showPins() {
  const docked = chatHidden.value || (zoomed.value && !zoomChat.value) ? '' : chatLogin.value
  window.casterPinView?.(document.hidden ? '' : docked)
}
watch([chatLogin, chatHidden, zoomed, zoomChat], showPins)
watch([zoomed, chatHidden, () => !!chatLogin.value], () => {
  if (!zoomed.value || chatHidden.value || !chatLogin.value) zoomChat.value = false
}, {flush:'sync'})
function focusChatStream(login: string) {
  cancelFollows()
  if (!preferences.value.auto_open_chat || running.value) return
  if (focusedId.value !== undefined && focus.value?.login === login) {
    chooseAudioSlot(positions.value[focusedId.value])
    return
  }
  const index = slots.value.indexOf(login)
  if (index >= 0 && index < layout.value) chooseAudioSlot(index + 1)
}
function openStreamChats(logins: string[], mode: 'added' | 'droppedGroup' | 'clicked' | 'background' = 'added', replacingEditor = false) {
  if (!preferences.value.auto_open_chat) return
  const keepSelection = mode === 'background' || (mode !== 'clicked' && !replacingEditor && editingChat())
  const {selected, full} = chat.open(logins, keepSelection, mode === 'droppedGroup')
  if ((selected || keepSelection) && mode !== 'background') {
    chatHidden.value = false
    if (mode === 'clicked' && zoomed.value) zoomChat.value = true
  }
  if (full) notify(t('You can open up to 64 chats at once.'))
  return selected
}
function followAddedStreams(additions: {index:number; login:string}[], mode: 'added' | 'droppedGroup' = 'added', replacingEditor = false) {
  cancelFollows()
  if (!preferences.value.auto_open_chat || !additions.length) return
  const selected = openStreamChats(additions.map(entry => entry.login), mode, replacingEditor)
  const target = mode === 'droppedGroup' ? additions.at(-1) : additions.find(entry => entry.login === selected)
  if (target) focusAddedSlot(target.index + 1)
}
function openChat(slot: number) {
  cancelFollows()
  const login = slots.value[slot - 1]
  if (!login) return
  const wasDetached = chat.detachedRooms.value.has(login)
  if (!chat.dock(login)) return notify(t('You can open up to 64 chats at once.'))
  chatHidden.value = false
  chat.show(login)
  nextTick(() => (wasDetached ? popoutButton.value : closeButton.value)?.focus())
}
function restoreChat() {
  chat.request()
}
function resetChat() {
  resetNotifications()
  patrol.stop()
  clearChat()
}
function clearChat() {
  cancelFollows()
  clearRaids()
  pendingStreamClosures.clear()
  chat.clear()
}
function receiveChat(event: Event) {
  chat.restore((event as CustomEvent<OpenRooms>).detail)
  void nextTick(recoverRaids)
}
watch([tabs,chatLogin,chat.detachedRooms],chat.report,{deep:true})
function chatResult(event: Event) {
  chat.result((event as CustomEvent).detail)
}
function externalChat() {
  cancelFollows()
  chat.popOut()
}
const allLocked = computed(() => slots.value.slice(0,layout.value).every((_,i) => locks.value.has(i + 1)))
const lockedLayoutFull = computed(() => layoutLocked.value && !vacantSlot(occupiedSlots.value, layout.value, locks.value, clipSlot.value, true))
const activeCount = computed(() => occupiedSlots.value.slice(0,layout.value).filter(Boolean).length)
let streamClosureId = 0
const pendingStreamClosures = new Map<number, (replacingEditor: boolean) => void>()
function retireStreamChat(login: string, after?: (replacingEditor: boolean) => void) {
  if (!login || !preferences.value.auto_open_chat || slots.value.includes(login)) {
    after?.(false)
    return
  }
  if (!account || !window.casterStreamRemoved || guest.value) {
    const replacingEditor = closeRemovedChat(login)
    after?.(replacingEditor)
    return
  }
  const owner = account
  const id = ++streamClosureId
  if (after) pendingStreamClosures.set(id, after)
  void nextTick(() => {
    if (account === owner) window.casterStreamRemoved?.(login, owner, id)
  })
}
function closeRemovedChat(login: string) {
  const editing = chatLogin.value === login && editingChat()
  chat.close(login)
  return editing && chatLogin.value !== login
}
function streamChatRetired(event: Event) {
  const {owner, login, id} = (event as CustomEvent<{owner:string; login?:string; id?:number}>).detail
  if (owner !== account) return
  const replacingEditor = !!login && preferences.value.auto_open_chat && !slots.value.includes(login) && closeRemovedChat(login)
  if (id === undefined) return
  const after = pendingStreamClosures.get(id)
  pendingStreamClosures.delete(id)
  after?.(replacingEditor)
}
function toggleLock(slot:number) {
  if (refuseEdit()) return
  const frame = frameAt(slot)
  if (frame) frame.locked = !frame.locked
  else patrol.toggleLock(slot-1)
}
function closeStream(index: number) {
  if (frameAt(index+1)) return closeFrame(index+1)
  if (clipSlot.value === index + 1) return closeClip()
  if (!slots.value[index]) return
  const previous = setSlot(index, '')
  if (previous) retireStreamChat(previous)
}
function followReplacement(index: number, login: string, previous: string) {
  cancelFollows()
  retireStreamChat(previous, replacingEditor => {
    if (slots.value[index] === login && !running.value) followAddedStreams([{index, login}], 'added', replacingEditor)
  })
}
function clearLayout() {
  cancel()
  closeClip(false)
  for (let i = 0; i < layout.value; i++) closeStream(i)
}
expanded.value = !initial.sidebarCollapsed
const compact = ref(initial.toolbarCollapsed)
const toolbar = useTemplateRef<HTMLElement>('toolbar')
const vPaneResize = usePaneWidths(useTemplateRef<HTMLElement>('workspace'))
const view = useTemplateRef<HTMLElement>('view')
const toolbarShown = ref(false)
const toolbarKeyboard = ref(false)
const toolbarDrag = ref(false)
const toolbarHeight = ref(0)
let toolbarTimer: number | undefined
let toolbarOpening = false
let toolbarDragTimer: number | undefined

watch(toolbar, (element, _, cleanup) => {
  if (!element) return
  const observer = new ResizeObserver(() => { toolbarHeight.value = element.offsetHeight })
  observer.observe(element)
  cleanup(() => observer.disconnect())
})
function revealToolbar() {
  toolbarOpening = false
  clearTimeout(toolbarTimer)
  toolbarTimer = undefined
  if (compact.value && !zoomed.value && !document.fullscreenElement && !toolbarDrag.value && !resizingPane.value) toolbarShown.value = true
}
function hideToolbar() {
  if (!compact.value) return
  toolbarOpening = false
  clearTimeout(toolbarTimer)
  toolbarTimer = window.setTimeout(() => {
    toolbarTimer = undefined
    if (!compact.value || toolbar.value?.matches(':hover') || view.value?.querySelector('.raid-invitations:hover')) return
    toolbarShown.value = false
    if (!toolbarKeyboard.value && !view.value?.querySelector('dialog[open], #notifications, #whispers, .wall-toolbar .master-panel, .wall-name input')) {
      const focused = document.activeElement
      if (focused instanceof HTMLElement && (toolbar.value?.contains(focused) || focused.matches('.layout-handle'))) focused.blur()
    }
  }, 350)
}
function trackToolbarEdge(event: PointerEvent) {
  if (!compact.value || resizingPane.value || event.pointerType === 'touch' || event.buttons) return
  const atEdge = !(event.target as Element).closest('.raid-invitations, .pane-resize') && event.clientY < (view.value?.getBoundingClientRect().top ?? 0) + 6
  if (toolbarShown.value) {
    if (!atEdge && !toolbar.value?.contains(event.target as Node) && toolbarTimer === undefined) hideToolbar()
  } else if (!atEdge) cancelToolbarReveal()
  else if (!toolbarOpening) {
    clearTimeout(toolbarTimer)
    toolbarOpening = true
    toolbarTimer = window.setTimeout(revealToolbar, 120)
  }
}
function leaveToolbarEdge() {
  if (toolbarShown.value) hideToolbar()
  else cancelToolbarReveal()
}
function cancelToolbarReveal() {
  if (toolbarShown.value || !toolbarOpening) return
  toolbarOpening = false
  clearTimeout(toolbarTimer)
  toolbarTimer = undefined
}
function toggleToolbar(event?: MouseEvent) {
  cancel()
  compact.value = !compact.value
  if (compact.value && event?.detail) (event.currentTarget as HTMLElement).blur()
}
watch(compact, () => {
  toolbarShown.value = false
  cancelToolbarReveal()
})
function suspendToolbar() {
  toolbarDrag.value = true
  toolbarShown.value = false
  cancelToolbarReveal()
  clearTimeout(toolbarDragTimer)
  toolbarDragTimer = window.setTimeout(resumeToolbar, 450)
}
function resumeToolbar() {
  clearTimeout(toolbarDragTimer)
  toolbarDrag.value = false
}
const toolbarDragEvents = new AbortController()
onMounted(() => {
  const options = {capture:true, signal:toolbarDragEvents.signal}
  window.addEventListener('pointerdown', event => {
    if (event.target instanceof Element && event.target.closest('.pane-resize')) return
    toolbarKeyboard.value = false
    if (toolbar.value?.contains(event.target as Node)) revealToolbar()
  }, options)
  window.addEventListener('keydown', event => {
    if (event.key === 'Tab') toolbarKeyboard.value = true
  }, options)
  window.addEventListener('dragenter', suspendToolbar, options)
  window.addEventListener('dragover', suspendToolbar, options)
  window.addEventListener('dragend', resumeToolbar, options)
  window.addEventListener('drop', resumeToolbar, options)
})
onBeforeUnmount(() => {
  toolbarDragEvents.abort()
  clearTimeout(toolbarTimer)
  clearTimeout(toolbarDragTimer)
})
const raids = useRaids({slots, locks, layout, manual, running, changedAt, beforeRaid: patrol.beforeRaid, place: patrol.followRaid}, {
  mode: () => playerPreferences.value.raid,
  restored: chat.restored,
  chat: chat.follow,
  answer: (id, answer) => window.casterRaid?.(id, answer),
  notify, remove, clearPersonal: () => host.notices.clearPersonal?.(),
  text: raidText,
  lockedText: raid => t('{a} raided {b}. The channel is locked, so it was not followed.', { a: channelTitle(raid.from), b: raid.name || channelTitle(raid.to) }),
  limit: kind => kind === 'capacity' ? t('Twitch limits prevent raid tracking for some channels.')
    : t('Raid tracking is temporarily limited. Retrying automatically.'),
  valid: login => parseChannel('https://www.twitch.tv/'+login) === login,
  once: onceStatus,
})
const { invitations } = raids
function dismiss(...args: Parameters<typeof raids.dismiss>) {
  if (!refuseEdit()) raids.dismiss(...args)
}
const clearRaids = raids.clear
const resetNotifications = raids.reset
function raidText(raid:Raid) {
  return t('{a} raided {b}', { a: channelTitle(raid.from), b: raid.name || channelTitle(raid.to) })
}
function receiveRaid(event:Event) {
  const raid = (event as CustomEvent<Raid | RaidLimit | RaidWithdrawal>).detail
  if ('withdraw' in raid || 'limit' in raid || raid.asked) return raids.receive(raid)
  afterWrite({raid, owner:account})
}
const raidRecovery = 'cw-raid-recovery-' + wallNumber
function reloadWrite() {
  const follows = pendingWrite?.hostChanges.flatMap(change => {
    if (!('raid' in change) || change.owner !== account) return []
    const {raid} = change
    const index = slots.value.findIndex((login, i) => i < layout.value && login === raid.from &&
      !locks.value.has(i + 1) && changedAt[i] <= Date.parse(raid.timestamp))
    return index < 0 ? [] : [{raid, index}]
  })
  if (follows?.length) {
    try { sessionStorage.setItem(raidRecovery, JSON.stringify({owner:account, follows})) } catch {}
  }
  window.location.reload()
}
function recoverRaids() {
  if (!ready.value || !chat.restored() || guest.value) return
  try {
    const raw = sessionStorage.getItem(raidRecovery)
    if (!raw) return
    const {owner, follows} = JSON.parse(raw) as {owner:string|null; follows:{raid:Raid; index:number}[]}
    if (owner && !account) return
    sessionStorage.removeItem(raidRecovery)
    if (owner !== account) return
    for (const {raid, index} of follows) {
      const at = Date.parse(raid.timestamp)
      if (slots.value[index] !== raid.from || changedAt[index] !== restoredAt ||
          !Number.isFinite(at) || Math.abs(Date.now() - at) > 60000) continue
      changedAt[index] = at
      afterWrite({raid, owner})
    }
  } catch {}
}
const wallElement = useTemplateRef<HTMLElement>('wallElement')
function tileRects() {
  const rects = new Map<number, DOMRect>()
  wallElement.value?.querySelectorAll<HTMLElement>('.tile[data-slot]').forEach(tile => {
    rects.set(Number(tile.dataset.slot), tile.getBoundingClientRect())
  })
  return rects
}
let beforeZoom: Map<number, DOMRect> | undefined
watch(zoomed, tile => {
  beforeZoom = tile ? tileRects() : undefined
  window.casterAccount?.(tile ? 'wallzoomin' : 'wallzoomout')
}, {flush:'sync'})
function reportFullscreen() {
  window.casterAccount?.(document.fullscreenElement ? 'wallfullscreenon' : 'wallfullscreenoff')
}
function selectStream(slot: number, userSelection = false) {
  if (running.value || !Number.isInteger(slot) || slot < 1 || slot > layout.value) return
  const login = slots.value[slot - 1]
  if (!login) return
  cancelFollows()
  const waitingForPlayback = pendingAddedAudio.value && focusedId.value === positions.value.indexOf(slot)
  if (userSelection || (playerPreferences.value.audio_follows_selection && !waitingForPlayback)) chooseAudioSlot(slot, userSelection ? 'user' : 'command')
  else focusSlot(slot)
  openStreamChats([login], 'clicked')
}
let navigatingFromBlank = false
function navigationBlocked() {
  return running.value || shortcutBlocked()
}
function shortcutBlocked() {
  return grabbing.value || drawerOpen?.value || document.fullscreenElement ||
    document.querySelector('dialog[open], .tile-menu, [role=menu]')
}
function resumeNavigation(event: MouseEvent) {
  const target = event.target
  if (event.defaultPrevented || event.button !== 0 || !(target instanceof HTMLElement)) return
  if (!target.matches('.workspace, .view, .wall-toolbar, .wall-toolbar > nav, .wall-toolbar > p, .wall-row, .wall, #channels, #channel-content, .channel-list, .brand, .account-panel') ||
      navigationBlocked()) return
  navigatingFromBlank = true
  wallElement.value?.focus({preventScroll:true})
}
const hintSettings = {
  mute:{label:msg('Mute all'), icon:VolumeX, enabled:() => wallMuted.value},
  toolbar:{label:msg('Pin layout bar'), icon:PanelTopOpen, enabled:() => !compact.value},
  solo:{label:shortcutLabels.solo, icon:Volume2, enabled:() => playerPreferences.value.audio_follows_selection},
  enlarge:{label:shortcutLabels.enlarge, icon:Maximize2, enabled:() => playerPreferences.value.enlarge_selected_slot},
  follow:{label:shortcutLabels.follow, icon:MessageSquare, enabled:() => preferences.value.auto_open_chat},
}
type Hint = {action:keyof typeof hintSettings; enabled:boolean} | {action:'volume'; level:number}
const shortcutHint = ref<Hint>()
const hintVisible = ref(false)
const hintElement = useTemplateRef<HTMLElement>('hintElement')
const hintAnnouncement = ref<{id:number; text:string}>()
const hintLabel = computed(() => shortcutHint.value && shortcutHint.value.action !== 'volume' ? t(hintSettings[shortcutHint.value.action].label) : '')
const hintValue = computed(() => shortcutHint.value ? hintText(shortcutHint.value) : '')
const hintIcon = computed(() => shortcutHint.value && (shortcutHint.value.action === 'volume' ? Volume2 : hintSettings[shortcutHint.value.action].icon))
let hintTimer: number | undefined
let hintFrame: number | undefined
let requestSequence = Date.now() * 1000
let displayedRequest = 0
let adjustingToolbar = false
const pendingHints = new Map<Hint['action'], {id:number; hint:Hint}>()
const composing = ref(false)

function hintText(hint:Hint) {
  if (hint.action === 'volume') return hint.level + '%'
  const [on, off] = t('On / Off').split(' / ')
  return hint.enabled ? on : off
}
function placeHint() {
  const card = hintElement.value
  const zoom = zoomed.value
  const area = zoom ?? wallElement.value
  if (!card || !area) return
  const bounds = area.getBoundingClientRect()
  const left = bounds.x + bounds.width / 2
  card.style.maxWidth = Math.max(0, bounds.width - 16) + 'px'
  const width = card.offsetWidth
  const height = card.offsetHeight
  let top = bounds.top + 8
  const notices = view.value?.querySelectorAll<HTMLElement>('.wall-toolbar, .raid-invitations, .wall-toast, .whisper-toast, .master-panel, .player-unmute, #notifications, #whispers')
  const overlays = [...Array.from(notices ?? []), ...Array.from(document.querySelectorAll<HTMLElement>('.app-notice'))]
    .flatMap(notice => {
      if (zoom && notice.matches('.wall-toolbar')) return []
      const box = notice.getBoundingClientRect()
      if (!box.width || !box.height || box.left >= left + width / 2 || box.right <= left - width / 2) return []
      const style = getComputedStyle(notice)
      return Number(style.opacity) > 0 && style.visibility === 'visible' ? [box] : []
    }).sort((a,b) => a.top - b.top)
  for (const box of overlays) {
    if (box.top < top + height + 8 && box.bottom > top - 8) top = box.bottom + 8
  }
  card.style.left = (zoom ? left : bounds.width / 2) + 'px'
  card.style.top = (zoom ? top : top - bounds.top) + 'px'
  card.style.visibility = width && top + height <= bounds.bottom ? 'visible' : 'hidden'
  hintFrame = requestAnimationFrame(placeHint)
}
function showHint(hint:Hint, id:number, announce = true) {
  if (id < displayedRequest) return
  displayedRequest = id
  shortcutHint.value = hint
  hintVisible.value = true
  clearTimeout(hintTimer)
  hintTimer = window.setTimeout(() => {
    hintVisible.value = false
    hintAnnouncement.value = undefined
  }, 1500)
  if (announce) {
    const value = hintText(hint)
    hintAnnouncement.value = {id, text:hint.action === 'volume' ? value : t(hintSettings[hint.action].label) + ' ' + value}
  }
}
watch(hintVisible, visible => {
  if (visible) placeHint()
  else {
    cancelAnimationFrame(hintFrame ?? 0)
    hintFrame = undefined
  }
}, {flush:'post'})
function requestHint(hint:Hint) {
  const id = ++requestSequence
  pendingHints.set(hint.action, {id,hint})
  return id
}
function confirmHint(event:Event) {
  const id = (event as CustomEvent<number>).detail
  for (const [action, pending] of pendingHints) {
    if (pending.id !== id) continue
    pendingHints.delete(action)
    const {hint} = pending
    if (hint.action === 'volume' ? hint.level === wallVolume() : hint.enabled === hintSettings[hint.action].enabled()) {
      showHint(hint,id)
    }
    break
  }
}
function persistHint(hint:Hint) {
  if (encodeWall(savedWall()) === lastSaved) showHint(hint,++requestSequence)
  else saveWall(false, 'shortcut', requestHint(hint))
}
onMounted(() => {
  window.addEventListener('cw-shortcut-saved', confirmHint)
  window.addEventListener('keydown', interruptVolumeShortcut, true)
  window.addEventListener('keyup', releaseVolumeShortcut, true)
  window.addEventListener('blur', finishVolumeShortcut)
  window.addEventListener('pointerdown', finishVolumeShortcut, true)
})
onBeforeUnmount(() => {
  finishVolumeShortcut()
  window.removeEventListener('cw-shortcut-saved', confirmHint)
  window.removeEventListener('keydown', interruptVolumeShortcut, true)
  window.removeEventListener('keyup', releaseVolumeShortcut, true)
  window.removeEventListener('blur', finishVolumeShortcut)
  window.removeEventListener('pointerdown', finishVolumeShortcut, true)
  clearTimeout(hintTimer)
  cancelAnimationFrame(hintFrame ?? 0)
})

let volumeShortcut: {code:string; timer:number; checkpoint:number; saved:boolean} | undefined
function wallVolume() {
  return wallMuted.value ? 0 : masterVolume.value
}
function startVolumeShortcut(up:boolean, code:string) {
  finishVolumeShortcut()
  if (pendingWrite) return false
  pendingHints.delete('volume')
  const id = ++requestSequence
  function step() {
    const level = wallVolume()
    const next = wallMuted.value ? (up ? masterVolume.value : 0)
      : up ? Math.min(100, (Math.floor(level / 5) + 1) * 5)
      : Math.max(0, (Math.ceil(level / 5) - 1) * 5)
    if (next !== level) setWallVolume(next)
    showHint({action:'volume',level:next},id,false)
  }
  const timer = window.setTimeout(() => {
    if (!volumeShortcut) return
    step()
    volumeShortcut.timer = window.setInterval(step, 100)
  }, 350)
  const checkpoint = window.setInterval(() => {
    if (!volumeShortcut || encodeWall(savedWall()) === lastSaved) return
    saveWall(false, 'shortcut')
    volumeShortcut.saved = true
  }, 500)
  volumeShortcut = {code,timer,checkpoint,saved:false}
  step()
  return true
}
function finishVolumeShortcut() {
  if (!volumeShortcut) return
  const {timer,checkpoint,saved} = volumeShortcut
  clearTimeout(timer)
  clearInterval(checkpoint)
  volumeShortcut = undefined
  const hint = {action:'volume',level:wallVolume()} as const
  if (saved) saveWall(true, 'shortcut', requestHint(hint))
  else persistHint(hint)
}
function interruptVolumeShortcut(event:KeyboardEvent) {
  if (event.isTrusted && !event.repeat && event.key === 'Shift') finishVolumeShortcut()
}
function releaseVolumeShortcut(event:KeyboardEvent) {
  if (event.isTrusted && (volumeShortcut?.code === event.code || event.key === 'Shift')) finishVolumeShortcut()
}
function wallAction(action:ShortcutAction) {
  if (zoomed.value && action === 'chat') return false
  switch (action) {
    case 'mute':
      if (pendingWrite) return false
      toggleWallMute()
      persistHint({action,enabled:wallMuted.value})
      return true
    case 'zoom': {
      const slot = focusedId.value === undefined ? 0 : positions.value[focusedId.value]
      if (running.value || candidate.value || !slot || !slots.value[slot - 1]) return false
      const tile = wallElement.value?.querySelector(`.tile[data-slot="${slot}"]`)
      if (!tile || tile.matches('.editing')) return false
      cancelFollows()
      clearTimeout(enlargeClickTimer)
      zoomRequest.value = {slot,toggle:true}
      return true
    }
    case 'chat':
      if (!chatLogin.value) return false
      toggleChat()
      return true
    case 'toolbar':
      if (pendingWrite) return false
      adjustingToolbar = true
      toggleToolbar()
      adjustingToolbar = false
      persistHint({action,enabled:!compact.value})
      return true
    case 'solo':
    case 'enlarge': {
      if (!playerAvailable.value || (action === 'enlarge' && running.value)) return false
      const field = action === 'solo' ? 'audio_follows_selection' : 'enlarge_selected_slot'
      const id = requestHint({action,enabled:!playerPreferences.value[field]})
      toggleSelectionPreference(field,id)
      return true
    }
    case 'follow':
      if (!chatPreferencesReady.value) return false
      preferences.value.auto_open_chat = !preferences.value.auto_open_chat
      savePreferences(requestHint({action,enabled:preferences.value.auto_open_chat}))
      return true
    default:
      return false
  }
}
const shortcutActions = Object.keys(shortcutLabels) as ShortcutAction[]
const handledChords = new Map<string, Chord>()
function navigateWall(event: KeyboardEvent) {
  if (!event.repeat) handledChords.delete(event.code)
  if (event.defaultPrevented || !event.isTrusted || composing.value || composingKey(event) || shortcutBlocked()) return
  const target = event.target
  if (!(target instanceof HTMLElement) || target !== document.activeElement || !wallElement.value?.contains(target) ||
      (target !== wallElement.value && !target.matches('.tile h2, .tile video')) ||
      event.composedPath().some(node => node instanceof HTMLElement && (node.isContentEditable ||
        node.matches('input, textarea, select, button, a[href], [role="textbox"], [role="combobox"], [role="slider"], #chat-pane')))) return
  if (event.key === 'Enter' || event.key === 'Escape') {
    if (event.ctrlKey || event.metaKey || event.altKey || event.shiftKey || running.value) return
    const slot = candidate.value
    if (!slot) return
    event.preventDefault()
    event.stopPropagation()
    candidate.value = undefined
    if (event.key === 'Enter') {
      markChange('shortcut')
      selectStream(enlargeSelection(slot), true)
      wallElement.value?.focus({preventScroll:true})
    }
    return
  }
  if (event.getModifierState('AltGraph')) return
  const chord = chordFor(event)
  if (eventChordProblem(chord,event)) return
  const action = shortcutActions.find(action => sameChord(wallBinding(action),chord))
  if (!action) return
  if (!(action in directions)) {
    const volume = action === 'volumeUp' || action === 'volumeDown'
    if (!event.repeat && !volume) finishVolumeShortcut()
    if (event.repeat ? sameChord(handledChords.get(event.code) ?? null,chord)
      : volume ? startVolumeShortcut(action === 'volumeUp',event.code) : wallAction(action)) {
      handledChords.set(event.code,chord)
      event.preventDefault()
      event.stopPropagation()
    }
    return
  }
  if (running.value) return
  const direction = directions[action as keyof typeof directions]
  const focused = focusedId.value
  const targetSlot = Number(target.closest<HTMLElement>('.tile[data-slot]')?.dataset.slot)
  const originSlot = candidateNavigation.value ? candidate.value ?? (focused === undefined ? 0 : positions.value[focused])
    : (largerGrid.value && targetSlot !== clipSlot.value ? targetSlot : 0) ||
    (focused === undefined ? 0 : positions.value[focused])
  if (!originSlot && (target !== wallElement.value || !navigatingFromBlank)) return
  const slot = !originSlot ? slots.value.slice(0,layout.value).findIndex(Boolean) + 1
    : adjacentSlot(beforeZoom ?? tileRects(), slots.value, originSlot, direction)
  if (!slot) return
  event.preventDefault()
  event.stopPropagation()
  if (candidateNavigation.value) {
    clearTimeout(enlargeClickTimer)
    cancelFollows()
    candidate.value = slot
    return
  }
  markChange('shortcut')
  selectStream(slot, true)
  if (target.matches('h2')) wallElement.value?.querySelector<HTMLElement>(`[data-slot="${slot}"] h2`)?.focus({preventScroll:true})
}
const wallSize = ref({ width: 0, height: 0 })
watch(wallElement, (element, _, cleanup) => {
  if (!element) return
  const observer = new ResizeObserver(([entry]) => {
    const {width, height} = entry.contentRect
    wallSize.value = {width, height}
  })
  observer.observe(element)
  cleanup(() => observer.disconnect())
})
const smallerLayout = computed(() => {
  const wall = wallElement.value
  if (!wall || layoutLocked.value) return undefined
  const gap = parseFloat(getComputedStyle(wall).columnGap) || 0
  const {width, height} = wallSize.value
  return layouts.slice().reverse().find(count => {
    if (count >= layout.value || [3, 6, 8].includes(count)) return false
    const cols = columns[layouts.indexOf(count)]
    const rows = Math.ceil(count / cols)
    const chrome = 30
    return (width - (cols - 1) * gap) / cols >= 402
      && (height - (rows - 1) * gap) / rows >= 302 + chrome
  })
})
const pausedPlayers = new Map<number, string>()
function suspendPlayer(id: number, login: string, paused: boolean) {
  if (paused && !running.value && positions.value[id] > layout.value) pausedPlayers.set(id, login)
  else pausedPlayers.delete(id)
}
function notifyHiddenLock(size: number) {
  if (!running.value && [...locks.value].some(slot => slot > size && slot <= layout.value)) {
    notify(t('A locked channel is hidden by the smaller layout.'))
  }
}
function toggleLayoutLock() {
  if (refuseEdit() || leasedPlacement.value) return
  if (clip.value) clip.value.restore = undefined
  layoutLocked.value = !layoutLocked.value
  saveWall()
}
function resizeWall(size: number) {
  if (layoutLocked.value || refuseEdit()) return
  notifyHiddenLock(size)
  const from = audioSlot.value
  const id = from && positions.value.indexOf(from)
  if (patrol.resize(size,frames.value.size ? occupiedSlots.value : slots.value,locks.value)) saveWall()
  if (from && id !== undefined && id >= 0) {
    const to = positions.value[id]
    if (to !== from || to > size) moveAudioFocus(from, to <= size ? to : 0)
  }
}
function reduceLayout() {
  if (smallerLayout.value) resizeWall(smallerLayout.value)
}
function exitCompact(event: KeyboardEvent) {
  if (event.key === 'Escape' && !event.defaultPrevented && !document.querySelector('dialog[open]') && !document.fullscreenElement) {
    if (candidate.value) {
      clearCandidate()
      return
    }
    markChange('shortcut')
    compact.value = false
  }
}
function hydrate() {
  if (ready.value) return reportSlots()
  if (window.casterInitialWall === undefined) return
  const saved = restore(window.casterInitialWall)
  lastAudio = savedAudio = snapshotAudio(saved.channelAudio)
  layoutLocked.value = saved.layoutLocked
  patrol.hydrate(saved)
  restoredAt = changedAt[0]
  void nextTick(recoverRaids)
  expanded.value = !saved.sidebarCollapsed
  compact.value = saved.toolbarCollapsed
  chatHidden.value = saved.chatHidden
  lastSaved = encodeWall(savedWall())
  lastVisible = saved.slots.slice(0,saved.layout).join(',')
  ready.value = true
  if (saved.legacyLargerSlot) migrateLargerSlot(saved)
  else reportSlots()
}
function migrateLargerSlot(wall: ReturnType<typeof restore>) {
  const from = audioSlot.value
  if (from && wall.movedLargerSlot && from <= wall.movedLargerSlot) {
    const to = from === wall.movedLargerSlot ? 1 : from + 1
    focusSlot(to)
    moveAudioFocus(from, to)
  }
  saveWall(true)
}
function reportSlots() {
  if (!desktop || leasedPlacement.value || pendingWrite) return
  window.casterSaveWall?.(null, slots.value.slice(0,layout.value), running.value, wallPlayback(tiles.value))
}
function playerMenu(event: Event) {
  const {x, y, login} = (event as CustomEvent).detail
  const frame = document.elementFromPoint(x / devicePixelRatio, y / devicePixelRatio)
  if (frame instanceof HTMLIFrameElement && new URL(frame.src).searchParams.get('channel') === login) {
    frame.closest('.tile')?.dispatchEvent(new MouseEvent('contextmenu', {cancelable: true, clientX: x / devicePixelRatio, clientY: y / devicePixelRatio}))
  }
}
const pendingChats: {slot:number; login:string; background:boolean; zoom?:HTMLElement}[] = []
let clickedFrame: HTMLIFrameElement | undefined
let followChangedAt = 0
let followTimer: ReturnType<typeof setTimeout> | undefined
function cancelFollows() {
  clearTimeout(followTimer)
  pendingChats.length = 0
  clickedFrame = undefined
}
watch(() => preferences.value.auto_open_chat, () => {
  followChangedAt = performance.timeOrigin + performance.now()
  cancelFollows()
}, {flush:'sync'})
watch([zoomed, running, guest, layout, chatHidden, () => playerPreferences.value.native], cancelFollows, {flush:'sync'})
onBeforeUnmount(cancelFollows)
async function followClicks(heading?: string) {
  clearTimeout(followTimer)
  const frameActive = !clickedFrame || document.activeElement === clickedFrame
  if (clickedFrame && frameActive) wallElement.value?.focus({preventScroll:true})
  clickedFrame = undefined
  for (const {slot, login, background, zoom} of pendingChats.splice(0)) {
    if (zoomed.value !== zoom || slot > layout.value || slots.value[slot - 1] !== login) continue
    if (zoom) {
      if (!frameActive || !zoom.isConnected || !preferences.value.auto_open_chat) continue
      if (zoomChat.value && chatLogin.value === login) {
        chatHidden.value = true
        continue
      }
    }
    openStreamChats([login], background ? 'background' : 'clicked')
    await nextTick()
  }
  if (heading) openStreamChats([heading], 'clicked')
}
function videoClick(slot: number, count: number, tile: HTMLElement, frame?: HTMLIFrameElement) {
  if (slot && slot === clipSlot.value) {
    const wasZoomed = zoomed.value === tile
    if (count % 2 === 0) zoomed.value = wasZoomed ? undefined : tile
    return
  }
  const background = !!frame && document.activeElement !== frame
  if (zoomed.value && zoomed.value !== tile) return
  if (running.value && count % 2) {
    choosePatrolAudio(slot)
    if (playerPreferences.value.audio_follows_selection) return
  }
  if (count % 2 === 0) {
    if (background || running.value || document.fullscreenElement) return
    cancelFollows()
    selectTile(slot)
    zoomed.value = zoomed.value ? undefined : tile
    return
  }
  if (!background) {
    clickedFrame = frame
    selectTile(slot, !frame)
  }
  if (zoomed.value) {
    if (background) return
    pendingChats.length = 0
  }
  if (preferences.value.auto_open_chat) pendingChats.push({slot, login:slots.value[slot - 1], background, zoom:zoomed.value})
  if (clickedFrame || pendingChats.length) {
    clearTimeout(followTimer)
    followTimer = setTimeout(followClicks, 500)
  }
  if (!frame && !background) queueClickEnlargement(slot, count)
}
function frameAction(event: MessageEvent) {
  if (event.origin !== 'https://player.twitch.tv' || !event.isTrusted) return
  if (event.data?.type === 'cw-player-escape') {
    if (clickedFrame && clickedFrame.contentWindow === event.source && document.activeElement === clickedFrame &&
        zoomed.value?.contains(clickedFrame) && !document.fullscreenElement && !document.querySelector('dialog[open]')) {
      zoomed.value = undefined
      wallElement.value?.focus({preventScroll:true})
    }
    return
  }
  const follow = event.data?.type === 'cw-player-select'
  const dragging = event.data?.type === 'cw-player-drag'
  if (!follow && !dragging && event.data?.type !== 'cw-player-context') return
  const { x, y } = event.data
  if (!Number.isFinite(x) || !Number.isFinite(y)) return
  const frames = document.querySelectorAll<HTMLIFrameElement>('.tile iframe')
  for (const frame of Array.from(frames)) {
    if (frame.contentWindow !== event.source) continue
    const rect = frame.getBoundingClientRect()
    if (x < 0 || y < 0 || x >= rect.width || y >= rect.height) return
    const clientX = rect.left + x
    const clientY = rect.top + y
    if (document.elementFromPoint(clientX, clientY) !== frame) return
    if (dragging) {
      if (new URL(frame.src).searchParams.get('channel') === event.data.login) previewLink(frame)
      return
    }
    if (follow) {
      if (frame.closest('.editing')) return
      const active = document.activeElement
      if (active !== wallElement.value && !active?.matches('.tile iframe, .tile h2')) return
      const tile = frame.closest<HTMLElement>('[data-slot]')
      const {count, clickedAt} = event.data
      if (!tile || !Number.isSafeInteger(count) || count < 1) return
      if (count % 2 && (!Number.isFinite(clickedAt) || clickedAt < followChangedAt)) return
      const slot = Number(tile.dataset.slot)
      const login = slots.value[slot - 1]
      if (login && event.data.login === login && new URL(frame.src).searchParams.get('channel') === login) {
        videoClick(slot, count, tile, frame)
      }
    } else frame.closest('.tile')?.dispatchEvent(new MouseEvent('contextmenu', { cancelable: true, clientX, clientY }))
    return
  }
}
function renameError() {
  void notify(t('Could not rename the stream wall.'))
}
function saveError(event?:Event) {
  const id = (event as CustomEvent<number | null> | undefined)?.detail
  for (const [action, pending] of pendingHints) {
    if (pending.id !== id) continue
    pendingHints.delete(action)
    if (action === 'volume' && shortcutHint.value?.action === 'volume' && !volumeShortcut) hintVisible.value = false
    break
  }
  lastSaved = ''
  lastAudio = savedAudio
  pendingAudio.clear()
  void notify(t('Could not save the stream wall.'))
}
function proposedPlacement(index:number, login:string, size:number) {
  const state = savedWall()
  state.layout = size
  state.urls[index] = channelUrl(login)
  if (state.manual) state.manual[index] = ''
  const visible = slots.value.slice(0,size)
  visible[index] = login
  return {state, visible}
}
function receiveMoveResult(event: Event) {
  const {token, undo} = (event as CustomEvent<{token:string; undo:boolean}>).detail
  if (!pendingWrite || !('token' in pendingWrite) || pendingWrite.token !== token) return
  const {index, login, layout:size, submitted} = pendingWrite
  finishWrite(() => {
    if (undo) return
    markChange('other_window')
    layout.value = size
    placeStream(index, login)
    lastSaved = submitted
    lastVisible = slots.value.slice(0,size).join(',')
    reportSlots()
    if (playerPreferences.value.audio_follows_selection) focusAddedSlot(index + 1)
  })
}
function receiveMovePlace(event: Event) {
  const { token, slot, login } = (event as CustomEvent<{token:string;slot:number;login:string}>).detail
  const reject = () => window.casterMoveSlot?.({phase:'reject', token})
  if (refuseEdit() || grow || !ready.value || running.value || slot > layout.value || locks.value.has(slot) || !window.casterSaveWall) return reject()
  const existing = slots.value.slice(0,layout.value).indexOf(login)
  if (existing >= 0) {
    if (locks.value.has(existing + 1)) return reject()
    if (playerPreferences.value.audio_follows_selection) focusAddedSlot(existing + 1)
    return window.casterMoveSlot?.({phase:'finish',token,slot:existing + 1})
  }
  const target = slot ? {index:slot - 1, layout:layout.value} : choosePosition(login, !layoutLocked.value)
  if (!target) return reject()
  saveWall()
  const {index, layout:size} = target
  const {state, visible} = proposedPlacement(index, login, size)
  beginWrite({token, login, ...target, submitted:encodeWall(state)})
  try {
    window.casterSaveWall(state, visible, false, wallPlayback(tiles.value), undefined, undefined,
      {move:{token,position:index + 1}})
  } catch {
    finishWrite()
    reject()
    saveError()
  }
}
function receiveMoveClear(event: Event) {
  const { slot, login } = (event as CustomEvent<{slot:number;login:string}>).detail
  afterWrite({slot, login})
}
function addDockedChannel(login: string, followChat = true) {
  if (!running.value && !visibleLogins.value.includes(login)) choose(login, followChat)
}
function receiveChatAdd(event: Event) {
  const login = (event as CustomEvent<unknown>).detail
  if (typeof login !== 'string') return
  if (pendingWrite) return notify(t('The wall is busy. Try adding the channel again.'))
  addDockedChannel(login)
  saveWall()
}
function dropChannelAudio(event: Event) {
  const {revision, logins} = (event as CustomEvent<{revision: number; logins: string[]}>).detail
  for (const login of logins) {
    const pending = pendingAudio.get(login)
    if (pending !== undefined && pending <= revision) pendingAudio.delete(login)
  }
}
function receiveChannelAudio(event: Event) {
  const {audio, source, revision} = (event as CustomEvent<{audio: SavedWall['channelAudio']; source: number; revision: number}>).detail
  const own = source === wallNumber
  if (own) {
    for (const [login, pending] of pendingAudio) {
      if (pending <= revision) pendingAudio.delete(login)
    }
    if (revision !== audioRevision) return
  }
  const memory = restore({channelAudio:audio}).channelAudio
  savedAudio = snapshotAudio(memory)
  const baseline = new Map(savedAudio)
  const local = patrol.channelAudio.value
  for (const [login, state] of local) {
    const previous = lastAudio.get(login)
    if (!pendingAudio.has(login) && sameAudio(previous, state)) continue
    memory.set(login, state)
    if (previous) baseline.set(login, previous)
    else baseline.delete(login)
  }
  lastAudio = baseline
  if (running.value) {
    local.clear()
    for (const [login, state] of memory) local.set(login, state)
  } else patrol.channelAudio.value = memory
}
onMounted(() => {
  document.addEventListener('fullscreenchange', reportFullscreen)
  window.addEventListener('cw-channel-audio', receiveChannelAudio)
  window.addEventListener('cw-channel-audio-dropped', dropChannelAudio)
  window.addEventListener('cw-chat-wall-add', receiveChatAdd)
  window.addEventListener('cw-stream-chat-retired', streamChatRetired)
  window.addEventListener('cw-slot-move-place', receiveMovePlace)
  window.addEventListener('cw-slot-move-result', receiveMoveResult)
  window.addEventListener('cw-slot-move-clear', receiveMoveClear)
  window.addEventListener('keydown', exitCompact)
  window.addEventListener('blur', clearCandidate)
  window.addEventListener('cw-wall-titles', receiveTitles)
  receiveTitles()
  window.addEventListener('message', frameAction)
  window.addEventListener('cw-raid', receiveRaid)
  window.addEventListener('cw-chat', chatResult)
  window.addEventListener('cw-chat-logout', resetChat)
  window.addEventListener('cw-restore-chat', receiveChat)
  window.addEventListener('cw-chat-elsewhere', receiveElsewhere)
  document.addEventListener('visibilitychange', showPins)
  window.addEventListener('cw-ready', showPins)
  showPins()
  window.addEventListener('cw-ready', restoreChat)
  window.addEventListener('cw-player-menu', playerMenu)
  window.addEventListener('cw-ready', hydrate)
  window.addEventListener('cw-save-error', saveError)
  window.addEventListener('cw-wall-rename-error', renameError)
  if (ready.value && initial.legacyLargerSlot) migrateLargerSlot(initial)
  else {
    hydrate()
    saveWall()
  }
  restoreChat()
})
onBeforeUnmount(() => {
  document.removeEventListener('fullscreenchange', reportFullscreen)
  raids.stop()
  window.removeEventListener('cw-channel-audio', receiveChannelAudio)
  window.removeEventListener('cw-channel-audio-dropped', dropChannelAudio)
  window.removeEventListener('cw-chat-wall-add', receiveChatAdd)
  window.removeEventListener('cw-stream-chat-retired', streamChatRetired)
  window.removeEventListener('cw-slot-move-place', receiveMovePlace)
  window.removeEventListener('cw-slot-move-result', receiveMoveResult)
  window.removeEventListener('cw-slot-move-clear', receiveMoveClear)
  window.removeEventListener('keydown', exitCompact)
  window.removeEventListener('blur', clearCandidate)
  clearTimeout(enlargeClickTimer)
  window.removeEventListener('cw-wall-titles', receiveTitles)
  window.removeEventListener('message', frameAction)
  window.removeEventListener('cw-raid', receiveRaid)
  window.removeEventListener('cw-chat', chatResult)
  window.removeEventListener('cw-chat-logout', resetChat)
  window.removeEventListener('cw-restore-chat', receiveChat)
  window.removeEventListener('cw-chat-elsewhere', receiveElsewhere)
  document.removeEventListener('visibilitychange', showPins)
  window.removeEventListener('cw-ready', showPins)
  window.removeEventListener('cw-ready', restoreChat)
  window.removeEventListener('cw-player-menu', playerMenu)
  window.removeEventListener('cw-ready', hydrate)
  window.removeEventListener('cw-save-error', saveError)
  window.removeEventListener('cw-wall-rename-error', renameError)
})
let lastPatrol = false
let lastSaved = encodeWall(savedWall())
let lastVisible = initial.slots.slice(0,initial.layout).join(',')
function savedWall(): SavedWall {
  const state = patrol.saved()
  return {...state, layoutLocked:layoutLocked.value || undefined, layout:clip.value?.restore ?? state.layout, masterVolume:masterVolume.value, toolbarCollapsed:compact.value, sidebarCollapsed:!expanded.value, chatHidden:chatHidden.value}
}
function encodeWall(state: SavedWall) {
  return JSON.stringify(desktop ? {...state, channelAudio: undefined} : state)
}
type ChangeSource = { move:{token:string; position:number} } | { swap:{ticket:number; ready?:boolean} } | { placement:{plugin:string; position:number} } | { grow:{plugin:string; position:number; ticket:string} } | 'menu' | 'shortcut' | 'plugin' | 'other_window'
let changeSource: ChangeSource | undefined
function markChange(source: ChangeSource) {
  changeSource = source
  queueMicrotask(() => {
    void nextTick(() => { if (changeSource === source) changeSource = undefined })
  })
}
const {leasedPlacement, displayLayout} = patrol
let grow: {ticket:string; plugin:string; login:string; index:number; layout:number; submitted?:string} | undefined
let growTimer: number | undefined
function saveWall(force = false, source = changeSource, shortcutRequest?:number) {
  if (!ready.value || pendingWrite) return
  const state = savedWall()
  const visible = slots.value.slice(0,layout.value)
  const encoded = encodeWall(state)
  const updates: Record<string, {audio: TileAudio; replace: boolean}> = Object.create(null)
  if (desktop) {
    for (const [login, audio] of patrol.channelAudio.value) {
      const previous = lastAudio.get(login)
      if (!sameAudio(previous, audio)) {
        updates[login] = {audio, replace: !!previous}
      }
    }
  }
  const changedAudio = Object.keys(updates).length > 0
  if (!force && !changedAudio && running.value === lastPatrol && encoded === lastSaved && visible.join(',') === lastVisible) return
  if (leasedPlacement.value) {
    cancelGrow()
    force = true
  }
  try {
    if (desktop) {
      window.casterSaveWall?.(!force && encoded === lastSaved && !changedAudio ? null : state, visible, running.value, wallPlayback(tiles.value), changedAudio ? updates : undefined, changedAudio ? ++audioRevision : undefined, source, shortcutRequest)
      if (changedAudio) {
        Object.keys(updates).forEach(login => pendingAudio.set(login, audioRevision))
        lastAudio = snapshotAudio(patrol.channelAudio.value)
      }
      publishPlaying()
    }
    else {
      localStorage.setItem(storageKey, encoded)
      if (shortcutRequest !== undefined) confirmHint(new CustomEvent('cw-shortcut-saved', {detail:shortcutRequest}))
    }
    lastPatrol = running.value
    lastSaved = encoded
    lastVisible = visible.join(',')
  } catch { saveError(new CustomEvent('cw-save-error', {detail:shortcutRequest})) }
}
watch([layout, patrol.largerSlot, slots, locks, savedSlots, patrol.tileAudio, patrol.channelAudio, masterMuted, masterVolume, groupMuted, groups, seconds, manual, running], () => { if (!volumeShortcut) saveWall() }, {deep:true})
watch([compact, expanded, chatHidden], () => { if (!adjustingToolbar) saveWall() }, {flush:'sync'})
const guestChannels = computed(() => {
  const logins = new Set([...slots.value,...savedSlots.value,...groups.value.flatMap(group => group.urls.map(parseChannel))])
  return [...logins].filter(Boolean).map(login => ({login,name:login,broadcaster_id:login}))
})
function placement(id:string,index:number) {
  if (running.value || !ready.value || index < 0 || index >= layout.value) return
  const live = sidebar?.liveLogins(id)
  if (live) return planGroup(occupiedSlots.value,layout.value,index,live,layoutLocked.value)
}
function addStreams(item: DragItem, dropIndex?: number) {
  if (refuseEdit()) return
  if (running.value) return notify(t('Stop patrol before placing groups or channels.'))
  if (!ready.value || item.type === 'tile') return
  if (dropIndex !== undefined && locks.value.has(dropIndex + 1)) return
  if (allLocked.value) return layoutLocked.value ? layoutRefusal() : notify(t('All stream slots are locked.'))
  const index = dropIndex ?? 0
  const plan = item.type === 'group' ? placement(item.id,index) : planGroup(occupiedSlots.value,layout.value,index,[item.channel.login],layoutLocked.value)
  if (!plan) return
  if (layoutLocked.value && plan.missing) {
    layoutRefusal(item.type === 'group' ? plan.missing : item.channel.login)
    if (!plan.additions.length) return
  }
  if (!layoutLocked.value && plan.missing === 1) return notify(t('The wall holds 64 slots and 1 more is needed. No channel was added.'))
  if (!layoutLocked.value && plan.missing) return notify(t('The wall holds 64 slots and {a} more are needed. No channel was added.', { a: plan.missing }))
  if (!plan.additions.length && !plan.restored.length) return notify(item.type === 'group' ? t('No streams to add. Members are already on the stream wall or offline.') : t('This channel is already on the stream wall.'))
  layout.value = plan.size
  for (const addition of plan.additions) setSlot(addition.index,addition.login)
  followAddedStreams(plan.additions, item.type === 'group' && dropIndex !== undefined ? 'droppedGroup' : 'added')
}
const { grabbing, ghost, position, target, groupTarget, grab, nativeGrab, nativeDragging, cancel } = useChannelDrag(index => locks.value.has(index + 1), (index, item, group, slotOnly) => {
  if (locks.value.has(index + 1)) return
  if (group) {
    if (item.type !== 'tile' || (item.source !== clipSlot.value - 1 && !frameAt(item.source + 1))) sidebar?.drop(group,item)
    return
  }
  if (item.type === 'channel') {
    if (slotOnly && refuseEdit()) return
    const placed = commitLink(() => item.channel.login)
    if (slotOnly && placed) wallElement.value?.focus({preventScroll:true})
    return placed
  }
  if (index < 0) return
  if (item.type === 'group') return addStreams(item,index)
  const { source, login } = item
  if (source === clipSlot.value - 1 || frameAt(source + 1)) {
    if (source !== index && index < layout.value) swapSlots(source, index)
    return
  }
  if (running.value || index >= layout.value || parseChannel('https://www.twitch.tv/' + login) !== login) return
  if (source < layout.value && source !== index && slots.value[source] === login) swapSlots(source, index)
}, (hit, item, slotOnly) => {
  if (hit && item?.type === 'channel') previewLink(hit, true, false, slotOnly)
  else clearLink()
})
function selectTileSurface(slot: number, count: number) {
  if (slot === clipSlot.value) return
  if (running.value) {
    if (count <= 1) choosePatrolAudio(slot)
    return
  }
  if (count <= 1) selectTile(slot)
  if (!count) return
  queueClickEnlargement(slot, count, true)
  if (count % 2 === 0 && canEnlargeSelection(slot)) void followClicks(slots.value[slot - 1])
}
function followHeading(slot: number) {
  if (running.value && playerPreferences.value.audio_follows_selection) return
  if (candidateNavigation.value && canEnlargeSelection(slot)) return
  void followClicks(slots.value[slot - 1])
}
function queueClickEnlargement(slot: number, count: number, heading = false) {
  clearTimeout(enlargeClickTimer)
  if (count % 2 === 0 || !canEnlargeSelection(slot)) return
  const id = positions.value.indexOf(slot)
  const login = slots.value[slot - 1]
  enlargeClickTimer = setTimeout(() => {
    const current = positions.value[id]
    if (focusedId.value !== id || slots.value[current - 1] !== login) return
    if (canEnlargeSelection(current)) resizeLargerSlot(current)
    if (heading) openStreamChats([login], 'clicked')
  }, 500)
}
function selectTile(slot: number, focusWall = true) {
  navigatingFromBlank = false
  chooseAudioSlot(slot)
  if (focusWall && !document.activeElement?.matches('.tile h2')) wallElement.value?.focus({preventScroll:true})
}
const { target: linkTarget, background: linkBackground, paste: pasteLink, preview: previewLink, clear: clearLink, commit: commitLink } = useChannelLinks(wallElement, slot => locks.value.has(slot),
  () => ready.value && !running.value && (!grabbing.value || ghost.value?.type === 'channel') && !drawerOpen?.value,
  (slot, login, url) => {
    if (!login && url && offerFrame(slot,url)) return
    if (!login) return notify(t('Enter a valid Twitch channel URL.'))
    navigatingFromBlank = false
    if (slots.value[slot - 1] !== login) {
      placeStream(slot - 1, login)
      focusAddedSlot(slot)
    } else {
      openStreamChats([login])
      if (positions.value[focusedId.value ?? -1] !== slot) focusAddedSlot(slot)
    }
    if (document.activeElement?.matches('.tile h2, .tile video, .link-paste textarea')) wallElement.value?.focus({preventScroll:true})
  }, () => layoutLocked.value || (!allLocked.value && occupiedSlots.value.includes('')), login => {
    if (!login) return notify(t('Enter a valid Twitch channel URL.'))
    choose(login)
  }, (slot, token) => window.casterMoveSlot?.({phase:'drop',slot,token}))
function positionWallDropLabel(label: HTMLElement) {
  const wall = wallElement.value
  if (!wall) return
  label.classList.remove('wall-drop-footer')
  const bounds = wall.getBoundingClientRect()
  const badge = label.getBoundingClientRect()
  const center = bounds.top + bounds.height / 2
  const half = badge.height / 2
  const blockers = Array.from(wall.querySelectorAll('.tile:not(.parked) :is(.tile-heading, .tile-bar, .player-space button, .add-mark)'), node => node.getBoundingClientRect())
    .filter(rect => rect.height && rect.right > badge.left && rect.left < badge.right)
  const candidates = [center, ...blockers.flatMap(rect => [rect.top - half - 4, rect.bottom + half + 4])]
    .filter(y => y - half >= bounds.top && y + half <= bounds.bottom)
    .sort((a, b) => Math.abs(a - center) - Math.abs(b - center))
  const position = candidates.find(y => blockers.every(rect => y + half <= rect.top || y - half >= rect.bottom))
  label.classList.toggle('wall-drop-footer', position === undefined)
  label.style.top = position === undefined ? '' : position - bounds.top + 'px'
}
const vPlaceWallDrop = { mounted: positionWallDropLabel, updated: positionWallDropLabel }
function placeStream(index: number, login: string) {
  if (refuseEdit()) return
  if (running.value || locks.value.has(index + 1)) return
  if (!login) return closeStream(index)
  const previous = setSlot(index, login)
  if (previous === undefined || previous === login) return
  followReplacement(index, login, previous)
  if (playerPreferences.value.audio_follows_selection && audioSlot.value === index + 1) {
    focusAddedSlot(index + 1)
  }
}
const swapBusy = ref(false)
let busyTimer: number | undefined
function refuseEdit() {
  if (!pendingWrite) return false
  swapBusy.value = true
  clearTimeout(busyTimer)
  busyTimer = window.setTimeout(() => swapBusy.value = false, 1800)
  return true
}
let press: {id:number; blocked:boolean; index:number; login:string} | undefined
function rememberPress(event:PointerEvent) {
  if (!event.isPrimary) return
  const tile = event.target instanceof Element && event.target.closest<HTMLElement>('.tile[data-slot]')
  const index = tile ? Number(tile.dataset.slot) - 1 : -1
  press = {id:event.pointerId, blocked:!!pendingWrite && !outsideWall(event), index, login:slots.value[index]}
}
function cancelPress(event:PointerEvent) {
  if (press?.id === event.pointerId) press = undefined
}
function checkPress(event:MouseEvent) {
  if (!press || !event.detail) return
  if (event instanceof PointerEvent && event.pointerId > 0 && event.pointerId !== press.id) return
  if (press.blocked || (press.index >= 0 && slots.value[press.index] !== press.login)) {
    event.stopImmediatePropagation()
    event.preventDefault()
  }
  press = undefined
}
onMounted(() => {
  window.addEventListener('pointerdown', rememberPress, true)
  window.addEventListener('pointercancel', cancelPress, true)
  window.addEventListener('click', checkPress, true)
})
onBeforeUnmount(() => {
  window.removeEventListener('pointerdown', rememberPress, true)
  window.removeEventListener('pointercancel', cancelPress, true)
  window.removeEventListener('click', checkPress, true)
})
function outsideWall(event:Event) {
  return event.target instanceof Element && !!event.target.closest('#chat-pane, .wall-toast') && !event.target.closest('.chat-channel-avatar')
}
function blockWriteInput(event:Event) {
  if (outsideWall(event) || !refuseEdit()) return
  event.stopImmediatePropagation()
  event.preventDefault()
}
function beginWrite(write:WallWrite) {
  const guard = new AbortController()
  for (const type of ['pointerdown','click','keydown','beforeinput','input','change','paste','dragstart','drop']) {
    window.addEventListener(type, blockWriteInput, {capture:true,signal:guard.signal})
  }
  let timer:number
  if ('ticket' in write) {
    const {ticket} = write
    window.addEventListener('pagehide', () => answerSwap(ticket, false), {signal:guard.signal})
    timer = window.setTimeout(() => {
      if (!pendingWrite || !('ticket' in pendingWrite) || pendingWrite.ticket !== ticket) return
      pendingWrite.timer = window.setTimeout(reloadWrite, 2000)
      answerSwap(ticket)
    }, 1800)
  } else timer = window.setTimeout(reloadWrite, 8000)
  pendingWrite = {...write, guard, timer, hostChanges:[]}
}
function afterWrite(change:HostChange) {
  if (pendingWrite) return pendingWrite.hostChanges.push(change)
  if ('raid' in change) {
    if (change.owner === account) raids.receive(change.raid)
    return
  }
  const {slot, login} = change
  markChange('other_window')
  if (running.value) patrol.clearMovedSlot(slot - 1, login)
  else if (slot > 0 && slots.value[slot - 1] === login) closeStream(slot - 1)
}
function releaseWrite() {
  pendingWrite?.guard.abort()
  clearTimeout(pendingWrite?.timer)
  pendingWrite = undefined
}
function finishWrite(apply?:() => void) {
  const changes = pendingWrite?.hostChanges ?? []
  releaseWrite()
  apply?.()
  for (const change of changes) afterWrite(change)
  saveWall()
}
function prepareSwap(ticket:number, index:number, expected:string) {
  const input = wallElement.value?.querySelector<HTMLInputElement>(`.tile[data-slot="${index + 1}"] input[type=url]`)
  const accepted = ready.value && !running.value && !grow && !pendingWrite &&
    (!input || (input !== document.activeElement && !input.value)) &&
    !grabbing.value && !nativeDragging.value && !document.querySelector('dialog[open], .workspace :active, .tile.editing') &&
    index < layout.value && !frameAt(index + 1) && !locks.value.has(index + 1) && slots.value[index] === expected && savedSlots.value[index] === expected
  if (accepted) {
    saveWall()
    beginWrite({ticket})
  }
  answerSwap(ticket, accepted)
}
function answerSwap(ticket:number, ready?:boolean) {
  window.casterSaveWall?.(null, slots.value.slice(0,layout.value), running.value, wallPlayback(tiles.value),
    undefined, undefined, {swap:{ticket,ready}})
}
onBeforeUnmount(() => {
  clearTimeout(busyTimer)
  if (pendingWrite && 'ticket' in pendingWrite) answerSwap(pendingWrite.ticket, false)
  releaseWrite()
})
function cancelSwap(ticket:number) {
  if (pendingWrite && 'ticket' in pendingWrite && pendingWrite.ticket === ticket) finishWrite()
}
function applyCommittedSwap(ticket:number, index:number, login:string, revision:number, focusAfter:boolean) {
  if (!pendingWrite || !('ticket' in pendingWrite) || pendingWrite.ticket !== ticket || revision <= (window.__cwWallRevision ?? 0)) return
  finishWrite(() => {
    zoomed.value = undefined
    window.__cwWallRevision = revision
    setSlot(index, login, true)
    if (focusAfter && login) focusAddedSlot(index + 1, 'command')
  })
}
function swapSlots(source: number, index: number) {
  if (refuseEdit()) return
  if (running.value || locks.value.has(source + 1) || locks.value.has(index + 1)) return
  const login = slots.value[source]
  const from = positions.value.indexOf(source + 1)
  const to = positions.value.indexOf(index + 1)
  positions.value[from] = index + 1
  positions.value[to] = source + 1
  const level = manual.value[source]
  const other = manual.value[index]
  setSlot(source, slots.value[index],true)
  setSlot(index, login,true)
  manual.value[index] = level
  manual.value[source] = other
  if (audioSlot.value === source + 1) moveAudioFocus(source + 1, index + 1)
  else if (audioSlot.value === index + 1) moveAudioFocus(index + 1, source + 1)
}
function loadPreset(group: Group) {
  if (refuseEdit()) return
  clearCandidate()
  clearTimeout(enlargeClickTimer)
  closeClip(false)
  const wall = restore(group)
  notifyHiddenLock(wall.layout)
  const slot = audioSlot.value
  const previous = new Set(slots.value.filter(Boolean))
  const reserved = new Set(locks.value)
  for (const id of frames.value.keys()) reserved.add(positions.value[id])
  patrol.load(wall,reserved)
  for (const login of previous) retireStreamChat(login)
  if (slot && (slot > layout.value || !slots.value[slot - 1])) moveAudioFocus(slot, 0)
}
const preview = computed(() => ghost.value?.type === 'group' && !locks.value.has(target.value + 1) ? placement(ghost.value.id,target.value) : undefined)
const highlights = computed(() => new Set(preview.value ? [
  ...preview.value.restored,...preview.value.additions.map(entry => entry.index)
] : []))
function grabTile(event: PointerEvent | DragEvent, index: number) {
  const login = slots.value[index]
  if (pendingWrite || running.value || locks.value.has(index + 1)) return event.preventDefault()
  const request = clipSlot.value === index + 1 ? clip.value?.request : undefined
  const item = {type:'tile',login, name:frameAt(index+1)?.title || (request ? request.preview?.title || t('Clip') : channelTitle(login)),
    avatar:request ? undefined : channelAvatar(login),source:index} as const
  if (event instanceof DragEvent) nativeGrab(event,item)
  else grab(event,item)
}
function layoutRefusal(rejected?: string | number, plugin = false) {
  const text = rejected === undefined || allLocked.value ? t('All stream slots are locked.')
    : plugin ? t('The layout is locked. Plugin requests could not add streams.')
    : rejected === 1 ? t('The layout is locked. 1 stream was not added.') : typeof rejected === 'number'
    ? t('The layout is locked. {a} streams were not added.', { a: rejected })
    : t('The layout is locked. No empty slots. Could not add “{a}”.', { a: channelTitle(rejected) })
  void nextTick(() => notify(text, {status:plugin ? pluginLayoutLockStatus : layoutLockStatus}))
}

function choosePosition(login: string, quiet = false, plugin = false) {
  if (running.value) {
    if (!quiet) notify(t('Stop patrol before editing the layout.'))
    return
  }
  if (!ready.value || !login || parseChannel('https://www.twitch.tv/' + login) !== login) return
  if (allLocked.value) {
    if (!quiet) layoutLocked.value ? layoutRefusal(undefined, plugin) : notify(t('All stream slots are locked.'))
    return
  }
  const target = vacantSlot(occupiedSlots.value, layout.value, locks.value, clipSlot.value, layoutLocked.value)
  if (!target) {
    if (!quiet) layoutLocked.value ? layoutRefusal(login, plugin) : notify(t('All 64 slots are in use.'))
    return
  }
  return target
}

function choose(login: string, followChat = true, plugin = false) {
  if (refuseEdit()) return
  const target = choosePosition(login, false, plugin)
  if (!target) return
  layout.value = target.layout
  if (followChat) placeStream(target.index, login)
  else setSlot(target.index, login)
}

function cancelGrow() {
  clearTimeout(growTimer)
  grow = undefined
  leasedPlacement.value = undefined
}
onBeforeUnmount(cancelGrow)
watch([layout, layoutLocked, slots, savedSlots, locks, running], () => {
  if (!grow) return
  const applied = !!leasedPlacement.value
  cancelGrow()
  if (applied) void nextTick(() => saveWall(true))
}, {deep:true, flush:'sync'})

function startPatrol() {
  if (refuseEdit()) return
  cancel()
  const applied = !!leasedPlacement.value
  cancelGrow()
  closeClip()
  saveWall(applied)
  patrol.start()
}

function prepareGrow(login: string, plugin: string, ticket: string) {
  if (pendingWrite || grow || !ready.value || running.value) {
    if (grow?.ticket !== ticket) window.casterConfirmGrow?.('busy:' + ticket)
    return
  }
  if (slots.value.includes(login) || !window.casterSaveWall) return
  const target = choosePosition(login, !layoutLocked.value, true)
  if (!target) {
    if (layoutLocked.value) window.casterConfirmGrow?.('full:' + ticket)
    return
  }
  grow = {login, plugin, ticket, ...target}
  growTimer = window.setTimeout(() => {
    cancelGrow()
    window.casterConfirmGrow?.(ticket)
  }, 5000)
  window.casterConfirmGrow?.(ticket)
}

function approveGrow(ticket: string, plugin: string | null, expires: number | null) {
  if (!grow || grow.ticket !== ticket || leasedPlacement.value) return
  if (plugin !== grow.plugin || !expires || Date.now() >= expires) return cancelGrow()
  clearTimeout(growTimer)
  const placement = grow
  let checks = 0
  function reconcile() {
    if (grow !== placement) return
    if (++checks > 5) {
      cancelGrow()
      window.location.reload()
      return
    }
    growTimer = window.setTimeout(reconcile, 500)
    window.casterConfirmGrow?.(ticket)
  }
  growTimer = window.setTimeout(reconcile, 500)
  leasedPlacement.value = placement
  void nextTick(() => {
    if (grow !== placement) return
    const {index, login, layout} = placement
    const {state, visible} = proposedPlacement(index, login, layout)
    placement.submitted = encodeWall(state)
    try {
      window.casterSaveWall?.(state, visible, false, wallPlayback(tiles.value), undefined, undefined,
        {grow:{plugin,ticket,position:index + 1}})
    } catch {
      cancelGrow()
      saveError()
    }
  })
}

function finishGrow(ticket: string, committed: boolean) {
  if (!grow || grow.ticket !== ticket) return
  const placement = grow
  cancelGrow()
  if (committed && placement.submitted) {
    layout.value = placement.layout
    placeStream(placement.index, placement.login)
    lastSaved = placement.submitted
    lastVisible = slots.value.slice(0,layout.value).join(',')
    reportSlots()
    focusAddedSlot(placement.index + 1, 'command')
  }
  saveWall()
}
useWallCommands({ mark:(plugin, position) => markChange(plugin && position ? {placement:{plugin,position}} : 'plugin'), ready, running, layout, slots, locks, positions, setTileVolume: patrol.setTileVolume, focusedId, resize: resizeWall, select: selectStream,
  choose: login => choose(login, false, true),
  layoutRefusal: (login, user) => { if (layoutLocked.value) layoutRefusal(login, !user) },
  layoutLocked, clipSlot, occupiedSlots,
  makeLarger, restoreLarger,
  prepareGrow, approveGrow, commitGrow: finishGrow,
  refuseEdit, prepareSwap, cancelSwap, replaceSwap: applyCommittedSwap, swap: swapSlots, focusForZoom, focusAdded: slot => focusAddedSlot(slot, 'command'), set: (index, login) => {
    const previous = setSlot(index, login)
    if (login && previous && previous !== login) retireStreamChat(previous)
  } })
const {largerSlot} = patrol
const cols = computed(() => columns[layouts.indexOf(displayLayout.value)])
const canUseLargerSlot = computed(() =>
  supportsLargerSlot(displayLayout.value) && !running.value && playerAvailable.value && playerPreferences.value.native)
const candidateNavigation = computed(() =>
  playerPreferences.value.enlarge_selected_slot && canUseLargerSlot.value && !zoomed.value)
const candidateLogin = computed(() => candidate.value ? slots.value[candidate.value - 1] : '')
watch([displayLayout, candidateNavigation, largerSlot], () => { candidate.value = undefined }, {flush:'sync'})
watch([candidate, candidateLogin], ([slot, login], [previousSlot, previousLogin]) => {
  if (slot && slot === previousSlot && login !== previousLogin) clearCandidate()
}, {flush:'sync'})
watch(() => candidate.value !== undefined, (active, _, cleanup) => {
  if (!active) return
  const observer = new MutationObserver(() => {
    if (navigationBlocked()) clearCandidate()
  })
  observer.observe(document.body, {subtree:true, childList:true, attributes:true, attributeFilter:['open','role']})
  cleanup(() => observer.disconnect())
})
const largerGrid = computed(() => canUseLargerSlot.value && largerSlot.value ? largerSlotLayout(displayLayout.value) : undefined)
provide(largerQualitySlot, computed(() => largerGrid.value ? largerSlot.value : undefined))
watch([layout, running, largerSlot, playerAvailable, () => playerPreferences.value.native, () => clip.value?.restore], () => {
  if (playerAvailable.value && !playerPreferences.value.native) largerSlot.value = undefined
  else if (!running.value && !clip.value?.restore) largerSlot.value = restoreLargerSlot(layout.value, largerSlot.value)
}, {immediate:true})
function toggleLargerSlot(slot: number) {
  if (!canUseLargerSlot.value || zoomed.value || refuseEdit() || slot < 1 || slot > layout.value) return
  markChange('menu')
  resizeLargerSlot(slot)
}
function makeLarger(slot: number) {
  if (!canUseLargerSlot.value || !slots.value[slot - 1]) return
  zoomRequest.value = undefined
  zoomed.value = undefined
  if (document.fullscreenElement) void document.exitFullscreen().catch(() => {})
  if (largerSlot.value !== slot) resizeLargerSlot(slot)
}
function restoreLarger() {
  if (largerSlot.value) resizeLargerSlot(largerSlot.value)
}
function canEnlargeSelection(slot: number) {
  return candidateNavigation.value && slot > 0 && slot <= layout.value && !!slots.value[slot - 1] &&
    !(slot === 1 && largerSlot.value) && !pendingWrite && !grabbing.value && !document.fullscreenElement
}
function enlargeSelection(slot: number) {
  if (!canEnlargeSelection(slot)) return slot
  resizeLargerSlot(slot, false)
  return 1
}
function resizeLargerSlot(slot: number, preserveAudio = true) {
  candidate.value = undefined
  clearTimeout(enlargeClickTimer)
  if (slot > 1) {
    const order = swapWithFirst(slots.value, slot)
    const from = audioSlot.value
    patrol.reorderSlots(order)
    if (preserveAudio && (from === 1 || from === slot)) {
      const pending = pendingAddedAudio.value
      moveAudioFocus(from, order.destination[from - 1] + 1)
      if (pending) pendingAddedAudio.value = {...pending, selection:audioSelection.value}
    }
  }
  largerSlot.value = slot === 1 && largerSlot.value ? undefined : 1
}
const supportedSource =
  ['localhost', '127.0.0.1'].includes(window.location.hostname) && window.location.protocol === 'http:'
const liveChat = ref<InstanceType<typeof LiveChat>>()
const whisperBlocked = computed(() => liveChat.value?.whisperBlocked ?? false)
function openWhisper(login: string, recipient: string) {
  return !guest.value && chatLogin.value === login && (liveChat.value?.openWhisper(login, recipient) ?? false)
}
defineExpose({ grab, session, choose, visibleLogins, identityLogins, guest, chatLogin, openWhisper, whisperBlocked })
const canRenameWall = () => !!window.casterRenameWall

</script>

<template>
<div ref="workspace" class="workspace" @pointerdown.capture="!($event.target as Element).closest('.pane-resize') && !wallElement?.contains($event.target as Node) && clearCandidate()" @click="resumeNavigation" :class="{expanded:showSidebar, compact, dragging: grabbing, bare}">
  <div v-if="swapBusy" class="swap-busy" role="status"><ArrowLeftRight :size="16" aria-hidden="true"/>{{ t('Moving channels. Try your edit again.') }}</div>
  <slot name="sidebar" :session="session" :visibleLogins="visibleLogins" :identityLogins="identityLogins" :guestChannels="guestChannels" :groupTarget="groupTarget" :grabbing="grabbing" :ghost="ghost" :cancel="cancel" :choose="choose" :addStreams="addStreams" :grab="grab" :nativeGrab="nativeGrab"/>
  <div ref="view" class="view" :class="{'toolbar-shown':toolbarShown, 'toolbar-keyboard':toolbarKeyboard, 'toolbar-drag':toolbarDrag || grabbing, 'toolbar-immersive':!!zoomed}"
    :style="{'--wall-toolbar-height':toolbarHeight + 'px'}" @pointermove="trackToolbarEdge" @pointerleave="leaveToolbarEdge">
  <PatrolDrawer ref="drawer" @closed="focusPatrol" v-model:groups="groups" v-model:seconds="seconds" :snapshot="snapshotPreset" :avatar="channelAvatar" :available="desktop" @start="startPatrol" @load="loadPreset"/>
  <button v-if="compact" type="button" class="layout-handle" :aria-label="t('Show layout bar')" @click="revealToolbar"></button>
  <div v-if="showSidebar && !zoomed" v-pane-resize="'sidebar'" class="pane-resize sidebar-resize" role="separator" tabindex="0"
    aria-orientation="vertical" aria-controls="channels" :aria-label="t('Resize channel sidebar')"/>
  <header ref="toolbar" class="wall-toolbar" @pointerenter="revealToolbar" @pointerleave="hideToolbar" @focusin="!toolbarKeyboard && hideToolbar()" @focusout="hideToolbar">
    <WallName :ready="ready && canRenameWall()"/>
    <button type="button" class="sidebar-toggle compact-toggle" :aria-expanded="!compact" :title="shortcutTitle(compact ? t('Pin layout bar') : t('Hide layout bar'),wallBinding('toolbar'))" :aria-keyshortcuts="accessibleShortcut(wallBinding('toolbar'))" :aria-label="compact ? t('Pin layout bar') : t('Hide layout bar')" @click="toggleToolbar">
      <component :is="compact ? PanelTopOpen : PanelTopClose" :size="18" aria-hidden="true"/>
    </button>
    <div v-if="running" class="patrol-controls">
      <GalleryHorizontalEnd :size="18" aria-hidden="true"/><strong :title="current.name">{{ current.name }}</strong>
      <span>{{ index+1 }} / {{ groups.length }}</span><span class="patrol-countdown">{{ t('{a} s', { a: remaining }) }}</span>
      <button :aria-label="t('Previous preset')" :title="t('Previous preset')" @click="touchPatrolAudio(); patrol.show(index-1)"><SkipBack :size="16"/></button>
      <button ref="patrolPause" :aria-label="paused ? t('Resume patrol') : t('Pause patrol')" :title="paused ? t('Resume patrol') : t('Pause patrol')" @click="touchPatrolAudio(); patrol.pause()"><component :is="paused ? Play : Pause" :size="16"/></button>
      <button :aria-label="t('Next preset')" :title="t('Next preset')" @click="touchPatrolAudio(); patrol.show(index+1)"><SkipForward :size="16"/></button>
      <button :aria-label="t('Stop patrol')" :title="t('Stop patrol')" @click="patrol.stop(); focusPatrol()"><Square :size="16"/></button>
    </div>
    <template v-else>
    <nav :aria-label="t('Stream wall layouts')">
    <div class="layout-numbers"><button v-for="n in layouts" :key="n" type="button"
      :aria-label="layoutName(n)" :title="layoutName(n)" :aria-pressed="layout === n" @click="resizeWall(n)" :disabled="!ready || layoutLocked">
      <span aria-hidden="true" class="layout-glyph" :class="'layout-' + n" :style="{'--cols': columns[layouts.indexOf(n)]}"><i v-for="i in n" :key="i"></i></span>{{ n }}
    </button></div>
    <button type="button" class="layout-lock" :aria-label="layoutLockLabel" :title="layoutLockLabel"
      :aria-pressed="layoutLocked" :disabled="!ready || !!leasedPlacement" @click="toggleLayoutLock">
      <component :is="layoutLocked ? Lock : LockOpen" :size="16" aria-hidden="true"/>
    </button></nav>
    <p>{{ activeCount }} / {{ layout }}</p>
    </template>
    <MasterVolume :disabled="!ready" :muted="wallMuted" @toggle="toggleWallMute" @volume="setWallVolume"/>
    <button v-if="!running" type="button" class="clear-layout" :disabled="!activeCount || allLocked" :title="t('Close all streams in this layout')" :aria-label="t('Close all streams in this layout')" @click="clearLayout"><CircleStop :size="18" aria-hidden="true"/></button>
    <button v-if="!running" ref="patrolOpen" class="patrol-open" :aria-label="t('Patrol')" :title="t('Patrol')" :disabled="!ready" @click="drawer?.open()"><GalleryHorizontalEnd :size="18" aria-hidden="true"/></button>
    <slot name="open-wall"/>
    <button v-if="chatLogin" type="button" class="sidebar-toggle chat-toggle" aria-controls="chat-pane"
      :aria-expanded="!chatHidden" :aria-label="chatToggleLabel" :title="shortcutTitle(chatToggleLabel,wallBinding('chat'))" :aria-keyshortcuts="accessibleShortcut(wallBinding('chat'))" @click="toggleChat"><PanelLeft/></button>
    <WindowPin/>
    <slot name="toolbar"/>
  </header>
  <RaidInvitations v-if="invitations.length" :invitations="invitations" :enlarged="!!zoomed"
    :docked="zoomChat" :raid-text="raidText" @dismiss="dismiss"/>

  <div class="wall-row" :class="{'zoom-chat':zoomChat}">
  <div v-if="supportedSource && ready" ref="wallElement" class="wall" role="region" :aria-label="wallName(currentWallNumber)" tabindex="-1" @pointerdown.capture="running && !playerPreferences.audio_follows_selection && touchPatrolAudio()" @keydown.capture="navigateWall" @compositionstart.capture="composing = true; finishVolumeShortcut()" @compositionend.capture="composing = false" @focusout="composing = false; finishVolumeShortcut(); clearCandidateOnFocusOut($event)"
    @paste="($event.target !== wallElement || !navigatingFromBlank) && pasteLink($event)" :class="['layout-' + displayLayout, {'larger-grid':largerGrid, dragging:linkTarget || linkBackground, 'wall-link-target':linkBackground && !allLocked && !lockedLayoutFull && occupiedSlots.includes('')}]" :style="{'--cols': largerGrid?.columns ?? cols, '--larger-rows': largerGrid?.rows}">
  <StreamTile v-for="{slot,id,login,audio:volume} in tiles" :key="id" :data-player-id="id" :manual="manual[slot-1] ?? ''"
    :plugin-frame="!running && !login ? frames.get(id) : undefined" :wall-muted="effectiveMute" :offer-frame="framesAvailable ? offerFrame : undefined" @close-frame="closeFrame(slot)"
    :clip="clip?.id === id ? clip.request : undefined" :clip-version="clip?.id === id ? clip.version : undefined" :clip-muted="clipMuted" :clip-channel="clipTitle" :clip-title="clipHeadingTitle" :clip-avatar="clipAvatar" @close-clip="closeClip()"
    :focused="focusedId === id" @failed="failed => failed ? failedPlayers.set(id,login) : failedPlayers.delete(id)" @volume="patrol.setPatrolVolume(slot,$event)" :focus-mute="slotAudioMute(slot)" @toggle-focus-audio="toggleSlotAudio(slot,$event)" @select="selectTileSurface(slot, $event)"
    :start-paused="pausedPlayers.get(id) === login" @suspend="suspendPlayer(id,login,$event)"
    @update:manual="slot && !refuseEdit() && (manual[slot-1] = quality($event))" :audio="volume" :style="{order:slot, gridArea:largerGrid?.areas.get(slot)}"
    :can-enlarge-partially="!!slot && canUseLargerSlot && !zoomed" :larger="slot > 0 && largerSlot === slot" @toggle-larger="toggleLargerSlot(slot)"
    :model-value="login" @update:model-value="placeStream(slot-1,$event)" :slot-number="slot" :data-slot="slot || undefined"
    :guest="guest" :background="!slot" :patrol="running" :locked="!running && locks.has(slot)" @toggle-lock="toggleLock(slot); cancel()"
    :blocked="!running && locks.has(slot) && (linkTarget === slot || target === slot-1)" :silence="groupMuted || leasedPlacement?.index === slot - 1" :inert="!slot || leasedPlacement?.index === slot - 1"
    :channel-title="channelTitle(login)" :stream-title="streams.get(login)?.title" :viewers="slot ? viewers(login) : undefined" :channel-avatar="channelAvatar(login)"
    :link-preview="slot > 0 && !locks.has(slot) && linkTarget === slot" :chat-open="tabs.includes(login)"
    :smaller-layout="running ? undefined : smallerLayout" @move="grabTile($event,slot-1)" @native-move="grabTile($event,slot-1)" @reduce="markChange('menu'); reduceLayout()" @menu-change="markChange('menu')"
    @video-click="(count, tile) => videoClick(slot, count, tile)" @follow="followHeading(slot)" @chat="openChat(slot)" @notify="notify"
    :class="{focused:running && slotAudioMute(slot) === false, candidate:slot && candidate === slot, 'link-target':slot && !locks.has(slot) && linkTarget === slot, 'drop-target':slot && !locks.has(slot) && !running && (ghost?.type === 'group' ? highlights.has(slot-1) : ghost?.type === 'tile' && target === slot-1), parked:!slot}"/>
  <span v-if="linkBackground" v-place-wall-drop="wallSize" class="channel-drop-label wall-drop-label" :class="{muted:allLocked || lockedLayoutFull || !occupiedSlots.includes('')}">{{ allLocked ? t('All stream slots are locked.') : lockedLayoutFull ? t('The layout is locked.') : occupiedSlots.includes('') ? t('Add as new slot') : t('All 64 slots are in use.') }}</span>
  <slot name="wall"/>
  <div ref="hintElement" class="shortcut-hint" :class="{visible:hintVisible, zoomed, off:shortcutHint && 'enabled' in shortcutHint && !shortcutHint.enabled}" aria-hidden="true">
    <component :is="hintIcon" :size="18"/>
    <span v-if="hintLabel">{{ hintLabel }}</span>
    <b>{{ hintValue }}</b>
  </div>
</div>
<p v-else-if="!supportedSource">{{ t('Open the viewing page from the CasterWall app.') }}</p>
<span class="visually-hidden" role="status" aria-atomic="true"><span v-if="hintAnnouncement" :key="hintAnnouncement.id">{{ hintAnnouncement.text }}</span></span>
<span class="visually-hidden" role="status">{{ candidate && candidateLogin ? t('Slot {a}, {b}. Press Enter to select.', {a:candidate + slotBase,b:channelTitle(candidateLogin)}) : '' }}</span>
  <div v-if="chatLogin && !chatHidden && (!zoomed || zoomChat)" v-pane-resize="'chat'" class="pane-resize chat-resize" role="separator" tabindex="0"
    aria-orientation="vertical" aria-controls="chat-pane" :aria-label="t('Resize docked chat')"/>
  <aside v-if="chatLogin" id="chat-pane" class="chat-pane" :inert="chatHidden || (!!zoomed && !zoomChat)" aria-labelledby="chat-heading" @keydown.esc.stop="closeChat()">
    <ChatTabs v-model="chatLogin" @choose="focusChatStream" :tabs="tabs" :rosters="rosters" :unavailable="running || !ready" @add="addDockedChannel($event, false)" @reorder="tabs = $event" :title="channelTitle" :avatar="channelAvatar"/>
    <div class="chat-heading">
      <ChatChannelAvatar :name="channelTitle(chatLogin)" :avatar="channelAvatar(chatLogin)" :present="visibleLogins.includes(chatLogin)" :patrol="running" :unavailable="!ready" @add="addDockedChannel(chatLogin)"/>
      <div class="chat-title"><h2 id="chat-heading" tabindex="0" :title="channelTitle(chatLogin)">{{ channelTitle(chatLogin) }}</h2><span aria-hidden="true">{{ channelTitle(chatLogin) }}</span></div>
      <button v-if="zoomChat" type="button" :aria-label="chatToggleLabel" :title="chatToggleLabel" @click="toggleChat"><PanelLeft/></button>
      <button ref="popoutButton" type="button" :aria-label="t('Pop out chat')" :title="t('Pop out chat')" @click="externalChat()"><MessageSquareShare :size="18" aria-hidden="true"/></button>
      <button ref="closeButton" :disabled="popoutTimers.has(chatLogin)" type="button" :aria-label="t('Close chat')" :title="t('Close chat')" @click="closeChat()"><X :size="18" aria-hidden="true"/></button></div>
    <p v-if="popoutError" class="popout-status" role="status">{{ popoutError }}</p>
    <GuestChat v-if="guest" :key="chatLogin" :login="chatLogin"/>
    <LiveChat v-else ref="liveChat" @profile="(...args) => emit('profile', ...args)" :key="chatLogin" :login="chatLogin" :stripes="activeStripes"/>
  </aside>
  </div>
  </div>
</div>
<div v-if="ghost && !nativeDragging && !groupTarget?.sort" class="drag-ghost" :class="{docked:frames.size}" aria-hidden="true" :style="frames.size ? undefined : {transform: `translate(${position.x}px, ${position.y}px)`}">
  <span class="avatar">{{ ghost.name.slice(0,1) }}<img v-if="ghost.avatar" :src="ghost.avatar" alt="" referrerpolicy="no-referrer"/></span>
  <div>{{ ghost.name }}
    <template v-if="ghost.type === 'group' && target >= 0">
      <small v-if="running">{{ t('Patrol is running. Cannot add.') }}</small>
      <small v-else-if="preview?.missing">{{ preview.missing === 1 ? t('1 more slot needed') : t('{a} more slots needed', { a: preview.missing }) }}</small>
      <small v-else-if="!highlights.size">{{ t('No streams to add') }}</small>
      <template v-else-if="preview">
        <small>{{ preview.size > layout ? t('Expand to {a} slots · ', { a: preview.size }) : '' }}{{ highlights.size === 1 ? t('Add 1 channel') : t('Add {a} channels', { a: highlights.size }) }}</small>
        <span v-if="preview.size > layout" class="layout-glyph group-preview" :class="'layout-' + preview.size" :style="{'--cols':columns[layouts.indexOf(preview.size)]}">
          <i v-for="n in preview.size" :key="n" :class="{highlight:highlights.has(n-1)}"></i>
        </span>
      </template>
    </template>
  </div>
</div>
</template>

<style scoped>
.workspace:has(.frame-surface) .swap-busy { bottom: 2px; padding-block: 3px; }
@media (max-height:710px) { .workspace:has(.frame-surface) .swap-busy { bottom:1px; padding-block:0; line-height:18px; } }
.swap-busy { position:fixed; left:50%; bottom:36px; transform:translateX(-50%); z-index:20; display:flex; align-items:center; gap:8px; padding:8px 12px; background:var(--toast-surface); color:var(--notification-text); border:1px solid var(--toast-border); border-radius:10px; pointer-events:none; }
</style>
