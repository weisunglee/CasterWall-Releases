<script setup lang="ts">
import ChatBadge, { type BadgeRecord } from './ChatBadge.vue'
import EditAction from './EditAction.vue'
import { msg, t } from './i18n'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'

import type { Channel } from './channels'
import { chatColor } from './chatColor'
import { chatStripes } from './chatStripes'

const props = defineProps<{ phase:string; guest:boolean; folder:string; followed?: Pick<Channel,'broadcaster_id'|'name'|'login'|'avatar'>[]; scroller?: HTMLElement }>()

declare global {
  interface Window { casterArchive?: (request: Record<string,unknown>) => void }
}

interface Row { badge_record?:BadgeRecord; day:string; color?:string|null; sent:number; seq:number; login:string; author:string; text:string }
interface Page { rooms:[string,string][]; days:string[]; channel:string; day:string; rows:Row[]; more:boolean }
interface Snapshot {
  request:string; path:string; bytes:number|null; pendingFolder:boolean; authorized:boolean; unverified:boolean
  active:boolean; warning:string; limitBytes:number; page:Page|null
}
function badgeImage(id?: string|null) {
  return id ? `https://static-cdn.jtvnw.net/badges/v1/${id}/1` : undefined
}
const snapshot = ref<Snapshot>()
const records = ref<HTMLElement>()
const page = computed(() => snapshot.value?.page)
const assignStripes = chatStripes<number>(true)
const stripes = computed(() => assignStripes(page.value?.rows ?? [], row => row.seq))
const user = ref('')
const keyword = ref('')
const mb = 1_000_000
const usagePercent = computed(() => {
  const data = snapshot.value
  if (!data || data.bytes === null || data.limitBytes <= 0) return null
  return Math.min(100, Math.max(0, data.bytes / data.limitBytes * 100))
})
const usageText = computed(() => {
  const data = snapshot.value
  if (!data || data.bytes === null) return t('Usage unknown')
  return t('{a} MB / {b} MB', { a:(data.bytes / mb).toFixed(2), b:data.limitBytes / mb })
})
const limit = ref<number|''>(512)
const validLimit = computed(() => typeof limit.value === 'number' && Number.isInteger(limit.value) && limit.value >= 4 && limit.value <= 4096)
const rooms = computed(() => {
  const profiles = new Map(props.followed?.map(profile => [profile.broadcaster_id,profile]))
  return (page.value?.rooms ?? []).map(([id,stored]) => {
    const profile = profiles.get(id)
    const login = profile?.login || stored
    return {id,login,name:profile?.name || login || id,avatar:profile?.avatar}
  })
})
const roomSearch = ref('')
const roomPage = ref(1)
const pageSize = 10
const matches = computed(() => {
  const term = roomSearch.value.trim().replace(/^@/, '').toLowerCase()
  return rooms.value.filter(room => room.name.toLowerCase().includes(term) || room.login.toLowerCase().includes(term))
})
const pageCount = computed(() => Math.max(1, Math.ceil(matches.value.length / pageSize)))
const visibleRooms = computed(() => matches.value.slice((roomPage.value - 1) * pageSize, roomPage.value * pageSize))
watch(roomSearch, () => { roomPage.value = 1 })
watch(pageCount, count => { roomPage.value = Math.min(roomPage.value,count) })
const current = computed(() => rooms.value.find(room => room.id === channel.value))
const channel = ref('')
const day = ref('')
const cursors = ref<[number,number][]>([])
const pending = ref(false)
const error = ref('')
const confirm = ref('')
const dialog = ref<HTMLDialogElement>()
watch(confirm, action => {
  if (action) dialog.value?.showModal()
  else dialog.value?.close()
}, { flush:'post' })
const time = new Intl.DateTimeFormat('en-GB',{hour:'2-digit',minute:'2-digit',second:'2-digit',hourCycle:'h23'})
let request = ''
let refresh: ReturnType<typeof setInterval>
let timeout: ReturnType<typeof setTimeout>
let debounce: ReturnType<typeof setTimeout> | undefined
let background = false
let applied = { user:'',keyword:'' }
const searching = ref(false)
let homeTop = 0
let datesTop = 0
let restoreTop: number | undefined
let restoreRecords = 0
const positions: number[] = []
function navigate(id:string,date = '',top = 0) {
  if (!channel.value) homeTop = props.scroller?.scrollTop ?? 0
  else if (!day.value && !searching.value) datesTop = props.scroller?.scrollTop ?? 0
  if (id !== channel.value) datesTop = 0
  restoreTop = top
  channel.value = id
  day.value = date
  user.value = keyword.value = ''
  search()
}
function back() {
  if (day.value || searching.value) navigate(channel.value,'',datesTop)
  else navigate('','',homeTop)
}
function pageSummary(count:number) {
  const label = count === 1 ? msg('Page {a} · {b} message') : msg('Page {a} · {b} messages')
  return t(label, { a: cursors.value.length + 1, b: count })
}
function newer() {
  cursors.value.pop()
  load('query',positions.pop())
}
function load(action = 'query', top = 0) {
  clearTimeout(debounce)
  debounce = undefined
  background = action === 'refresh'
  restoreRecords = top
  if (!window.casterArchive) {
    error.value = t('Open chat history in the desktop app.')
    return
  }
  pending.value = !background
  error.value = ''
  if (action !== 'refresh') {
    confirm.value = ''
  }
  request = crypto.randomUUID()
  clearTimeout(timeout)
  timeout = setTimeout(failed,15000)
  const form = action === 'limit' && validLimit.value ? { limit:limit.value }
    : {}
  window.casterArchive({ request, action, ...form, channel:channel.value, day:day.value,
    before:cursors.value.at(-1), ...applied })
}
function failed(event?:Event) {
  if (!request || (event && (event as CustomEvent).detail !== request)) return
  clearTimeout(timeout)
  request = ''
  pending.value = false
  if (background) return
  confirm.value = ''
  snapshot.value = undefined
  error.value = t('Could not read chat history. Try again later.')
}
function receive(event:Event) {
  const result = (event as CustomEvent<Snapshot>).detail
  if (!request || result.request !== request) return
  request = ''
  if (background) restoreRecords = records.value?.scrollTop ?? 0
  clearTimeout(timeout)
  pending.value = false
  if (!result.page && confirm.value !== 'enable') confirm.value = ''
  if (result.limitBytes !== snapshot.value?.limitBytes) limit.value = result.limitBytes / mb
  if (channel.value !== (result.page?.channel ?? '') || day.value !== (result.page?.day ?? '')) {
    user.value = keyword.value = ''
    applied = { user:'', keyword:'' }
    searching.value = false
    positions.length = 0
    cursors.value = []
    restoreTop = result.page?.channel ? datesTop : homeTop
  }
  channel.value = result.page?.channel ?? ''
  day.value = result.page?.day ?? ''
  if (result.page && result.page.rows.length === 0 && cursors.value.length) {
    snapshot.value = result
    newer()
    return
  }
  snapshot.value = result
  nextTick(() => {
    if (restoreTop !== undefined) props.scroller?.scrollTo(0,restoreTop)
    restoreTop = undefined
    if (records.value) records.value.scrollTop = restoreRecords
  })
}
watch([user,keyword], () => {
  if (user.value.trim() === applied.user && keyword.value.trim() === applied.keyword && !debounce) return
  clearTimeout(timeout)
  clearTimeout(debounce)
  request = ''
  pending.value = true
  debounce = setTimeout(() => search(),180)
})
function search(action='query') {
  if (!day.value && !searching.value && current.value && (user.value.trim() || keyword.value.trim())) {
    datesTop = props.scroller?.scrollTop ?? 0
  }
  if (!day.value && searching.value && !user.value.trim() && !keyword.value.trim()) restoreTop ??= datesTop
  positions.length = 0
  applied = { user:user.value.trim(), keyword:keyword.value.trim() }
  searching.value = !!(applied.user || applied.keyword)
  cursors.value = []
  load(action)
}
function older() {
  const last = page.value?.rows.at(-1)
  if (!last) return
  positions.push(records.value?.scrollTop ?? 0)
  cursors.value.push([last.sent,last.seq])
  load()
}
onMounted(() => {
  window.addEventListener('cw-archive',receive)
  document.addEventListener('visibilitychange',resume)
  window.addEventListener('focus',resume)
  window.addEventListener('cw-archive-error',failed)
  window.addEventListener('cw-ready',searchReady)
  load()
  refresh = setInterval(resume,15000)
})
function searchReady() {
  if (!pending.value && !request) load(snapshot.value ? 'refresh' : 'query')
}
watch([() => props.phase, () => props.folder], () => {
  if (!pending.value) load(snapshot.value ? 'refresh' : 'query')
})
function resume() {
  if (!document.hidden && snapshot.value?.active) searchReady()
}
onBeforeUnmount(() => {
  clearTimeout(debounce)
  clearInterval(refresh)
  clearTimeout(timeout)
  document.removeEventListener('visibilitychange',resume)
  window.removeEventListener('focus',resume)
  window.removeEventListener('cw-archive',receive)
  window.removeEventListener('cw-archive-error',failed)
  window.removeEventListener('cw-ready',searchReady)
})
</script>

