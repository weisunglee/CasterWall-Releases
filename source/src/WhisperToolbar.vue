<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue'
import { MailLock } from 'pulsoicon-vue/icons/mail-lock'
import { SendHorizontal } from 'pulsoicon-vue/icons/send-horizontal'
import { t } from './i18n'
import { messageLength } from './chatDraft'
import { needsUpgrade, permissionPending, upgrade } from './oauth'
import { useChatPreferences } from './chatPreferences'
import EditAction from './EditAction.vue'
import WhisperInbox, { avatarInitial, type Thread, type Notice } from './WhisperInbox.vue'
import type { WhisperTarget } from './whisperPanel'

const { fontClass, fontFamily } = useChatPreferences()
const props = defineProps<{ chatBlocked: () => boolean; suppressed: boolean; leaveImmersive: () => Promise<boolean> }>()
const emit = defineEmits<{ open: [] }>()
const panel = ref<HTMLElement>()
const inbox = ref<InstanceType<typeof WhisperInbox>>()
const inboxOpen = ref(false)
const inboxActor = ref('')
const receivingWhispers = ref<boolean | 'scope' | null>(null)
const whisperStorageError = ref('')
const privateMode = ref(false)
const recipientConfirmed = ref(false)
const recipient = ref('')
const secret = ref('')
const privateTo = ref<HTMLInputElement>()
const privateBody = ref<HTMLTextAreaElement>()
const commandStatus = ref('')
const pending = ref('')
const busy = computed(() => !!pending.value)
const whisperBlocked = computed(() => busy.value || permissionPending.value || props.chatBlocked())
let deletingWhisper = ''
let resultTimer: ReturnType<typeof setTimeout>

const whisperButton = ref<HTMLButtonElement>()
const whispers = shallowRef<Thread[]>([])
const whisperToast = ref<Notice | null>(null)
const whisperUnread = computed(() => whispers.value.reduce((total, item) => total + item.unread, 0))
const activeWhisper = computed(() => privateMode.value && recipientConfirmed.value && whispers.value.find(item =>
  item.peer.login.toLowerCase() === recipient.value.replace(/^@/, '').toLowerCase()))
let toastTimer: ReturnType<typeof setTimeout>
function inboxRequest(change: { read?: string; delete?: string; retry?: boolean; reset?: boolean } = {}) {
  const actor = inboxActor.value
  if (actor) window.casterLiveChat?.({ action: 'inbox', actor, ...change })
}
function reconnectChatOnline() {
  inboxRequest({ retry: true })
}
function reloadWhispers() {
  whisperToast.value = null
  inboxRequest()
}
function receiveWhispers(event: Event) {
  const detail = (event as CustomEvent<{actor: string; conversations?: Thread[]; updated?: Thread[]; appended?: Notice & { length: number; unread: number }; removed?: string[]; promote?: string; notice?: Notice; receiving?: boolean | 'scope' | null; storage_error?: string | null}>).detail
  if (!inboxActor.value || detail.actor !== inboxActor.value) return
  if (detail.conversations) whispers.value = detail.conversations
  if (detail.updated || detail.removed || detail.appended) {
    const updated = new Map(detail.updated?.map(thread => [thread.peer.id, thread]))
    if (detail.appended) {
      const { peer, message, length, unread } = detail.appended
      const previous = whispers.value.find(thread => thread.peer.id === peer.id)
      updated.set(peer.id, { peer, unread, messages: [...(previous?.messages ?? []), message].slice(-length) })
    }
    const promoted = detail.promote ? updated.get(detail.promote) : undefined
    const retained = whispers.value.filter(thread => thread.peer.id !== promoted?.peer.id && !detail.removed?.includes(thread.peer.id))
    whispers.value = [...(promoted ? [promoted] : []), ...retained.map(thread => updated.get(thread.peer.id) ?? thread)]
  }
  if ('receiving' in detail) receivingWhispers.value = detail.receiving ?? null
  if ('storage_error' in detail) whisperStorageError.value = detail.storage_error ?? ''
  if (deletingWhisper && (detail.removed?.includes(deletingWhisper) || (detail.conversations && !detail.conversations.some(item => item.peer.id === deletingWhisper)))) {
    deletingWhisper = ''
    if (privateMode.value) backWhisper()
  } else if (detail.storage_error) {
    deletingWhisper = ''
  }
  if (!detail.notice || inboxOpen.value || props.suppressed) return
  whisperToast.value = detail.notice
  clearTimeout(toastTimer)
  toastTimer = setTimeout(() => { whisperToast.value = null }, 5000)
}
function deleteWhisper(id: string) {
  deletingWhisper = id
  inboxRequest({ delete: id })
}
function resetInbox() {
  clearTimeout(toastTimer)
  whispers.value = []
  receivingWhispers.value = null
  whisperStorageError.value = ''
  deletingWhisper = ''
  whisperToast.value = null
  close(false)
}
watch(() => activeWhisper.value && activeWhisper.value.unread ? activeWhisper.value.peer.id : '', id => {
  if (id) inboxRequest({ read: id })
})

