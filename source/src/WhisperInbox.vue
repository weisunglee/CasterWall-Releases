<script lang="ts">
export interface Peer { id: string; login: string; name: string }
export interface Whisper { id: string; text: string; timestamp: string; own: boolean }
export interface Thread { peer: Peer; messages: Whisper[]; unread: number }
export interface Notice { peer: Peer; message: Whisper }

const initials = new Intl.Segmenter(undefined, { granularity: 'grapheme' })
export function avatarInitial(name: string) {
  return initials.segment(name)[Symbol.iterator]().next().value?.segment.toUpperCase() ?? ''
}
</script>

<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import { ArrowLeft } from 'pulsoicon-vue/icons/arrow-left'
import { Check } from 'pulsoicon-vue/icons/check'
import { RotateCcw } from 'pulsoicon-vue/icons/rotate-ccw'
import { Plus } from 'pulsoicon-vue/icons/plus'
import { Search } from 'pulsoicon-vue/icons/search'
import { Trash } from 'pulsoicon-vue/icons/trash'
import { X } from 'pulsoicon-vue/icons/x'
import { locale, t } from './i18n'
import WhisperAvatar from './WhisperAvatar.vue'

const props = defineProps<{ actor: string; threads: Thread[]; recipient: string | null; busy: boolean; receiving: boolean | 'scope' | null; storageError: string }>()
const emit = defineEmits<{ back: []; close: []; open: [login: string]; remove: [id: string]; retry: []; reset: [] }>()
const query = ref('')
const confirming = ref(false)
const confirmingReset = ref(false)
function cancelConfirmation() {
  if (!confirming.value && !confirmingReset.value) return false
  confirming.value = confirmingReset.value = false
  return true
}
defineExpose({ cancelConfirmation })

const log = ref<HTMLElement>()
const thread = computed(() => props.threads.find(item => item.peer.login.toLowerCase() === props.recipient?.replace(/^@/, '').toLowerCase()))
const filtered = computed(() => {
  const search = query.value.trim().replace(/^@/, '').toLowerCase()
  return props.threads.filter(({peer}) => [peer.login, peer.name].some(value => value.toLowerCase().includes(search)))
})
const avatars = ref<Record<string, string>>({})
const peerIds = computed(() => [...new Set(props.threads.map(({ peer }) => peer.id))]
  .filter(id => /^\d{1,24}$/.test(id)).sort().join(','))
