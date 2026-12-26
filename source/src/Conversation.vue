<script setup lang="ts">
import ChatBadge, { type BadgeRecord } from './ChatBadge.vue'
import { locale, t } from './i18n'
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { X } from 'pulsoicon-vue/icons/x'
import { requestId } from './chatCommands'
import type { ProfileRoom } from './chatParts'
import type { Line } from './ChatLine.vue'

const props = defineProps<{ login:string; room:ProfileRoom; speaker:Line }>()
const emit = defineEmits<{close:[]}>()
const dialog = ref<HTMLDialogElement>()
const broadcaster = props.room.broadcaster
const user = props.speaker.user
interface RecordLine { badge_record?:BadgeRecord; id:string; text:string; sent:number; seq:number }
const saved = ref<RecordLine[]>([])
const loading = ref(false)
const more = ref(false)
const source = ref(t('This session'))
const current = computed(() => props.room.lines.filter(line => !line.notice && line.user === user))
const rows = computed(() => {
  const messages = new Map(saved.value.map(row => [row.id,row]))
  for (const line of current.value) {
    if (line.deleted) {
      messages.delete(line.id)
      continue
    }
    messages.set(line.id,{id:line.id,badge_record:{keys:line.badges,subscription:line.subscription},text:line.text,sent:Date.parse(line.timestamp ?? '') || 0,seq:0})
  }
  return [...messages.values()].sort((a,b) => b.sent-a.sent)
})
const date = new Intl.DateTimeFormat(locale.value,{year:'numeric',month:'2-digit',day:'2-digit',hour:'2-digit',minute:'2-digit',second:'2-digit',hour12:false})
let nonce = ''
let timer: ReturnType<typeof setTimeout>
function request() {
  if (loading.value || !window.casterLiveChat) return
  const last = saved.value.at(-1)
  nonce = requestId()
  loading.value = true
  timer = setTimeout(() => {
    nonce = ''
    loading.value = false
    source.value = t('Could not read stored history. Showing loaded messages')
  },5000)
  window.casterLiveChat({action:'conversation',login:props.login,user,nonce,before:last ? [last.sent,last.seq] : undefined})
}
function receive(event:Event) {
  const data = (event as CustomEvent).detail
  if (!nonce || data.nonce !== nonce || data.login !== props.login || data.broadcaster !== broadcaster || data.user !== user) return
  clearTimeout(timer)
  nonce = ''
  loading.value = false
  if (data.page) saved.value.push(...data.page.rows)
  else saved.value = []
  more.value = !!data.page?.more
  source.value = data.page ? t('This session and stored messages') : t('This session')
}
function close() { emit('close') }
watch(() => props.room, (room, old) => {
  if (room.broadcaster !== broadcaster || ['permission','signedout','evicted'].includes(room.phase)) return close()
  const ids = new Set(room.lines.filter(line => !line.deleted).map(line => line.id))
  if (old.lines.some(line => !line.deleted && !line.notice && line.user === user && !ids.has(line.id))) {
    clearTimeout(timer)
    saved.value = []
    loading.value = more.value = false
    nonce = ''
    if (current.value.some(line => !line.deleted)) request()
    else close()
  }
})
function archiveCleared(event:Event) {
  const channels = (event as CustomEvent<[string,string][]>).detail
  if (!channels) return close()
  if (!channels.some(([id]) => id === broadcaster)) return
  clearTimeout(timer)
  nonce = ''
  saved.value = []
  loading.value = more.value = false
  source.value = t('This session')
}
onMounted(() => {
  window.addEventListener('cw-conversation',receive)
  window.addEventListener('cw-archive-cleared',archiveCleared)
  dialog.value?.showModal()
  request()
})
onBeforeUnmount(() => {
  clearTimeout(timer)
  window.removeEventListener('cw-conversation',receive)
  window.removeEventListener('cw-archive-cleared',archiveCleared)
})
</script>

<template>
  <dialog ref="dialog" class="conversation about-dialog" aria-labelledby="conversation-title" @cancel.prevent="close" @keydown.esc.stop>
    <header>
      <h2 id="conversation-title">{{ t('Message history for {a}', { a: speaker.author }) }}</h2>
      <button :aria-label="t('Close message history')" @click="close"><X :size="17"/></button>
    </header>
    <p>#{{ login }} · {{ source }}</p>
    <div class="conversation-lines" tabindex="0">
      <div v-for="line in rows" :key="line.id">
        <time v-if="line.sent">{{ date.format(line.sent) }}</time>
        <span><ChatBadge v-for="key in line.badge_record?.keys" :key="key" :image="room.badges?.[key]" :badge="key" :subscription="line.badge_record?.subscription" fallback/>{{ line.text }}</span>
      </div>
      <p v-if="loading" role="status">{{ t('Loading messages…') }}</p>
      <button v-else-if="more" @click="request">{{ t('Load earlier messages') }}</button>
    </div>
  </dialog>
</template>

<style scoped>
.conversation[open] { display:flex; flex-direction:column; width:min(490px,94vw); max-height:82vh; padding:16px; }
header { padding:0; min-height:34px; flex-wrap:nowrap; display:flex; align-items:center; justify-content:space-between; gap:12px; }
h2 { font-size:17px; margin:0; overflow-wrap:anywhere; }
p { margin:6px 0 12px; font-size:13px; }
.conversation-lines { overflow:auto; overflow-wrap:anywhere; }
.conversation-lines div { border-top:1px solid var(--border); padding:9px 0; white-space:pre-wrap; }
time { display:block; color:var(--accent); font-size:12px; margin-bottom:4px; }
</style>