function show() {
  inboxOpen.value = true
  whisperToast.value = null
  emit('open')
}

function openInboxThread(login: string, text = '') {
  if (props.suppressed || whisperBlocked.value || !inboxActor.value) return false
  show()
  privateMode.value = true
  recipient.value = login
  recipientConfirmed.value = !!login
  secret.value = text
  commandStatus.value = ''
  nextTick(() => (login ? privateBody : privateTo).value?.focus())
  return true
}

function backWhisper() {
  privateMode.value = false
  recipientConfirmed.value = false
  recipient.value = secret.value = commandStatus.value = ''
  nextTick(() => panel.value?.focus())
}

function close(restore = true) {
  if (!inboxOpen.value) return
  inboxOpen.value = false
  backWhisper()
  if (restore) whisperButton.value?.focus({ preventScroll: true })
}
defineExpose({ close })
watch(() => props.suppressed, suppressed => {
  if (!suppressed) return
  close(false)
  clearTimeout(toastTimer)
  whisperToast.value = null
})

function toggle() {
  if (inboxOpen.value) return close()
  show()
  nextTick(() => panel.value?.focus())
}

async function openTarget(event: Event) {
  const { actor, recipient, text } = (event as CustomEvent<WhisperTarget>).detail
  if (!inboxActor.value || actor !== inboxActor.value || whisperBlocked.value) return
  event.preventDefault()
  if (props.suppressed && !await props.leaveImmersive()) return
  if (actor === inboxActor.value) openInboxThread(recipient, text)
}

function outside(event: Event) {
  if (inboxOpen.value && event.target instanceof Node &&
      !whisperButton.value?.contains(event.target) && !panel.value?.contains(event.target)) close(false)
}

function escape(event: KeyboardEvent) {
  if (!inboxOpen.value || event.key !== 'Escape' || event.isComposing) return
  event.preventDefault()
  event.stopPropagation()
  if (inbox.value?.cancelConfirmation() || busy.value) return
  close()
}

function account(event: Event) {
  const { owner } = (event as CustomEvent<{ owner?: string | null }>).detail
  const actor = window.casterLiveChat ? owner ?? '' : ''
  if (actor === inboxActor.value) return
  logout()
  inboxActor.value = actor
  inboxRequest()
}

function logout() {
  inboxActor.value = pending.value = ''
  clearTimeout(resultTimer)
  resetInbox()
}

function send() {
  if (busy.value || permissionPending.value || !inboxActor.value) return
  if (!/^@?[a-z0-9_]{1,25}$/i.test(recipient.value) || !secret.value.trim() || messageLength(secret.value) > 500) {
    commandStatus.value = t('Check the recipient and the whisper length.')
    return
  }
  if (/[\p{Cc}\u2028\u2029]/u.test(secret.value)) {
    commandStatus.value = t('Whispers cannot contain line breaks or control characters.')
    return
  }
  confirmRecipient()
  const nonce = crypto.randomUUID()
  pending.value = nonce
  commandStatus.value = ''
  resultTimer = setTimeout(() => {
    pending.value = ''
    commandStatus.value = t('No response from Twitch. Try again later.')
  }, 25000)
  window.casterLiveChat?.({ action: 'sendwhisper', actor: inboxActor.value, nonce,
    recipient: recipient.value.replace(/^@/, '').toLowerCase(), text: secret.value })
}

function result(event: Event) {
  const { nonce, error } = (event as CustomEvent<{ nonce: string; error?: string }>).detail
  if (!pending.value || nonce !== pending.value) return
  clearTimeout(resultTimer)
  pending.value = ''
  commandStatus.value = error || t('Whisper submitted')
  if (!error) {
    secret.value = ''
    nextTick(() => privateBody.value?.focus())
  }
}
function recipientInput(event: Event) {
  recipientConfirmed.value = false
  const input = event.target as HTMLInputElement
  const parts = input.value.match(/^(@?[a-z0-9_]{1,25})\s+(.*)$/i)
  if (parts && !(event as InputEvent).isComposing && !secret.value) {
    recipient.value = parts[1]
    secret.value = parts[2]
    nextTick(() => privateBody.value?.focus())
  }
}
function privatePaste(event: ClipboardEvent) {
  if (/[\p{Cc}\u2028\u2029]/u.test(event.clipboardData?.getData('text/plain') ?? '')) {
    event.preventDefault()
    commandStatus.value = t('Whispers cannot contain line breaks or control characters.')
  }
}
function confirmRecipient() {
  if (!/^@?[a-z0-9_]{1,25}$/i.test(recipient.value.trim())) return
  recipient.value = recipient.value.trim()
  recipientConfirmed.value = true
  nextTick(() => privateBody.value?.focus())
}
function privateKey(event: KeyboardEvent) {
  if (event.target !== privateTo.value && event.target !== privateBody.value) return
  if (event.isComposing || event.keyCode === 229) return
  event.preventDefault()
  if (event.repeat) return
  if (event.target === privateTo.value) confirmRecipient()
  else send()
}

