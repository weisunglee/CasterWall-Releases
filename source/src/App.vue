<script setup lang="ts">
import ChatChannelAvatar from './ChatChannelAvatar.vue'
import { MonitorPlus } from 'pulsoicon-vue/icons/monitor-plus'
import WindowPin from './WindowPin.vue'
import DetachedWindowOpacity from './DetachedWindowOpacity.vue'
import { t } from './i18n'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, useTemplateRef, watch } from 'vue'
import ContextMenu from './ContextMenu.vue'
import ChannelSidebar from './ChannelSidebar.vue'
import NotificationCenter from './NotificationCenter.vue'
import WhisperToolbar from './WhisperToolbar.vue'
const notifications = ref<InstanceType<typeof NotificationCenter>>()
const whispers = ref<InstanceType<typeof WhisperToolbar>>()
function openNotifications() {
  toast.value = undefined
  whispers.value?.close(false)
}
function openWhispers() {
  toast.value = undefined
  notifications.value?.close(false)
}
import WallToast from './WallToast.vue'
import StarReminder from './StarReminder.vue'
import { showStarReminder, useStarReminder } from './starReminder'
import { useNotifications, type GrabNotice, type Notice } from './notifications'
const { history, unread, toast, heldToast, shownToast, notify, remove, clear, clearPersonal, readAll } = useNotifications()
import UpdateDialog from './UpdateDialog.vue'
const updates = useTemplateRef<InstanceType<typeof UpdateDialog>>('updates')
import { zoomed } from './playback'
import GuestChat from './GuestChat.vue'
import LiveChat from './LiveChat.vue'
import ProfileCards from './ProfileCards.vue'
const detachedChat = ref<InstanceType<typeof LiveChat>>()
const profileCards = ref<InstanceType<typeof ProfileCards>>()
import WallView, { type WallHost } from './WallView.vue'
import { useChannelNames } from './channelNames'
import { usePluginNotices } from './pluginSurface'
import { parseChannel } from './wall'
import { liveAlerts, type LiveChannel } from './liveAlerts'

