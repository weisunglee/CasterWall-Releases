<script setup lang="ts">
import { locale, t } from './i18n'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue'

import { menu as contextActions, offer } from './contextMenu'
import { Settings } from 'pulsoicon-vue/icons/settings'
import { needsUpgrade, permissionPending, upgrade, cancelUpgrade } from './oauth'
import ChannelGroups from './ChannelGroups.vue'
import type { DragItem, GroupTarget } from './channelGroups'
import ChannelCategory from './ChannelCategory.vue'
import PanelLeft from './PanelLeft.vue'
import { useGuest } from './useGuest'
import { useChannelSearch, type SearchRow } from './useChannelSearch'
import type { Channel } from './channels'

const props = defineProps<{ visibleLogins:string[]; guestChannels:SearchRow[]; expanded: boolean; target?:GroupTarget; grabbing:boolean; drag:DragItem | null }>()
const mine = ref<InstanceType<typeof ChannelGroups>>()

interface Profile { id:string; login: string; display_name: string; profile_image_url: string }
interface List { discovery_stale?:boolean; group_live?:Channel[]; profile: Profile; live: Channel[]; offline: Channel[]; complete: boolean; discovery: {state: 'loading' | 'ready' | 'error'; rows?: Channel[]} }
type Phase = 'starting' | 'out' | 'pending' | 'loading' | 'in' | 'error' | 'locked' | 'storage' | 'removing'
interface Account { guest?:boolean; owner?:string|null; phase: Phase; message: string; data: List | null }
type Command = 'settings' | 'reviewupdate' | 'restorewindows' | 'focusmain' | 'login' | 'logout' | 'refresh' | 'cancel' | 'sync' | 'datafolder' | 'choosefolder' | 'exportsettings' | 'importsettings' | 'clearlocal' | 'deletewhispers' | 'playererror' | 'livealertemitted' | 'livealertbaseline' | 'livealertdisabled' | 'livealertnotransition' | 'livealertinvalidsnapshot' | 'playeroffline' | 'playerstarted' | 'playerstalled' | 'playerqualityauto' | 'playerqualitymanual' | 'wallzoomin' | 'wallzoomout' | 'wallfullscreenon' | 'wallfullscreenoff' | 'openapplogs' | 'exportapplogs' | 'opensponsor' | 'opengithubsource' | 'starreminderuse' | 'starreminderread' | 'starreminderopen' | 'starreminderclose' | 'starreminderenable' | 'starreminderdisable' | 'openofficialwebsite' | 'openplugincatalog' | 'colorpanel' | 'checkupdate' | 'installupdate' | 'locale-zh-TW' | 'locale-en' | 'wall'
declare global { interface Window { casterAccount?: (command: Command) => void } }
const emit = defineEmits<{ session:[guest:boolean,owner:string|null]; names: [names: Map<string, string>]; avatars: [avatars: Map<string, string>]; notify: [message: string]; choose: [login: string]; add: [item: DragItem]; toggle: []; cancel: []; grab: [event: PointerEvent, item: DragItem]; nativeGrab: [event: DragEvent, item: DragItem] }>()
const menuOpen = ref(false)
const gear = ref<HTMLButtonElement>()
const menu = ref<HTMLDivElement>()

function closeMenu(restoreFocus = false) {
  menuOpen.value = false
  if (restoreFocus) gear.value?.focus()
}

async function toggleMenu() {
  if (menuOpen.value) return closeMenu(true)
  menuOpen.value = true
  await nextTick()
  menu.value?.querySelector('button')?.focus()
}

function dismissOutside(event: PointerEvent) {
  if (menuOpen.value && event.target instanceof Node &&
      !gear.value?.contains(event.target) && !menu.value?.contains(event.target)) closeMenu()
}

function leaveMenu(event: FocusEvent) {
  if (event.relatedTarget instanceof Node &&
      !gear.value?.contains(event.relatedTarget) && !menu.value?.contains(event.relatedTarget)) closeMenu()
}

function menuAction(action: 'settings' | 'login' | 'logout') {
  closeMenu(true)
  if (action === 'settings' && !window.ipc) {
    window.open('/?settings', 'cw-settings', 'popup,width=760,height=560')
    return
  }
  command(action)
}

const state = shallowRef<Account>({ phase: 'starting', message: '', data: null })
const profileChannel = computed<SearchRow | undefined>(() => {
  const profile = state.value.data?.profile
  if (profile) return {broadcaster_id:profile.id, login:profile.login, name:profile.display_name, avatar:profile.profile_image_url}
})
const available = ref(false)
const list = ref<HTMLElement>()
const limits = ref([50, 50, 20])
const opened = ref([true, true, true])
const busy = computed(() => ['starting', 'loading', 'pending', 'removing'].includes(state.value.phase))
const counts = new Intl.NumberFormat(locale.value)
function liveAudience(count?: number | null) {
  if (count == null) return t('Live, viewer count unknown')
  if (count === 1) return t('Live, 1 viewer')
  return t('Live, {a} viewers', { a: counts.format(count) })
}

