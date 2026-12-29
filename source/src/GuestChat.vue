<script setup lang="ts">
import ChatUsers from './ChatUsers.vue'
import { Users } from 'pulsoicon-vue/icons/users'
import RaidBanner, { type WatchedRaid } from './RaidBanner.vue'
import { playerAvailable, playerPreferences } from './player'
import PinnedMessage, { type Pinned } from './PinnedMessage.vue'
import ChatNotice, { type Notice } from './ChatNotice.vue'
import ChatRedemption, { type Reward } from './ChatRedemption.vue'
import ChatBadge, { type BadgeRecord } from './ChatBadge.vue'
import { t } from './i18n'
import HistoryDivider from './HistoryDivider.vue'
import { chatAuthor } from './chatAuthor'
import { useChatPreferences } from './chatPreferences'
import ChatSource from './ChatSource.vue'
import type { Source } from './chatSources'
import EmotePreview from './EmotePreview.vue'
import ChatBody from './ChatBody.vue'
import DeletedBody from './DeletedBody.vue'
import type { Media } from './ChatLine.vue'
import { chatParts, historyEmotes } from './chatParts'
import { computed, onBeforeUpdate, onUpdated, onBeforeUnmount, onMounted, ref } from 'vue'
import { useChatScroll, type ScrollAnchor } from './useChatScroll'
import { chatColor } from './chatColor'

const { preferences, fontClass, fontFamily } = useChatPreferences()
const usersOpen = ref(false)
const usersButton = ref<HTMLButtonElement>()
function closeUsers() {
  usersOpen.value = false
  usersButton.value?.focus()
}
const props = defineProps<{login:string; detached?:boolean}>()
const raid = ref<WatchedRaid | null>(null)
const pins = ref<Pinned[]>([])
const rewards = ref<Record<string, Reward>>({})
const pointsIcon = ref<string>()
interface Line {reward_id?:string; deleted?:boolean; notice?:Notice; color?:string; badges?:string[]; subscription?:BadgeRecord['subscription']; source?:Source; id:string; user:string; name:string; author_login?:string; text:string; fragments?:Media[]; sent?:number}
interface Saved {badge_record?:BadgeRecord; source?:Source; id:string; user:string; author:string; author_login?:string; text:string; fragments?:Media[]; timestamp:number; color?:string}
const preview = ref<InstanceType<typeof EmotePreview>>()
const history = ref<Saved[]>([])
const time = new Intl.DateTimeFormat('en-GB',{hour:'2-digit',minute:'2-digit',second:'2-digit',hourCycle:'h23'})
function showTime(value?: number): value is number {
  return preferences.value.timestamps && typeof value === 'number' && Number.isFinite(new Date(value).getTime())
}
let historyCleared = false
let broadcaster = ''
function clearHistory(event:Event) {
  const channels = (event as CustomEvent<[string,string][]>).detail
  if (channels && !channels.some(([id,login]) => broadcaster ? id === broadcaster : login === props.login)) return
  historyCleared = true
  history.value = []
}
type Update = Line | {rewards:Record<string, Reward>; points_icon?:string} | {watched_raid: WatchedRaid | null} | {viewer_pins:Omit<Pinned,'editable'>[]} | {history:Saved[]|null;channel_id?:string} | {clear:string;sent?:number} | {remove:string} | 'ready' | 'retry' | 'failed'
const labels = {connecting:t('Connecting to chat…'),ready:t('Connected'),retry:t('Reconnecting…'),failed:t('Could not connect')}
const state = ref<keyof typeof labels>('connecting')
const lines = ref<Line[]>([])
const knownEmotes = computed(() => historyEmotes([...history.value,...lines.value]))
const { log, rows, updateFollowing, readAnchor, restoreAnchor } = useChatScroll()
let anchor: ScrollAnchor | null
onBeforeUpdate(() => { if (log.value && log.value.style.display !== 'none') anchor = readAnchor() })
onUpdated(() => { if (!usersOpen.value) restoreAnchor(anchor) })
let nonce = ''
let timeout:number
function start() {
  raid.value = null
  pins.value = []
  rewards.value = {}
  pointsIcon.value = undefined
  historyCleared = false
  broadcaster = ''
  history.value = []
  nonce = crypto.randomUUID()
  state.value = 'connecting'
  clearTimeout(timeout)
  if (!window.casterGuest) return state.value = 'failed'
  try {
    window.casterGuest(nonce,{action:'chat',login:props.login})
    if (state.value === 'connecting') timeout = window.setTimeout(()=>state.value='failed',35000)
  } catch { state.value = 'failed' }
}
function receive(event:Event) {
  const reply = (event as CustomEvent<{nonce:string;data:Update}>).detail
  if (reply.nonce !== nonce) return
  const data = reply.data
  if (!data) return state.value = 'failed'
  if (typeof data === 'string') {
    clearTimeout(timeout)
    state.value = data
    if (data !== 'ready') {
      pins.value = []
      raid.value = null
    }
    if (data === 'retry') timeout = window.setTimeout(()=>state.value='failed',35000)
  } else if ('watched_raid' in data) {
    raid.value = data.watched_raid
  } else if ('rewards' in data) {
    rewards.value = data.rewards
    pointsIcon.value = data.points_icon ?? undefined
  } else if ('viewer_pins' in data) {
    pins.value = state.value === 'ready' ? data.viewer_pins.map(pin => ({...pin,editable:false})) : []
  } else if ('history' in data) {
    broadcaster = data.channel_id ?? broadcaster
    if (historyCleared) return
    const live = new Set(lines.value.map(line=>line.id))
    history.value = (data.history ?? []).filter(line=>!live.has(line.id))
  } else if ('clear' in data) {
    pins.value = pins.value.filter(pin => data.clear && pin.user !== data.clear)
    const keep = (user:string,sent = 0) => (!!data.clear && user !== data.clear) || sent > (data.sent ?? Infinity)
    history.value = history.value.filter(line=>keep(line.user,line.timestamp))
    lines.value = lines.value.filter(line=>keep(line.user,line.sent))
  } else if ('remove' in data) {
    pins.value = pins.value.filter(pin => pin.id !== data.remove)
    history.value = history.value.filter(line=>line.id!==data.remove)
    const line = lines.value.find(line=>line.id===data.remove)
    if (line) {
      line.deleted = true
      line.fragments = undefined
    }
  } else {
    if (lines.value.some(line=>line.id===data.id)) return
    history.value = history.value.filter(line=>line.id!==data.id)
    lines.value.push(data)
    if (lines.value.length > 200) lines.value.shift()
  }
}
function connect() {
  if (nonce && state.value !== 'failed') return
  start()
  if (props.detached) window.casterGuestMounted?.()
}
onMounted(()=>{
  window.addEventListener('cw-ready',connect)
  window.addEventListener('cw-guest',receive)
  window.addEventListener('cw-archive-cleared',clearHistory)
  connect()
})
onBeforeUnmount(()=>{
  window.removeEventListener('cw-ready',connect)
  clearTimeout(timeout)
  window.removeEventListener('cw-guest',receive)
  window.removeEventListener('cw-archive-cleared',clearHistory)
  window.casterGuest?.(nonce,{action:'close'})
})
</script>