const detachedDesktop = !!window.ipc
const detachedGuest = new URLSearchParams(location.search).get('guest') === '1'
declare global {
  interface Window { casterChatWall?: (add: boolean) => void }
}
const chatWall = ref<{present: boolean; patrol: boolean}>()
function receiveChatWall(event: Event) { chatWall.value = (event as CustomEvent).detail }
function requestChatWall() { window.casterChatWall?.(false) }
function addChatChannel() { window.casterChatWall?.(true) }
const canOpenWall = ref(!!window.casterAccount)
function openWall() { window.casterAccount?.('wall') }
function receiveBridge() { canOpenWall.value = !!window.casterAccount }
const detachedLogin = new URLSearchParams(location.search).get("chat")
if (detachedLogin === null) useStarReminder('main')
function reviewUpdate() { updates.value?.open() }
function settingsError() { notify(t('Could not open Settings. Try again.')) }
function wallNotice(event: Event) {
  const { text, status } = (event as CustomEvent<{ text: string; status: string }>).detail
  if (text) notify(text, status ? { status } : undefined)
  else remove(status)
}
const { names, avatars, channelAvatar, channelTitle, hasChannelProfile } = useChannelNames()
const wall = ref<InstanceType<typeof WallView>>()
const sidebar = ref<InstanceType<typeof ChannelSidebar>>()
const expanded = ref(true)
const narrowScreen = matchMedia('(max-width: 680px)')
const narrow = ref(narrowScreen.matches)
const drawerOpen = ref(false)
const showSidebar = computed(() => narrow.value ? drawerOpen.value : expanded.value)
function resizeSidebar() {
  narrow.value = narrowScreen.matches
  drawerOpen.value = false
}
function toggleSidebar() {
  if (narrow.value) drawerOpen.value = !drawerOpen.value
  else expanded.value = !expanded.value
}
narrowScreen.addEventListener('change', resizeSidebar)
onBeforeUnmount(() => narrowScreen.removeEventListener('change', resizeSidebar))
const host: WallHost = {
  notices: { notify, remove, clearPersonal },
  names: {
    title: channelTitle,
    avatar: channelAvatar,
    known: login => sidebar.value?.known.get(login),
  },
  sidebar: {
    expanded, drawerOpen, showSidebar,
    remember: login => sidebar.value?.remember(login),
    liveLogins: id => sidebar.value?.mine?.liveLogins(id),
    drop: (group, item) => sidebar.value?.mine?.drop(group, item),
  },
}
function showPins() { window.casterPinView?.(document.hidden || !detachedLogin ? '' : detachedLogin) }
function announceUpdate(version?:string) {
  if (version) notify(t('Version {a} is available', {a:version}), {status:'update', silent:true})
  else remove('update')
}
watch(() => updates.value?.release?.version, announceUpdate)
const fullscreen = ref(!!document.fullscreenElement)
const immersive = computed(() => !!zoomed.value || fullscreen.value)
function updateFullscreen() { fullscreen.value = !!document.fullscreenElement }
const inboxButtons = useTemplateRef<HTMLElement>('inboxButtons')
let restoreInboxFocus: HTMLElement | null | undefined
watch(immersive, async hidden => {
  toast.value = undefined
  if (hidden) {
    const active = document.activeElement
    const button = active?.closest('.notification-bell, .whisper-entry')
    const selector = active?.closest('#notifications') ? '.notification-bell'
      : active?.closest('#whispers') ? '.whisper-entry' : undefined
    restoreInboxFocus = selector ? inboxButtons.value?.querySelector<HTMLElement>(selector)
      : button instanceof HTMLElement && inboxButtons.value?.contains(button) ? button : null
    notifications.value?.close(false)
    return
  }
  const button = restoreInboxFocus
  restoreInboxFocus = undefined
  await nextTick()
  if (!immersive.value && document.activeElement === document.body) button?.focus({ preventScroll: true })
})
async function leaveImmersive() {
  if (document.fullscreenElement) {
    try {
      await document.exitFullscreen()
    } catch {
      return false
    }
    updateFullscreen()
  }
  zoomed.value = undefined
  await nextTick()
  return !immersive.value
}
function selectNotice(item:Notice) {
  item.unread = false
  toast.value = undefined
  if (item.status === 'update') updates.value?.show()
  if (item.channel) openLive(item.channel)
}
const grabNotice: GrabNotice = (event, item, lifecycle) => {
  const channel = item.channel
  if (!channel || !channel.login || parseChannel('https://www.twitch.tv/' + channel.login) !== channel.login) return
  const popup = toast.value === item
  const grabbed = wall.value?.grab(event, {type:'channel', channel, name:channel.name || channel.login, avatar:channel.avatar}, {
    ...lifecycle,
    finish(placed, dragged, pointer) {
      if (popup) heldToast.value = undefined
      if (placed) {
        item.unread = false
        toast.value = undefined
      }
      lifecycle.finish(placed, dragged, pointer)
    },
  })
  if (grabbed && popup) heldToast.value = item
  return grabbed
}
function liveName({ login, name }: LiveChannel) {
  return !name || name.toLowerCase() === login ? name || login : `${name}（${login}）`
}
function announceLive(channels: LiveChannel[]) {
  for (const channel of channels) notify(t('{a} is live', { a: liveName(channel) }), {channel})
}
function openLive(channel: LiveChannel) {
  if (wall.value?.visibleLogins.includes(channel.login)) return notify(t('{a} is already on the stream wall.', { a: liveName(channel) }))
  wall.value?.choose(channel.login)
}
const stopLiveAlerts = detachedLogin ? () => {} : liveAlerts(announceLive)
usePluginNotices(notify, remove)
onMounted(() => {
  document.addEventListener('fullscreenchange', updateFullscreen)
  window.addEventListener('cw-ready', receiveBridge)
  receiveBridge()
  window.addEventListener('cw-review-update', reviewUpdate)
  window.addEventListener('cw-settings-error', settingsError)
  window.addEventListener('cw-wall-notice', wallNotice)
  if (!detachedLogin) return
  document.addEventListener('visibilitychange', showPins)
  window.addEventListener('cw-ready', showPins)
  window.addEventListener('cw-ready', requestChatWall)
  window.addEventListener('cw-chat-wall-state', receiveChatWall)
  requestChatWall()
  showPins()
})
onBeforeUnmount(() => {
  document.removeEventListener('fullscreenchange', updateFullscreen)
  stopLiveAlerts()
  window.removeEventListener('cw-ready', receiveBridge)
  window.removeEventListener('cw-review-update', reviewUpdate)
  window.removeEventListener('cw-settings-error', settingsError)
  window.removeEventListener('cw-wall-notice', wallNotice)
  document.removeEventListener('visibilitychange', showPins)
  window.removeEventListener('cw-ready', showPins)
  window.removeEventListener('cw-ready', requestChatWall)
  window.removeEventListener('cw-chat-wall-state', receiveChatWall)
})
</script>