<template>
  <div class="archive">
    <div v-if="error" role="alert">{{ error }} <button @click="load()">{{ t('Retry') }}</button></div>
    <template v-if="snapshot">
      <template v-if="!channel">
        <div class="group">
          <div class="row">
            {{ t('Chat history') }}
            <input type="checkbox" role="switch" :aria-label="t('Chat history')" :checked="snapshot.active"
              :disabled="pending || (!snapshot.active && (snapshot.pendingFolder || snapshot.unverified))"
              @click.prevent="confirm = snapshot.active ? 'disable' : 'enable'">
          </div>
          <div class="usage">
            <div>{{ t('Storage used') }}<span>{{ usageText }}</span></div>
            <div v-if="usagePercent !== null" class="usage-track" role="meter" :aria-label="t('Storage used')"
              :aria-valuenow="usagePercent" :aria-valuetext="usageText" aria-valuemin="0" aria-valuemax="100">
              <div v-if="usagePercent > 0" :style="{width:usagePercent + '%'}"></div>
            </div>
          </div>
          <div class="row">
            <span class="settings-path">{{ snapshot.path }}</span>
            <button v-if="page" :disabled="pending" @click="confirm='clear'">{{ t('Clear history') }}</button>
          </div>
          <p v-if="snapshot.pendingFolder">{{ t('Existing settings were selected. Reopen the app to apply the new folder before enabling.') }}</p>
          <p v-else-if="snapshot.active && !snapshot.authorized && !guest">{{ t('Read-only while offline. Writing resumes once Twitch permissions are confirmed.') }}</p>
          <p v-if="snapshot.warning" role="alert">{{ snapshot.warning }}</p>
          <div v-if="page" class="row"><label>{{ t('Capacity') }} <input v-model.number="limit" type="number" min="4" max="4096" step="1"> MB</label>
            <button :disabled="pending || !validLimit || Number(limit) * mb === snapshot.limitBytes" @click="confirm='limit'">{{ t('Apply') }}</button></div>
        </div>
        <template v-if="page">
          <h2>{{ t('Chat history') }}</h2>
          <p v-if="!rooms.length">{{ t('No history yet. Only messages received after enabling are stored.') }}</p>
          <template v-else>
            <input type="search" :aria-label="t('Search channels in history')" :placeholder="t('Search by channel name or login')" v-model="roomSearch">
            <p v-if="!matches.length">{{ t('No matching channels.') }}</p>
            <div v-else-if="pageCount > 1" class="row">
              <button :disabled="roomPage === 1" @click="roomPage--">{{ t('Previous page') }}</button>
              <span>{{ t('Page {a} / {b}', { a: roomPage, b: pageCount }) }}</span>
              <button :disabled="roomPage === pageCount" @click="roomPage++">{{ t('Next page') }}</button>
            </div>
          </template>
          <button class="room" v-for="room in visibleRooms" :key="room.id" :disabled="pending" @click="navigate(room.id)">
            <span class="avatar">{{ room.name.slice(0,1) }}<img v-if="room.avatar" :key="room.avatar" :src="room.avatar" alt="" loading="lazy" referrerpolicy="no-referrer" @error="($event.target as HTMLImageElement).hidden = true"></span>
            <span class="channel-info"><strong>{{ room.name }}</strong><small v-if="room.name !== room.login && room.login" class="handle">@{{ room.login }}</small></span>
            <span aria-hidden="true">›</span>
          </button>
        </template>
      </template>
      <template v-else-if="page && current">
        <div class="row">
          <button @click="back">{{ day || searching ? t('Back to dates') : t('Back to channels') }}</button>
          <strong>{{ current.name }} <small v-if="current.name !== current.login">@{{ current.login }}</small></strong>
        </div>
        <h2>{{ day || t('Search all dates') }}</h2>
        <form @submit.prevent>
          <label>{{ t('Author') }}<input type="search" v-model="user" maxlength="80" :placeholder="t('Login or display name')"></label>
          <label>{{ t('Keyword') }}<input type="search" v-model="keyword" maxlength="200" :placeholder="t('Search messages')"></label>
        </form>
        <template v-if="!day && !searching">
          <h2>{{ t('Local date') }}</h2>
          <button class="room" v-for="date in page.days" :key="date" :disabled="pending" @click="navigate(channel,date)">{{ date }}<span aria-hidden="true">›</span></button>
        </template>
        <template v-else>
          <div class="row">
            <button :disabled="pending || !cursors.length" @click="newer()">{{ t('Newer') }}</button>
            <span>{{ pageSummary(page.rows.length) }}</span>
            <button :disabled="pending || !page.more" @click="older">{{ t('Older') }}</button>
          </div>
          <p v-if="!page.rows.length">{{ t('No messages match.') }}</p>
          <div class="records" tabindex="0" ref="records">
            <div v-for="row in page.rows" :key="row.seq" :class="{ 'chat-striped': stripes.get(row.seq) }">
              <time><template v-if="!day">{{ row.day }}<br></template>{{ time.format(row.sent) }}</time>
              <span><ChatBadge v-for="(key,index) in row.badge_record?.keys" :key="key" :badge="key" :image="badgeImage(row.badge_record?.image_ids?.[index])" :subscription="row.badge_record?.subscription" fallback/><strong :style="{color:chatColor(row.color)}">{{ row.author || row.login }}</strong> <small v-if="row.login">@{{ row.login }}</small>　{{ row.text }}</span>
            </div>
          </div>
        </template>
      </template>
      <dialog ref="dialog" class="about-dialog" :aria-label="t('Confirm chat history settings')" @cancel="confirm=''">
        <p v-if="confirm === 'enable'">{{ t('Agree to store channels, public messages, author names, name colors, chat badges and subscription months, identifiers and times on this device in plain text? Guests and every signed-in account using the same data folder can search and clear them offline, and signing out does not delete them. When it exceeds the set capacity, the oldest messages are removed first. Disabling stops new recordings and keeps saved history. You can clear it separately.') }}</p>
        <p v-else-if="confirm === 'disable'">{{ t('Stop recording new messages? Saved history and capacity settings will be kept.') }}</p>
        <span v-else>{{ confirm === 'limit' ? t('Set capacity to {a} MB? Lowering the capacity may delete the oldest messages in the shared history.', { a: limit }) : t('This clears the history of every channel shared by guests and all accounts. Recording and capacity settings stay unchanged. This cannot be undone.') }}</span>
        <div class="row">
          <EditAction @click="confirm=''" autofocus/>
          <button v-if="confirm === 'enable'" :disabled="pending" @click="search(confirm)">{{ t('Agree and enable') }}</button>
          <EditAction v-else save type="button" :label="t('Confirm')" :disabled="pending" @click="search(confirm)"/>
        </div>
      </dialog>
    </template>
  </div>
