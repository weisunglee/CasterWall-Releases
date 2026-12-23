<script setup lang="ts">
import { computed, onMounted, ref, shallowRef, watch } from 'vue'
import { Users } from 'pulsoicon-vue/icons/users'
import { Video } from 'pulsoicon-vue/icons/video'
import { Sword } from 'pulsoicon-vue/icons/sword'
import { Shield } from 'pulsoicon-vue/icons/shield'
import { Gem } from 'pulsoicon-vue/icons/gem'
import { Bot } from 'pulsoicon-vue/icons/bot'
import { Search } from 'pulsoicon-vue/icons/search'
import { RefreshCw } from 'pulsoicon-vue/icons/refresh-cw'
import { AtSign } from 'pulsoicon-vue/icons/at-sign'
import { Mail } from 'pulsoicon-vue/icons/mail'
import { t } from './i18n'
import { chatAuthor } from './chatAuthor'
import { requestChatUsers, useCommunityMembers, type CommunityMembers, type ChatUserList as List } from './chatUsers'

const roles = [
  { key:'broadcasters', badge:'broadcaster', title:t('Broadcaster'), icon:Video },
  { key:'moderators', badge:'moderator', title:t('Moderators'), icon:Sword },
  { key:'vips', badge:'vip', title:t('VIPs'), icon:Gem },
  { key:'staff', badge:'staff', title:t('Staff'), icon:Shield },
  { key:'chatbots', badge:'bot-badge', title:t('Chat bots'), icon:Bot },
  { key:'viewers', badge:'', title:t('Viewers'), icon:Users }
] as const
type Speaker = { user?:string; author_login?:string; author?:string; name?:string; badges?:string[]; notice?:unknown; deleted?:boolean }
const props = defineProps<{ login:string; lines:Speaker[]; badges?:Record<string,string>; mention?:boolean; whisper?:boolean; profiles?:boolean; community?:CommunityMembers }>()
const emit = defineEmits<{ profile:[user:string, author:string, login:string, anchor:{x:number; y:number}]; mention:[login:string]; whisper:[login:string]; close:[] }>()

const search = ref<HTMLInputElement>()
const query = ref('')
const request = shallowRef<ReturnType<typeof requestChatUsers>>()
const result = computed(() => request.value?.response.value?.list)
const globalBadges = computed(() => request.value?.response.value?.badges)
const community = useCommunityMembers(() => props.community)
const failedImages = ref(new Set<string>())
function refresh() {
  request.value = requestChatUsers(props.login)
}
watch(() => props.profiles, ready => {
  if (ready) request.value = requestChatUsers(props.login, true)
})
function openProfile(row: {id?:string; login:string; author:string}, event: MouseEvent) {
  if (!row.id) return
  const rect = (event.currentTarget as HTMLElement).getBoundingClientRect()
  emit('profile', row.id, row.author, row.login, {x:rect.left, y:rect.bottom})
}
onMounted(() => {
  search.value?.focus()
  void refresh()
})

function recent(): List {
  const seen = new Set<string>()
  const list: List = { count:0, broadcasters:[], moderators:[], vips:[], staff:[], chatbots:[], viewers:[] }
  for (let i = props.lines.length - 1; i >= 0; i--) {
    const line = props.lines[i]
    const login = line.author_login?.toLowerCase()
    if (line.notice || !login || seen.has(login)) continue
    seen.add(login)
    const person = { login, name:line.author || line.name }
    const groups = roles.filter(role => role.badge && line.badges?.some(key => key.startsWith(role.badge + '/')))
    for (const group of groups) list[group.key].push(person)
    if (!groups.length) list.viewers.push(person)
  }
  list.count = seen.size
  return list
}
const list = computed(() => result.value === null ? recent() : result.value)
const more = computed(() => {
  const data = list.value
  if (!data) return 0
  return data.count - new Set(roles.flatMap(role => data[role.key].map(user => user.login.toLowerCase()))).size
})
const speakerIds = computed(() => {
  const ids = new Map<string, string>()
  for (const line of props.lines) {
    if (!line.notice && !line.deleted && line.author_login && line.user) {
      ids.set(line.author_login.toLowerCase(), line.user)
    }
  }
  return ids
})
const groups = computed(() => {
  const term = query.value.trim().toLowerCase()
  const images = Object.entries(props.badges ?? {})
  return roles.map(role => {
    const image = role.badge && (images.find(([key]) => key.startsWith(role.badge + '/'))?.[1] ?? globalBadges.value?.[role.badge])
    const rows = []
    for (const person of list.value?.[role.key] ?? []) {
      const {login} = person
      const normalized = login.toLowerCase()
      const profile = request.value?.profiles.value[normalized]
      const author = profile?.displayName || person.name || login
      const label = chatAuthor(author, login)
      const index = label.toLowerCase().indexOf(term)
      if (index < 0) continue
      const id = profile && community.value && Object.hasOwn(community.value.ids, profile.id) ? profile.id : speakerIds.value.get(normalized)
      rows.push({login, author, id, label, index, end:index + term.length})
    }
    return {...role, rows, image}
  }).filter(group => group.rows.length)
})
</script>