const pendingRetries = new Set<string>()
const retried = new Set<string>()
let retry: ReturnType<typeof setTimeout> | undefined
function requestAvatars(ids: string[]) {
  if (!props.actor) return
  for (let offset = 0; offset < ids.length; offset += 100) {
    window.casterLiveChat?.({ action: 'whisperavatars', actor: props.actor, ids: ids.slice(offset, offset + 100) })
  }
}
function refreshAvatars() {
  requestAvatars(peerIds.value ? peerIds.value.split(',') : [])
}
function receiveAvatars(event: Event) {
  const { actor, avatars: urls, failed } = (event as CustomEvent<{
    actor: string; avatars: Record<string, string>; failed?: string[]
  }>).detail
  if (!props.actor || actor !== props.actor) return
  const ids = new Set(peerIds.value.split(','))
  const received = Object.entries(urls).filter(([id]) => ids.has(id))
  for (const [id] of received) {
    pendingRetries.delete(id)
    retried.delete(id)
  }
  avatars.value = { ...avatars.value, ...Object.fromEntries(received.filter(([, url]) => url)) }
  const newFailures = failed?.filter(id => ids.has(id) && !pendingRetries.has(id) && !retried.has(id))
  if (!newFailures?.length) return
  for (const id of newFailures) pendingRetries.add(id)
  clearTimeout(retry)
  retry = setTimeout(() => {
    const current = new Set(peerIds.value.split(','))
    const ids = [...pendingRetries].filter(id => current.has(id))
    pendingRetries.clear()
    for (const id of ids) retried.add(id)
    requestAvatars(ids)
  }, 30_000)
}
function clearRetries() {
  clearTimeout(retry)
  pendingRetries.clear()
  retried.clear()
}
let refresh: ReturnType<typeof setInterval>
onMounted(() => {
  window.addEventListener('cw-whisper-avatars', receiveAvatars)
  refreshAvatars()
  refresh = setInterval(() => {
    clearRetries()
    refreshAvatars()
  }, 60 * 60 * 1000)
})
onUnmounted(() => {
  window.removeEventListener('cw-whisper-avatars', receiveAvatars)
  clearInterval(refresh)
  clearRetries()
})
watch(peerIds, refreshAvatars)
watch(() => props.actor, () => {
  avatars.value = {}
  clearRetries()
  refreshAvatars()
})
function last(item: Thread) { return item.messages.at(-1) }
function time(value: string) { return new Date(value).toLocaleTimeString(locale.value, { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' }) }
function day(value: string) { return new Date(value).toLocaleDateString(locale.value, { dateStyle: 'medium' }) }
function dayLabel(value: string) {
  const today = new Date()
  if (day(value) === day(today.toISOString())) return t('Today')
  today.setDate(today.getDate() - 1)
  if (day(value) === day(today.toISOString())) return t('Yesterday')
  return day(value)
}
function listTime(value: string) {
  const label = dayLabel(value)
  return label === t('Today') ? t('Today {a}', { a: time(value) }) : label
}
watch(() => props.recipient, () => { confirming.value = false })
watch(() => thread.value && last(thread.value)?.id, async () => {
  await nextTick()
  if (log.value) log.value.scrollTop = log.value.scrollHeight
}, { immediate: true })
</script>

<template>
  <section class="whisper-inbox" :aria-label="t('Whispers')">
    <header>
      <button v-if="recipient !== null" type="button" :disabled="busy" :aria-label="t('Back')" :title="t('Back')" @click="emit('back')"><ArrowLeft :size="16" aria-hidden="true"/></button>
      <WhisperAvatar v-if="thread" :key="thread.peer.id" :initial="avatarInitial(thread.peer.name)" :url="avatars[thread.peer.id]"/>
      <strong>{{ recipient === null ? t('Whispers') : thread?.peer.name || recipient || t('New whisper') }}</strong>
      <template v-if="recipient === null">
        <button type="button" :disabled="busy" :aria-label="t('New whisper')" :title="t('New whisper')" @click="emit('open', '')"><Plus :size="16" aria-hidden="true"/></button>
      </template>
      <template v-else-if="thread">
        <template v-if="confirming">
          <button type="button" :aria-label="t('Cancel')" :title="t('Cancel')" @click="confirming = false"><X :size="16" aria-hidden="true"/></button>
          <button type="button" :aria-label="t('Confirm deletion')" :title="t('Confirm deletion')" @click="confirming = false; emit('remove', thread.peer.id)"><Check :size="16" aria-hidden="true"/></button>
        </template>
        <button v-else type="button" :disabled="busy" :aria-label="t('Delete conversation')" :title="t('Delete conversation')" @click="confirming = true"><Trash :size="16" aria-hidden="true"/></button>
      </template>
      <button type="button" :aria-label="t('Close')" :title="t('Close')" @click="emit('close')"><X :size="16" aria-hidden="true"/></button>
    </header>
    <div v-if="receiving === false" class="whisper-status" role="status">
      {{ t('Whisper reception unavailable') }}
      <button type="button" :aria-label="t('Retry whisper reception')" :title="t('Retry whisper reception')" @click="emit('retry')"><RotateCcw :size="15" aria-hidden="true"/></button>
    </div>
    <small v-if="receiving === 'scope'" class="whisper-status" role="status">{{ t('Sign in again to receive whispers') }}</small>
    <div v-if="storageError" class="whisper-status" role="status">
      {{ storageError === 'read' || storageError === 'reset' ? t('Could not open this account’s local whispers. Delete this account’s whispers to start again.') : t('Could not save changes to local whispers.') }}
      <template v-if="storageError === 'read' || storageError === 'reset'">
        <template v-if="confirmingReset">
          <button type="button" :aria-label="t('Cancel')" :title="t('Cancel')" @click="confirmingReset = false"><X :size="16" aria-hidden="true"/></button>
          <button type="button" :aria-label="t('Confirm deletion')" :title="t('Confirm deletion')" @click="confirmingReset = false; emit('reset')"><Check :size="16" aria-hidden="true"/></button>
        </template>
        <button v-else type="button" :aria-label="t('Delete this account’s whispers')" :title="t('Delete this account’s whispers')" @click="confirmingReset = true"><Trash :size="16" aria-hidden="true"/></button>
      </template>
    </div>
    <template v-if="recipient === null">
      <label class="whisper-search"><Search :size="15" aria-hidden="true"/><input v-model="query" type="search" :aria-label="t('Search whispers')" :placeholder="t('Search whispers')"></label>
      <div class="whisper-list">
        <button v-for="item in filtered" :key="item.peer.id" class="whisper-row" type="button" @click="emit('open', item.peer.login)">
          <WhisperAvatar :initial="avatarInitial(item.peer.name)" :url="avatars[item.peer.id]"/>
          <span><strong>{{ item.peer.name }}</strong><small>{{ last(item)?.own ? t('You: {a}', { a: last(item)?.text ?? '' }) : last(item)?.text }}</small></span>
          <span><time v-if="last(item)" :datetime="last(item)?.timestamp">{{ listTime(last(item)!.timestamp) }}</time><span v-if="item.unread" class="whisper-dot" role="img" :aria-label="t('Unread whispers')"></span></span>
        </button>
      </div>
      <small class="whisper-availability">{{ t('Whispers arrive only while CasterWall is open') }}</small>
    </template>
    <div v-else ref="log" class="whisper-thread">
      <div class="whisper-messages">
        <template v-for="(message, index) in thread?.messages" :key="message.id || message.timestamp + index">
          <div v-if="index === 0 || day(message.timestamp) !== day(thread!.messages[index-1].timestamp)" class="whisper-day">{{ dayLabel(message.timestamp) }}</div>
          <div class="whisper-bubble" :class="{ own: message.own }">
            {{ message.text }}
            <time :datetime="message.timestamp">{{ time(message.timestamp) }}</time>
          </div>
        </template>
      </div>
    </div>
    <slot/>
  </section>
</template>