</template>

<style scoped>
.archive form { display:grid; grid-template-columns:repeat(auto-fit,minmax(min(100%,210px),1fr)); align-items:end; gap:8px; }
.archive form label { display:grid; gap:3px; font-size:13px; min-width:0; }
.room { display:flex; width:100%; gap:12px; align-items:center; text-align:left; padding:10px 12px; justify-content:space-between; background:var(--sidebar); border:0; margin-bottom:4px; }
.room .channel-info,.archive .row strong { color:var(--text); overflow-wrap:anywhere; }
.room .handle,.archive .row small { color:var(--muted); }
.usage { padding:0 0 14px; border-bottom:1px solid var(--section-divider); color:var(--muted); font-size:13px; }
.usage > div:first-child { display:flex; justify-content:space-between; flex-wrap:wrap; gap:4px; margin-bottom:7px; }
.usage span { color:var(--control-text); font-variant-numeric:tabular-nums; }
.usage-track { height:7px; border-radius:8px; background:var(--archive-meter-track); overflow:hidden; }
.usage-track > div { height:100%; min-width:2px; border-radius:inherit; background:linear-gradient(90deg,var(--archive-meter-start),var(--accent)); }
@media (prefers-reduced-motion:no-preference) {
  .usage-track > div { transition:width 180ms ease; }
}
.archive .row { flex-wrap:wrap; gap:8px; }
.archive input:not([type=checkbox]) { width:100%; min-width:0; max-width:100%; height:32px; border:1px solid var(--border); background:var(--archive-input-surface); color:inherit; border-radius:5px; padding:4px 7px; }
.archive input[type=number] { width:132px; }
.archive .settings-path { flex:1 1 150px; min-width:0; color:var(--muted); font-size:13px; }
.archive button { white-space:nowrap; }
.archive .records { max-height:48vh; overflow:auto; font-size:13px; }
.records > div { display:flex; gap:10px; padding:6px 8px; overflow-wrap:anywhere; }
.records time { font:12px/1.7 ui-monospace,monospace; white-space:nowrap; }
.records time,.records small { color:var(--muted); }
.records strong { color:var(--accent); }
</style>