<template>
  <section class="chat-users" :aria-label="t('Community')" @keydown.esc.stop="$emit('close')">
    <div class="users-tools">
      <label><Search size="0.9em" aria-hidden="true"/><input ref="search" type="search" v-model="query" :placeholder="t('Search users')" :aria-label="t('Search users')" autocomplete="off"></label>
      <span v-if="list" :title="t('Users in chat')"><Users size="0.9em" aria-hidden="true"/>{{ list.count }}</span>
      <button type="button" :disabled="result === undefined" :title="result === null ? t('Retry') : t('Refresh users')" :aria-label="result === null ? t('Retry') : t('Refresh users')" @click="refresh"><RefreshCw size="0.9em" aria-hidden="true"/></button>
    </div>
    <div class="users-list" tabindex="0">
      <div v-if="result === undefined" role="status">{{ t('Loading…') }}</div>
      <div v-else-if="result === null" role="status">{{ t('Could not load list. Showing recent chatters only.') }}</div>
      <section v-for="group in groups" :key="group.key" :data-group="group.key">
        <h3>
          <img v-if="group.image && !failedImages.has(group.image)" :src="group.image" alt="" referrerpolicy="no-referrer" @error="failedImages.add(group.image)">
          <component v-else :is="group.icon" size="1em" aria-hidden="true"/>
          {{ group.title }}<span>{{ group.rows.length }}</span>
        </h3>
        <div class="user-row" v-for="row in group.rows" :key="row.login">
          <component :is="profiles && row.id ? 'button' : 'span'" class="user-name"
            :type="profiles && row.id ? 'button' : undefined" :title="row.label"
            @click="profiles && openProfile(row, $event)">{{ row.label.slice(0,row.index) }}<mark v-if="row.end > row.index">{{ row.label.slice(row.index,row.end) }}</mark>{{ row.label.slice(row.end) }}</component>
          <button v-if="mention" type="button" :aria-label="t('Mention @{a}', {a:row.login})" :title="t('Mention')" @click="$emit('mention',row.login)"><AtSign size="0.9em" aria-hidden="true"/></button>
          <button v-if="whisper" type="button" :aria-label="t('Whisper to @{a}', {a:row.login})" :title="t('Whisper')" @click="$emit('whisper',row.login)"><Mail size="0.9em" aria-hidden="true"/></button>
        </div>
      </section>
      <div v-if="!query.trim() && more > 0" class="users-more">{{ t('{n} more viewers not listed', {n:more}) }}</div>
    </div>
  </section>
</template>

<style scoped>
.chat-users { flex: 1; min-height: 100px; display: flex; flex-direction: column; gap: 8px; color: var(--text); }
.users-tools, label, .users-tools span, h3, .user-row { display: flex; align-items: center; gap: 6px; }
.users-tools, h3, .users-more, [role=status] { color: var(--muted); }
label { flex: 1; min-width: 0; background: var(--input-surface); border: 1px solid var(--border); border-radius: 6px; padding-inline: 8px; }
input { width: 100%; min-width: 0; background: transparent; border: 0; padding: 5px 0; color: var(--text); font: inherit; }
label:focus-within { outline: 2px solid var(--accent); outline-offset: -2px; }
input:focus-visible { outline: none; }
input::placeholder { color: var(--muted); opacity: 1; }
button { display: grid; place-items: center; padding: 0; width: 30px; height: 30px; color: var(--text); }
.users-list { flex: 1; overflow: auto; border-top: 1px solid var(--row-hover); padding-top: 4px; }
h3 { font: inherit; margin: 6px 0 2px; }
h3 span { margin-left: auto; }
.users-tools span, h3 span, .users-more { font-variant-numeric: tabular-nums; }
img { width: 1em; height: 1em; border-radius: 3px; }
img, svg { flex-shrink: 0; }
.user-row, .users-more { padding: 3px 6px 3px calc(1em + 8px); }
.user-row { gap: 2px; min-height: 26px; border-radius: 5px; }
.user-row .user-name { flex: 1; min-width: 0; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
.user-row button:not(.user-name) { font: inherit; width: max(22px, 1.5em); height: max(22px, 1.5em); flex-shrink: 0; background: transparent; color: var(--muted); border: 0; opacity: 0; }
.user-row:has(button):is(:hover,:focus-within) { background: var(--row-hover); }
.user-row:is(:hover,:focus-within) button:not(.user-name) { opacity: 1; }
.user-row button:not(.user-name):is(:hover,:focus-visible) { color: var(--text); background: var(--control-hover); }
button.user-name { display: block; width: auto; height: auto; font: inherit; text-align: start; background: transparent; border: 0; }
button.user-name:is(:hover,:focus-visible) { text-decoration: underline; }
mark { background: color-mix(in srgb, var(--accent) 24%, var(--surface)); color: var(--text); border-radius: 2px; }
@media (hover:none) { .user-row button:not(.user-name) { opacity: 1; } }
</style>