<template>
  <RaidBanner v-if="raid && state === 'ready' && (!playerAvailable || playerPreferences.native)" :raid="raid" :login="login"/>
  <PinnedMessage v-if="state === 'ready' && pins.length" :pins="pins" :busy="false" />
  <ChatUsers v-if="usersOpen" :class="fontClass" :style="{ fontFamily }" class="guest-users" :login="login" :lines="lines" @close="closeUsers"/>
  <div v-show="!usersOpen" ref="log" class="guest-log" :class="fontClass" :style="{ fontFamily }" role="log" :aria-label="t('Live chat')" tabindex="0" @scroll.passive="!usersOpen && updateFollowing()">
    <div ref="rows">
      <template v-if="history.length">
        <p v-for="line in history" :key="line.id" :data-line-id="line.id"><small v-if="showTime(line.timestamp)">{{ time.format(line.timestamp) }} </small><ChatSource v-if="line.source" :source="line.source" /><ChatBadge v-for="key in line.badge_record?.keys" :key="key" :badge="key" :subscription="line.badge_record?.subscription" fallback/><strong :style="{color:chatColor(line.color)}">{{ chatAuthor(line.author, line.author_login) }}</strong>: <ChatBody :login="login" guest-links-only :parts="chatParts(line, undefined, line.fragments?.length ? undefined : knownEmotes)"/>
        </p>
        <HistoryDivider :timestamp="history[history.length - 1]?.timestamp" />
      </template>
      <template v-for="line in lines" :key="line.id">
        <ChatNotice v-if="line.notice" :login="login" :data-line-id="line.id" :notice="line.notice" :line="{...line,author:line.name,badges:line.badges ?? []}" :nickname="chatColor(line.color)" :parts="chatParts(line)" :points-icon="pointsIcon">
          <small v-if="showTime(line.sent)">{{ time.format(line.sent) }}</small><template v-if="showTime(line.sent) && line.notice.reward">{{ ' ' }}</template>
        </ChatNotice>
        <p v-else :data-line-id="line.id">
          <ChatRedemption v-if="!line.deleted && line.reward_id && rewards[line.reward_id]?.title" class="chat-redemption-header" :reward="rewards[line.reward_id]" :icon="pointsIcon"/>
          <small v-if="showTime(line.sent)">{{ time.format(line.sent) }} </small>
          <ChatSource v-if="line.source" :source="line.source"/>
          <ChatBadge v-for="key in line.badges" :key="key" :badge="key" :subscription="line.subscription" fallback/>
          <strong :style="{color:chatColor(line.color)}">{{ chatAuthor(line.name, line.author_login) }}</strong>: <DeletedBody v-if="line.deleted" :text="line.text"/>
          <ChatBody v-else :parts="chatParts(line)" :login="login" guest-links-only openable @enlarge="preview?.open($event)"/>
        </p>
      </template>
      <small v-if="!lines.length && state === 'ready'">{{ t('Waiting for new messages…') }}</small>
    </div>
  </div>
  <div class="guest-status" role="status">
    <small>{{ t('Guest, read-only · {a}', { a: labels[state] }) }}</small>
    <button v-if="state === 'failed'" @click="start">{{ t('Reconnect') }}</button>
    <div class="twitch-links"><button ref="usersButton" class="users-entry" type="button" :title="t('Community')" :aria-label="t('Community')" :aria-pressed="usersOpen" @click="usersOpen = !usersOpen"><Users :size="16" aria-hidden="true"/></button></div>
  </div>
  <EmotePreview ref="preview" />
</template>

<style scoped>
.guest-users { padding: 10px; }
.guest-log { position: relative; flex: 1; overflow-y: auto; padding: 8px 12px; overflow-wrap: anywhere; line-height: 1.6; }
.guest-log p { margin: 0 0 6px; white-space: pre-wrap; }
.guest-log small + .chat-source { margin-inline-start: 4px; }
.guest-log strong { color: var(--accent); }
.guest-status { display: flex; justify-content: space-between; align-items: center; padding: 12px; border-top: 1px solid var(--border); }
</style>