<template>
  <ContextMenu/>
  <main v-if="detachedLogin" class="detached-chat">
    <DetachedWindowOpacity :channel="channelTitle(detachedLogin)">
      <ChatChannelAvatar :name="channelTitle(detachedLogin)" :avatar="channelAvatar(detachedLogin)" :pending="detachedDesktop && !hasChannelProfile(detachedLogin)" :present="chatWall?.present" :patrol="chatWall?.patrol" :unavailable="!chatWall" @add="addChatChannel"/>
      <h1 tabindex="0" :title="channelTitle(detachedLogin)">{{ channelTitle(detachedLogin) }}</h1>
      <template #pin><WindowPin/></template>
    </DetachedWindowOpacity>
    <WallToast v-if="toast" :key="toast.id" :item="toast" @close="toast = undefined" @select="selectNotice(toast)"/>
    <GuestChat v-if="detachedGuest" :login="detachedLogin" detached/>
    <LiveChat v-else ref="detachedChat" @profile="(...args) => profileCards?.open(...args)" :login="detachedLogin" detached/>
  </main>
  <main v-else>
    <WallView ref="wall" :host="host" @profile="(...args) => profileCards?.open(...args)">
      <template #sidebar="{ session, identityLogins, guestChannels, groupTarget, grabbing, ghost, cancel, choose, addStreams, grab, nativeGrab }">
        <ChannelSidebar ref="sidebar" @session="session" :visible-logins="identityLogins" :guest-channels="guestChannels" :target="groupTarget" :grabbing="grabbing" :drag="ghost" @cancel="cancel" :expanded="showSidebar" @names="names = $event" @avatars="avatars = $event" @notify="notify" @toggle="cancel(); toggleSidebar()" @choose="choose" @add="addStreams" @grab="grab" @native-grab="nativeGrab"/>
      </template>
      <template #open-wall>
        <button type="button" class="open-wall" :disabled="!canOpenWall" :title="t('Open another stream wall')" :aria-label="t('Open another stream wall')" @click="openWall"><MonitorPlus :size="18" aria-hidden="true"/></button>
      </template>
      <template #toolbar>
        <div v-show="!immersive" ref="inboxButtons" class="toolbar-inboxes">
          <NotificationCenter ref="notifications" :history="history" :unread="unread" :grab="grabNotice" @open="openNotifications" @clear="clear" @read="readAll" @select="selectNotice"/>
          <WhisperToolbar :suppressed="immersive" :leave-immersive="leaveImmersive" ref="whispers" :chat-blocked="() => wall?.whisperBlocked ?? false" @open="openWhispers"/>
        </div>
      </template>
      <template #wall>
        <WallToast v-if="shownToast && !immersive" :key="shownToast.id" :item="shownToast" :grab="grabNotice" @close="toast = undefined" @select="selectNotice(shownToast)"/>
      </template>
    </WallView>
    <div class="app-notice-stack">
      <StarReminder v-if="showStarReminder && !immersive && !updates?.confirming && (!toast || toast.status === 'update')"/>
      <UpdateDialog ref="updates" :immersive="immersive" />
    </div>
  </main>
  <ProfileCards v-if="!wall?.guest" :key="wall?.chatLogin ?? ''" ref="profileCards" :open-whisper="(login, recipient) => (detachedLogin ? detachedChat?.openWhisper(login, recipient) : wall?.openWhisper(login, recipient)) ?? false"
    :whisper-blocked="(detachedLogin ? detachedChat?.whisperBlocked : wall?.whisperBlocked) ?? false" />
</template>