window.addEventListener('cw-account', account)
onMounted(() => {
  window.addEventListener('cw-chat-logout', logout)
  window.addEventListener('cw-open-whisper', openTarget)
  window.addEventListener('cw-whispers', receiveWhispers)
  window.addEventListener('cw-whispers-cleared', reloadWhispers)
  window.addEventListener('cw-whisper-result', result)
  window.addEventListener('online', reconnectChatOnline)
  document.addEventListener('pointerdown', outside, true)
  document.addEventListener('focusin', outside, true)
  window.addEventListener('keydown', escape, true)
})
onBeforeUnmount(() => {
  window.removeEventListener('cw-account', account)
  window.removeEventListener('cw-chat-logout', logout)
  window.removeEventListener('cw-open-whisper', openTarget)
  window.removeEventListener('cw-whispers', receiveWhispers)
  window.removeEventListener('cw-whispers-cleared', reloadWhispers)
  window.removeEventListener('cw-whisper-result', result)
  window.removeEventListener('online', reconnectChatOnline)
  document.removeEventListener('pointerdown', outside, true)
  document.removeEventListener('focusin', outside, true)
  window.removeEventListener('keydown', escape, true)
  clearTimeout(resultTimer)
  clearTimeout(toastTimer)
})
</script>

<template>
  <button v-if="inboxActor" ref="whisperButton" class="whisper-entry" type="button" aria-controls="whispers" :aria-expanded="inboxOpen"
    :aria-label="whisperUnread ? t('Whispers ({a} unread)', { a: whisperUnread }) : t('Whispers')"
    :title="whisperUnread ? t('Whispers ({a} unread)', { a: whisperUnread }) : t('Whispers')"
    :disabled="whisperBlocked" @click="toggle">
    <MailLock :size="18" aria-hidden="true"/><span v-if="whisperUnread" class="whisper-count" aria-hidden="true">{{ whisperUnread }}</span>
  </button>
  <Teleport defer to=".wall-row">
    <div v-if="inboxOpen" id="whispers" ref="panel" tabindex="-1">
      <WhisperInbox ref="inbox" :actor="inboxActor" :threads="whispers" :recipient="privateMode ? (recipientConfirmed ? recipient : '') : null"
        :receiving="receivingWhispers" :storage-error="whisperStorageError" :busy="busy || permissionPending"
        @back="backWhisper" @close="close()" @open="openInboxThread" @remove="deleteWhisper"
        @retry="inboxRequest({ retry: true })" @reset="inboxRequest({ reset: true })">
        <form v-if="privateMode" class="private-compose" @submit.prevent="send" @keydown.enter="privateKey">
          <label v-show="!activeWhisper">{{ t('Whisper to') }}<input ref="privateTo" :class="fontClass" :style="{ fontFamily }" v-model="recipient" @input="recipientInput" @paste="privatePaste" autocomplete="off" :placeholder="t('Twitch login')" :disabled="busy"><EditAction v-if="!recipientConfirmed" save type="button" :label="t('Confirm recipient')" @click="confirmRecipient"/></label>
          <div class="private-body" :class="fontClass" :style="{ fontFamily }">
            <span aria-hidden="true">{{ secret }} </span>
            <textarea ref="privateBody" v-model="secret" autocomplete="off" spellcheck="false" :aria-label="t('Whisper text')" :placeholder="t('Whisper message')" :disabled="busy" rows="2" @paste="privatePaste"></textarea>
          </div>
          <div><small>{{ messageLength(secret) }} / 500</small>
            <EditAction @click="backWhisper"/>
            <button type="submit" :disabled="busy || permissionPending || !recipient.trim() || !secret.trim() || messageLength(secret) > 500" :aria-label="t('Send whisper')" :title="t('Send whisper')">
              <SendHorizontal :size="16" aria-hidden="true"/>
            </button>
          </div>
        </form>
        <button v-if="privateMode && needsUpgrade" type="button" :disabled="permissionPending" @click="upgrade">{{ t('Grant missing permissions') }}</button>
        <small v-if="busy || commandStatus" class="command-status" role="status">{{ busy ? t('Waiting for Twitch…') : commandStatus }}</small>
      </WhisperInbox>
    </div>
    <button v-if="whisperToast" type="button" class="whisper-toast" @click="openInboxThread(whisperToast.peer.login)">
      <span class="whisper-avatar" aria-hidden="true">{{ avatarInitial(whisperToast.peer.name) }}</span>
      <span><strong>{{ whisperToast.peer.name }}</strong><small>{{ whisperToast.message.text }}</small></span>
    </button>
  </Teleport>
</template>