function accountId(account:Account) { return account.owner ?? null }
const owner = computed(() => accountId(state.value))
const guest = computed(() => state.value.guest === true)
const members = computed(()=>mine.value?.members ?? [])
const {known,popular,recentRows,loaded,state:popularState,remember,refresh} = useGuest(guest,members,computed(()=>props.visibleLogins),message=>emit('notify',message))
defineExpose({mine,remember,known})
const publicRows = computed(()=>[...known.value.values()])
const groupOffline = computed(()=>guest.value ? publicRows.value.filter(row=>!row.is_live) : state.value.data?.offline ?? [])
watch(publicRows,rows=>{
  if (!guest.value) return
  emit('names',new Map(rows.map(row=>[row.login,row.name])))
  emit('avatars',new Map(rows.map(row=>[row.login,row.avatar])))
})
const groupLive = computed(() => {
  if (guest.value) return publicRows.value.filter(row=>row.is_live)
  const data = state.value.data
  if (!data || state.value.phase !== 'in') return []
  return [...data.live,...(data.discovery_stale ? [] : data.discovery.rows ?? []),...(data.group_live ?? [])]
})
const local = computed<SearchRow[]>(() => {
  const data = state.value.data
  if (guest.value) return [...publicRows.value,...members.value,...recentRows.value,...props.guestChannels]
  if (!data) return members.value
  return [
    ...data.live.map(row => ({...row,is_live:true})),
    ...data.offline.map(row => ({...row,is_live:data.complete ? false : undefined})),
    ...(data.discovery.rows ?? []).map(row => ({...row,is_live:!data.discovery_stale || undefined})),
    ...(data.group_live ?? []).map(row => ({...row,is_live:true})),
    ...members.value
  ]
})
const searchable = computed(() => owner.value ? ['in','error'].includes(state.value.phase) : guest.value && state.value.phase !== 'pending')
const {query,composing,term,matches,status,exact,retry} = useChannelSearch(owner,local,searchable)
const groups = computed(() => {
  const data = state.value.data
  if (term.value) return [{
    title: t('Search results'),
    rows: matches.value,
    remaining:0,
    empty: composing.value ? t('Finish typing first.') : !searchable.value ? t('Checking sign-in status…') :
      status.value === 'loading' ? t('Searching Twitch…') : status.value === 'failed' ? t('Could not search Twitch.') :
      matches.value.length ? '' : t('No matching channels found.')
  }]
  if (guest.value) return [
    {title:t('Recently watched'),rows:recentRows.value,remaining:0,empty:loaded.value ? t('Channels you add appear here.') : t('Reading…')},
    {title:t('Popular Chinese streams'),rows:popular.value,remaining:0,empty:popularState.value === 'failed' ? t('Could not load popular Chinese streams.') : popularState.value === 'loading' ? t('Loading popular Chinese streams…') : t('No streams right now.')}
  ]
  if (!data) return []
  return [data.live, data.offline, data.discovery.rows ?? []].map((rows, index) => ({
    title: [t('Live'), t('Offline'), t('Other streams')][index],
    rows: rows.slice(0, limits.value[index]).map(row => ({...row,is_live:index !== 1 ? true : data.complete ? false : undefined})),
    remaining: rows.length - limits.value[index],
    empty: index === 2 && data.discovery.state === 'error' ? t('Could not load popular Chinese streams.') : t('No channels yet.')
  }))
})
function chooseChannel(login:string) {
  emit('choose',login)
}
function offerChannel(event:MouseEvent | KeyboardEvent, channel:SearchRow) {
  if (mine.value) return mine.value.offerChannel(event,channel)
  offer(event,'Add stream',() => emit('add',{type:'channel',channel,name:channel.name}),undefined,channel.login)
}
watch(term, () => {
  limits.value = [50, 50, 20]
  list.value?.scrollTo(0,0)
  list.value?.querySelector('.search-results')?.scrollTo(0,0)
})
function command(action: Command) { window.casterAccount?.(action) }
function ready() { available.value = !!window.casterAccount; if (available.value) command('sync') }
function receive(event: Event) {
  const update = (event as CustomEvent<Account>).detail
  const focused = document.activeElement instanceof HTMLElement ? document.activeElement.dataset.channel : null
  const names = new Map<string, string>()
  const avatars = new Map<string, string>()
  if (update.data) {
    const profile = update.data.profile
    names.set(profile.login, profile.display_name)
    if (profile.profile_image_url) avatars.set(profile.login, profile.profile_image_url)
    for (const group of [update.data.live, update.data.offline, update.data.discovery.rows ?? [],update.data.group_live ?? []]) {
      for (const channel of group) {
        names.set(channel.login, channel.name)
        if (channel.avatar) avatars.set(channel.login, channel.avatar)
      }
    }
  }
  const wasGuest = guest.value
  if (owner.value !== accountId(update) || (!owner.value && update.phase !== state.value.phase)) {
    contextActions.value = undefined
    emit('cancel')
    composing.value = false
    query.value = ''
  }
  state.value = update
  if (!guest.value || !wasGuest) {
    emit('names',names)
    emit('avatars',avatars)
  }
  emit('session',guest.value,owner.value)
  if (focused) nextTick(() => {
    if (document.activeElement === document.body) document.querySelector<HTMLElement>(`[data-channel="${CSS.escape(focused)}"]`)?.focus({preventScroll:true})
  })
}
function permissionResult(event: Event) {
  const { message } = (event as CustomEvent<{ message: string }>).detail
  if (message) emit('notify', message)
}
onMounted(() => {
  window.addEventListener('cw-chat-permissions', permissionResult)
  window.addEventListener('pointerdown', dismissOutside)
  window.addEventListener('cw-account', receive)
  window.addEventListener('cw-ready', ready)
  ready()
})
onBeforeUnmount(() => {
  window.removeEventListener('cw-chat-permissions', permissionResult)
  window.removeEventListener('pointerdown', dismissOutside)
  window.removeEventListener('cw-account', receive)
  window.removeEventListener('cw-ready', ready)
})
</script>

<template>
  <aside id="channels" :class="{ 'menu-open': menuOpen }" :aria-label="t('Channel sidebar')">
    <div class="brand"><img src="/app-icon.png" alt="" width="46" height="46"/><strong v-if="expanded">CasterWall</strong></div>
    <div class="account-panel">
      <button type="button" class="sidebar-toggle" :title="expanded ? t('Collapse channel sidebar') : t('Expand channel sidebar')" :aria-label="expanded ? t('Collapse channel sidebar') : t('Expand channel sidebar')" :aria-expanded="expanded" aria-controls="channel-content" @click="closeMenu(); emit('toggle')"><PanelLeft/></button>
      <template v-if="expanded">
      <button v-if="profileChannel" type="button" class="identity" :data-channel="profileChannel.broadcaster_id"
        @contextmenu="offerChannel($event,profileChannel)" @keydown.shift.f10="offerChannel($event,profileChannel)"
        @dblclick="chooseChannel(profileChannel.login)" @click="$event.detail === 0 && chooseChannel(profileChannel.login)">
        <span class="avatar profile-avatar">
          {{ profileChannel.name.slice(0, 1) }}
          <img v-if="profileChannel.avatar" :key="profileChannel.avatar" :src="profileChannel.avatar" alt="" referrerpolicy="no-referrer" @error="($event.target as HTMLImageElement).hidden = true"/>
        </span>
        <span class="identity-text"><strong>{{ profileChannel.name }}</strong><small>@{{ profileChannel.login }}</small></span>
      </button>

      <button v-if="state.phase === 'out' || state.phase === 'starting'" :disabled="!available || state.phase === 'starting'" class="login" @click="command('login')">{{ t('Sign in to Twitch') }}</button>
      <button v-else-if="state.phase === 'pending'" @click="command('cancel')">{{ t('Cancel sign-in') }}</button>
      <button v-else-if="['locked', 'storage'].includes(state.phase)" @click="command('refresh')">{{ t('Retry credential access') }}</button>
      <button v-if="permissionPending" class="account-grant" type="button" @click="cancelUpgrade">{{ t('Cancel authorization') }}</button>
      <button v-else-if="needsUpgrade && ['in', 'error'].includes(state.phase)" type="button" class="login account-grant"
        :title="t('Authorize chat, whispers, moderation and broadcaster features for the current account in one step')" @click="upgrade">{{ t('Grant missing permissions') }}</button>
      <button v-if="state.phase === 'storage'" @click="command('logout')">{{ t('Clear saved sign-in') }}</button>
      </template>
    </div>
    <div v-show="expanded" id="channel-content">
      <p v-if="state.message" class="account-note" role="status">{{ state.message }}</p>
      <template v-if="state.data || guest || owner">
      <div class="searchbox"><label for="channel-search">{{ t('Search channels') }}</label><input id="channel-search" :key="owner ?? 'guest'" type="search" v-model="query" maxlength="100" @compositionstart="composing = true" @compositionend="composing = false" @change="composing = false" :placeholder="t('Search by name or login')" autocomplete="off"/></div>
      <div class="channel-list" :class="{searching:term}" ref="list">
      <ChannelGroups v-if="owner || guest" ref="mine" :key="owner ?? 'guest'" :owner="owner ?? 'guest'"
        :grabbing="grabbing" :live="groupLive" :offline="groupOffline"
        :target="target" :drag="drag" @grab="(...args) => emit('grab',...args)" @choose="emit('choose',$event)" @add="emit('add',$event)" @notify="emit('notify',$event)"/>
      <section v-for="(group,index) in groups" :key="group.title" :class="{'search-results':term}" :aria-label="group.title">
      <h2 v-if="term" class="list-head">{{ group.title }}</h2>
      <h2 v-else class="group-heading"><button class="list-head" :aria-expanded="opened[index]" :aria-controls="'group-' + index" @click="opened[index] = !opened[index]">{{ group.title }}<span aria-hidden="true">{{ opened[index] ? '−' : '+' }}</span></button></h2>
      <div :id="'group-' + index" v-show="term || opened[index]">
      <p v-if="!term && !group.rows.length" class="account-note" role="status">{{ group.empty }}</p>
      <button v-if="guest && !term && index === 1 && popularState === 'failed'" class="more" @click="refresh">{{ t('Retry loading') }}</button>
      <ul>
        <li v-for="channel in group.rows" :key="channel.login">
          <button class="channel-row" @contextmenu="offerChannel($event,channel)" @keydown.shift.f10="offerChannel($event,channel)" :data-channel="channel.broadcaster_id" :class="{offline: channel.is_live === false}" :draggable="!guest && !term && index < 2" @pointerdown="emit('grab',$event,{type:'channel',channel,name:channel.name,avatar:channel.avatar})" @dragstart="!guest && !term && index < 2 ? emit('nativeGrab',$event,{type:'channel',channel,name:channel.name,avatar:channel.avatar}) : $event.preventDefault()" @dblclick="chooseChannel(channel.login)" @click="$event.detail === 0 && chooseChannel(channel.login)">
            <span class="avatar">{{ channel.name.slice(0,1) }}<img v-if="channel.avatar" :key="channel.avatar" :src="channel.avatar" alt="" loading="lazy" referrerpolicy="no-referrer" @error="($event.target as HTMLImageElement).hidden = true"/></span>
            <span class="channel-info"><strong :title="channel.name">{{ channel.name }}</strong>
              <small v-if="channel.name !== channel.login" class="handle">@{{ channel.login }}</small>
              <ChannelCategory v-if="channel.is_live" :key="channel.game_name" :label="channel.game_name || t('No category')"/>
            </span>
            <span v-if="channel.is_live" class="audience" :aria-label="liveAudience(channel.viewer_count)"><i></i>{{ channel.viewer_count == null ? t('Live') : counts.format(channel.viewer_count) }}</span>
            <span v-else class="stream-state">{{ channel.is_live === false ? t('Offline') : t('Unconfirmed') }}</span>
          </button>
        </li>
      </ul>
      <p v-if="term && group.empty" class="account-note" role="status">{{ group.empty }}</p>
      <button v-if="term && mine?.loadFailed" class="more" @click="mine.load()">{{ t('Retry reading groups') }}</button>
      <template v-if="term && searchable && !composing && ['failed','empty'].includes(status)">
        <button v-if="status === 'failed'" class="more" @click="retry">{{ t('Retry search') }}</button>
        <button v-if="!matches.length && exact" class="more" @click="emit('choose',exact)">{{ t('Add @{a} directly', { a: exact }) }}</button>
      </template>
      <button v-if="group.remaining > 0" class="more" @click="limits[index] += 50"><span>{{ t('Show more channels') }}</span> <span class="remaining">{{ t('{a} left', { a: group.remaining }) }}</span></button>
      </div>
      </section>
      </div>
      </template>
    </div>
    <div class="sidebar-footer" @focusout="leaveMenu" @keydown.esc.stop.prevent="closeMenu(true)">
      <button ref="gear" class="gear" type="button" :aria-label="t('Menu')" :title="t('Menu')"
        :aria-expanded="menuOpen" aria-controls="sidebar-actions" @click="toggleMenu">
        <Settings :size="18" :animated="false"/><span v-if="expanded || menuOpen">{{ t('Menu') }}</span>
      </button>
      <div v-show="menuOpen" id="sidebar-actions" ref="menu" class="sidebar-actions">
        <button type="button" @click="menuAction('settings')">{{ t('Settings') }}</button>
        <button v-if="['in', 'error', 'loading', 'storage'].includes(state.phase)" type="button" @click="menuAction('logout')">{{ t('Sign out') }}</button>
        <button v-else type="button" :disabled="!available || busy || state.phase !== 'out'" @click="menuAction('login')">{{ t('Sign in') }}</button>
      </div>
    </div>
  </aside>
</template>
