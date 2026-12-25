<script setup lang="ts">
import { openChatLink } from './chatLinks'
import { parseChannel } from './wall'
import ChatBadge from './ChatBadge.vue'
import { locale, t } from './i18n'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, useId, watch } from 'vue'
import { Ban } from 'pulsoicon-vue/icons/ban'
import { Clock } from 'pulsoicon-vue/icons/clock'
import { MailLock } from 'pulsoicon-vue/icons/mail-lock'
import { Pin } from 'pulsoicon-vue/icons/pin'
import { Trash } from 'pulsoicon-vue/icons/trash'
import { X } from 'pulsoicon-vue/icons/x'
import { ChevronDown } from 'pulsoicon-vue/icons/chevron-down'
import { ChevronUp } from 'pulsoicon-vue/icons/chevron-up'
import { cachedAvatar, decodeAvatar, rememberAvatar } from './profileAvatar'
import { requestId, useCommands } from './chatCommands'
import { chatColor } from './chatColor'
import { chatStripes } from './chatStripes'
import ChatLine from './ChatLine.vue'
import { messageColor, nicknameColor, type Preferences } from './chatPreferences'
import { chatParts, type ProfileRoom } from './chatParts'
import { useCommunityMembers } from './chatUsers'

const props = defineProps<{
  login: string; user: string; author: string; authorLogin: string; room: ProfileRoom; anchor: {x:number; y:number}; offset: number; layer: number
  preferences: Preferences; fontClass: string; fontFamily?: string
  openWhisper: (login: string, recipient: string) => boolean; whisperBlocked: boolean
}>()
const emit = defineEmits<{ raise: []; close: [] }>()
const card = ref<HTMLDialogElement>()
const heading = ref<HTMLElement>()
const history = ref<HTMLElement>()
const historyId = useId()
const expanded = ref(false)
const profileUrl = computed(() => {
  const login = handle.value
  const url = 'https://www.twitch.tv/' + login
  if (login && parseChannel(url) === login) return url
})
function openProfile(event: MouseEvent) {
  if (profileUrl.value) openChatLink(event, props.login, profileUrl.value)
}
const liveRows = computed(() => props.room.lines.filter(line => !line.deleted && !line.notice && line.user === props.user))
const rows = computed(() => props.room.history?.[props.user] ?? liveRows.value)
const assignStripes = chatStripes<string>()
const stripes = computed(() => assignStripes(rows.value, line => line.id))
const subscription = computed(() => rows.value.at(-1)?.subscription)
const subscriptionDuration = computed(() => {
  const months = subscription.value?.months
  if (!months) return ''
  if (subscription.value?.tier) return months === 1 ? t('1 month') : t('{months} months', { months })
  return months === 1 ? t('Subscribed for 1 month') : t('Subscribed for {months} months', { months })
})
const point = ref({ x: 0, y: 0 })
let drag: { id: number; x: number; y: number } | undefined
function move(x: number, y: number) {
  if (!card.value) return
  point.value = {
    x: Math.max(0, Math.min(x, innerWidth - card.value.offsetWidth)),
    y: Math.max(0, Math.min(y, innerHeight - card.value.offsetHeight)),
  }
}
function clamp() { move(point.value.x, point.value.y) }
function start(event: PointerEvent) {
  if (!event.isPrimary || event.button !== 0 || (event.target as Element).closest('button, a')) return
  heading.value?.setPointerCapture(event.pointerId)
  drag = { id: event.pointerId, x: event.clientX - point.value.x, y: event.clientY - point.value.y }
}
function slide(event: PointerEvent) {
  if (drag?.id === event.pointerId) move(event.clientX - drag.x, event.clientY - drag.y)
}
function nudge(event: KeyboardEvent) {
  const delta: Record<string, [number, number]> = { ArrowUp: [0,-16], ArrowDown: [0,16], ArrowLeft: [-16,0], ArrowRight: [16,0] }
  if (!delta[event.key]) return
  event.preventDefault()
  const [x,y] = delta[event.key]
  move(point.value.x + x, point.value.y + y)
}
const channel = props.room.broadcaster
const actor = props.room.actor
const sameRoom = computed(() => props.room.broadcaster === channel && props.room.actor === actor)
const { access: permissions, lookupError, retryAccess, status, run, runOnLine, busy } = useCommands(props.login, () => sameRoom.value ? props.room : null, () => true)
const access = computed(() => {
  const grant = permissions.value
  if (sameRoom.value && props.room.phase === 'ready' && actor && grant?.actor === actor &&
      grant.manager && !grant.role_pending && !grant.role_error) return grant
})
const community = useCommunityMembers(() => props.room.community)
const communityRole = computed(() => community.value?.ids[props.user])
const communityProtected = computed(() => communityRole.value === true ||
  community.value?.protected_logins.includes(handle.value))
const evidence = computed(() => [
  ...liveRows.value,
  ...(props.room.history?.[props.user] ?? []),
])
const eligible = computed(() => !!access.value && props.user !== actor && props.user !== channel &&
  !communityProtected.value &&
  (evidence.value.length === 0 ? communityRole.value === false : evidence.value.some(line => !line.unverified_source)) &&
  evidence.value.every(line => !line.notice && line.user === props.user && line.protected === false))
const moderationHint = computed(() => {
  const grant = permissions.value
  if (!sameRoom.value || (grant && grant.actor !== actor)) return t('The channel or account changed. Reopen the user card.')
  if (!grant || grant.role_pending || grant.role_error || lookupError.value) return ''
  if (!grant.manager) return grant.features.includes('check') ? t('You cannot moderate this channel.') : t('Authorize access to the channels you moderate.')
  if (!eligible.value) return t('This account is protected or cannot be verified in this channel.')
  if (!handle.value) return t('The username is unavailable. Reopen the user card.')
  return [
    !grant.ban && t('Authorize timeouts and bans in Twitch.'),
    !grant.delete && t('Authorize message deletion and pinning in Twitch.'),
  ].filter(Boolean).join(' ')
})
const durations = [[5,t('5s')],[120,t('2m')],[600,t('10m')],[1800,t('30m')]] as const
const reason = ref('')
const reasonList = useId()
const custom = ref(false)
const seconds = ref<number | string>(600)
function validDuration(value: unknown) {
  return typeof value === 'number' && Number.isInteger(value) && value >= 1 && value <= 1209600
}
const pinTime = ref<number | string>('')
const pinTarget = ref('')
const selectedPin = computed(() => props.room.official_pins?.find(pin => pin.id === pinTarget.value && pin.user === props.user))
const selectedLine = computed(() => pinTarget.value && rows.value.find(line => line.id === pinTarget.value && line.user === props.user))
const handle = computed(() => profile.value?.login || props.authorLogin)
const whisperFailed = ref(false)
function whisper() {
  if (busy.value || props.whisperBlocked || !sameRoom.value || !actor || props.user === actor || !profileUrl.value) return
  if (props.openWhisper(props.login, handle.value)) emit('close')
  else whisperFailed.value = true
}
const deleteWindow = 6 * 60 * 60 * 1000
const clockSkew = 5000
const deletable = ref(new Set<string>())
watch([rows, eligible, () => access.value?.delete], (_, __, cleanup) => {
  let timer: ReturnType<typeof setTimeout>
  function refresh() {
    const now = Date.now()
    const ids = new Set<string>()
    let next = Infinity
    if (eligible.value && access.value?.delete) {
      for (const line of rows.value) {
        const sent = Date.parse(line.timestamp ?? '')
        if (line.unverified_source || !line.id || !Number.isFinite(sent)) continue
        if (now < sent - clockSkew) next = Math.min(next, sent - clockSkew)
        else if (now < sent + deleteWindow) {
          ids.add(line.id)
          next = Math.min(next, sent + deleteWindow)
        }
      }
    }
    deletable.value = ids
    if (Number.isFinite(next)) timer = setTimeout(refresh, Math.min(next - now, 2147483647))
  }
  refresh()
  cleanup(() => clearTimeout(timer))
}, { immediate: true })
function guardClick(event: MouseEvent) {
  if (event.detail > 1 && (event.target as Element).closest('.moderation button, .pin-settings button, .line-tools button')) {
    event.stopPropagation()
    event.preventDefault()
  }
}
function moderate(action: 'ban' | 'unban' | 'timeout' | 'untimeout', duration?: number | string) {
  if (!eligible.value || !access.value?.ban || !handle.value || busy.value) return
  const fields = ['/' + action, handle.value]
  if (action === 'timeout') {
    if (!validDuration(duration)) return
    fields.push(String(duration))
  }
  if (action === 'timeout' || action === 'ban') fields.push(reason.value.trim())
  runOnLine(fields.join(' ').trim(), () => { reason.value = ''; custom.value = false }, props.user, access.value.actor)
}
function deleteMessage(id: string) {
  if (!eligible.value || !access.value?.delete || !deletable.value.has(id) || !/^[a-zA-Z0-9-]{1,64}$/.test(id)) return
  runOnLine('/delete ' + id, () => {}, props.user, access.value.actor)
}
function togglePin(id: string) {
  pinTime.value = ''
  pinTarget.value = pinTarget.value === id ? '' : id
}
function pin(action: 'pinmessage' | 'editpin' | 'unpin') {
  if (!access.value?.delete || !selectedLine.value || busy.value) return
  if (action !== 'pinmessage' && !selectedPin.value?.editable) return
  const duration = action === 'unpin' ? '' : pinTime.value
  run(('/' + action + ' ' + pinTarget.value + ' ' + duration).trim(), () => { pinTarget.value = '' }, props.user, action === 'pinmessage' ? undefined : selectedPin.value?.updated)
}
watch(() => selectedPin.value?.updated, () => { pinTime.value = '' })
watch(selectedLine, line => { if (!line) pinTarget.value = '' })
watch(() => props.room.broadcaster, () => { reason.value = ''; pinTarget.value = ''; custom.value = false })
const avatar = ref<HTMLElement>()
const fallback = ref(false)
let nonce = ''
async function showAvatar(url: string, request: string) {
  if (avatar.value?.querySelector('img')?.src === url) return
  if (url) {
    try {
      const image = await decodeAvatar(url)
      if (request !== nonce || !avatar.value) return
      rememberAvatar(props.user, image)
      avatar.value.replaceChildren(image)
      return
    } catch {
      if (request !== nonce || avatar.value?.childElementCount) return
    }
  }
  fallback.value = true
}
interface Profile { id: string; login: string; display_name: string; profile_image_url: string; created_at?: string }
const profile = ref<Profile | null>(null)
const profileStatus = ref('')
const dateFormat = new Intl.DateTimeFormat(locale.value, { year: 'numeric', month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit', timeZoneName: 'short' })
const createdAt = computed(() => {
  const date = new Date(profile.value?.created_at ?? '')
  return Number.isFinite(date.getTime()) ? dateFormat.format(date) : ''
})
let timeout: ReturnType<typeof setTimeout>
function queryProfile() {
  nonce = requestId()
  fallback.value = false
  profileStatus.value = avatar.value?.childElementCount ? '' : t('Looking up public profile…')
  clearTimeout(timeout)
  timeout = setTimeout(() => { nonce = ''; fallback.value = true; profileStatus.value = t('Could not load the Twitch public profile.') }, 20000)
  window.casterLiveChat?.({ action: 'profile', nonce, login: props.login, user: props.user })
}
function receiveProfile(event: Event) {
  const detail = (event as CustomEvent<{ nonce: string; login: string; user: string; profile: Profile | null }>).detail
  if (!nonce || detail.nonce !== nonce || detail.login !== props.login || detail.user !== props.user ||
      (detail.profile && detail.profile.id !== props.user)) return
  if (detail.profile) void showAvatar(detail.profile.profile_image_url, nonce)
  else fallback.value = true
  clearTimeout(timeout)
  profile.value = detail.profile
  profileStatus.value = detail.profile ? '' : t('Could not load the Twitch public profile.')
}
const observer = new ResizeObserver(clamp)
watch([rows, expanded], async (_, __, onCleanup) => {
  const el = history.value
  if (!el) return
  const bottom = el.scrollHeight - el.clientHeight - el.scrollTop <= 2
  const anchor = Array.from(el.querySelectorAll<HTMLElement>('[data-line-id]')).find(row => row.getBoundingClientRect().bottom > el.getBoundingClientRect().top)
  const offset = anchor ? anchor.getBoundingClientRect().top - el.getBoundingClientRect().top : 0
  let current = true
  onCleanup(() => { current = false })
  await nextTick()
  if (!current) return
  if (bottom) el.scrollTop = el.scrollHeight
  else if (anchor?.isConnected) el.scrollTop += anchor.getBoundingClientRect().top - el.getBoundingClientRect().top - offset
})
function focus() { heading.value?.focus({ preventScroll: true }) }
defineExpose({ focus })
onMounted(() => {
  card.value?.show()
  const pane = document.querySelector('.chat-pane')?.getBoundingClientRect()
  const wall = document.querySelector('.wall')?.getBoundingClientRect()
  const left = pane && wall && pane.left - wall.left >= 180 ? wall.left : 0
  if (pane && pane.left - left >= 180) card.value!.style.maxWidth = (pane.left - left - 8) + 'px'
  const right = Math.min(props.anchor.x, pane?.left ?? innerWidth)
  move(Math.max(left, right - card.value!.offsetWidth - 8 - props.offset), props.anchor.y - 20 + props.offset)
  observer.observe(card.value!)
  if (history.value) history.value.scrollTop = history.value.scrollHeight
  window.addEventListener('resize', clamp)
  window.addEventListener('cw-chat-profile', receiveProfile)
  const cached = cachedAvatar(props.user)
  if (cached) avatar.value?.replaceChildren(cached)
  queryProfile()
})
onBeforeUnmount(() => {
  nonce = ''
  clearTimeout(timeout)
  observer.disconnect()
  window.removeEventListener('resize', clamp)
  window.removeEventListener('cw-chat-profile', receiveProfile)
})
</script>

<template>
    <dialog ref="card" @click.capture="guardClick" @click.stop @keydown.esc.stop="emit('close')" @pointerdown="emit('raise')" @focusin="emit('raise')" :style="{ left: point.x + 'px', top: point.y + 'px', zIndex: 30 + layer }" class="about-dialog chat-user-card" :aria-label="t('User card for {a}', { a: profile?.display_name || author })">
      <div ref="heading" class="chat-user-heading" tabindex="0" :aria-label="t('Move the user card. Arrow keys work too')" @pointerdown="start" @pointermove="slide" @lostpointercapture="drag = undefined" @keydown.self="nudge">
        <span class="avatar" aria-hidden="true"><span v-show="fallback">{{ author.slice(0, 1) }}</span><span ref="avatar"></span></span>
        <div>
          <h2>{{ profile?.display_name || author }}</h2>
          <a v-if="profileUrl" class="profile-link" :href="profileUrl" draggable="false" @click.stop.prevent="openProfile" @auxclick.stop.prevent>@{{ handle }}</a>
          <span v-else-if="handle">@{{ handle }}</span>
          <div v-if="subscription?.tier || subscriptionDuration" class="profile-subscription">
            <ChatBadge v-if="subscription" :image="room.badges?.[subscription.badge]" :badge="subscription.badge" :subscription="subscription"/>
            <span v-if="subscription?.tier" class="subscription-tier" :title="t('Estimated from the chat badge')">{{ t('Tier {tier}', { tier: subscription.tier }) }}</span>
            <span v-if="subscriptionDuration">{{ subscriptionDuration }}</span>
          </div>
          <small v-if="createdAt">{{ t('Account created') }} <time :datetime="profile?.created_at">{{ createdAt }}</time></small>
        </div>
        <button v-if="sameRoom && actor && user !== actor && profileUrl" type="button" :aria-label="t('Whisper')" :title="t('Whisper')" :disabled="busy || whisperBlocked" @click="whisper"><MailLock :size="16" aria-hidden="true"/></button>
        <button type="button" @click="emit('close')" :aria-label="t('Close user card')" :title="t('Close user card')"><X :size="18" aria-hidden="true" /></button>
      </div>
      <p v-if="whisperFailed" role="status">{{ t('Whisper is unavailable in this chat.') }}</p>
      <p v-if="profileStatus" role="status">{{ profileStatus }} <button v-if="profileStatus === t('Could not load the Twitch public profile.')" type="button" @click="queryProfile">{{ t('Retry') }}</button></p>
      <div v-if="eligible && access?.ban && handle" class="moderation">
        <div class="timeout-row">
          <strong><Clock :size="17" aria-hidden="true"/>{{ t('Time out') }}</strong>
          <div class="duration-options" role="group" :aria-label="t('Timeout duration')">
            <button v-for="[duration, label] in durations" :key="duration" :disabled="busy" @click="moderate('timeout', duration)">{{ label }}</button>
            <button :aria-expanded="custom" :disabled="busy" @click="custom = !custom">{{ t('Custom') }}</button>
          </div>
          <button :disabled="busy" @click="moderate('untimeout')">{{ t('Remove timeout') }}</button>
        </div>
        <div v-if="custom" class="custom-time">
          <label>{{ t('Timeout seconds') }}<input v-model.number="seconds" type="number" min="1" max="1209600" :aria-invalid="!validDuration(seconds)" :disabled="busy"></label>
          <button :disabled="busy || !validDuration(seconds)" @click="moderate('timeout', seconds)">{{ t('Time out') }}</button>
          <small v-if="!validDuration(seconds)">{{ t('Enter a whole number from 1 to 1209600') }}</small>
        </div>
        <div class="ban-row">
          <label class="moderation-reason">
            <input v-model="reason" :list="reasonList" maxlength="500" :placeholder="t('Reason (optional)')" :aria-label="t('Reason for timeout or ban (optional)')" autocomplete="off" :disabled="busy">
            <ChevronDown :size="15" aria-hidden="true"/>
          </label>
          <datalist :id="reasonList">
            <option :value="t('Spam')"></option>
            <option :value="t('Harassment')"></option>
            <option :value="t('Advertising')"></option>
          </datalist>
          <button class="channel-ban" :title="t('Ban in this channel')" :disabled="busy" @click="moderate('ban')"><Ban :size="16" aria-hidden="true"/>{{ t('Ban') }}</button>
          <button :disabled="busy" :title="t('Unban in this channel')" @click="moderate('unban')">{{ t('Unblock') }}</button>
        </div>
      </div>
      <div v-if="access?.delete && selectedLine && (!selectedPin || selectedPin.editable)" :key="selectedPin?.updated" class="pin-settings">
        <label>{{ t('Pin duration in seconds') }}<input v-model.number="pinTime" type="number" min="30" max="1800" :placeholder="t('Empty for until stream ends')" :disabled="busy"></label>
        <button v-if="!selectedPin" :disabled="busy" @click="pin('pinmessage')">{{ t('Pin') }}</button>
        <button v-if="selectedPin?.editable" :disabled="busy" @click="pin('editpin')">{{ t('Change time') }}</button>
        <button v-if="selectedPin?.editable" :disabled="busy" @click="pin('unpin')">{{ t('Unpin') }}</button>
      </div>
      <p v-if="lookupError || permissions?.role_error" role="status">
        {{ lookupError || permissions?.role_error }}
        <button :disabled="busy" @click="retryAccess">{{ t('Check permissions again') }}</button>
      </p>
      <p v-else-if="moderationHint" role="status">{{ moderationHint }}</p>
      <p v-if="status" role="status">{{ status }}</p>
      <div ref="history" :id="historyId" :class="[fontClass, { expanded }]" class="chat-user-history chat-log" :style="{ color: messageColor, fontFamily }"
        role="region" :aria-label="t('User messages')" tabindex="0">
        <div v-for="line in rows" :key="line.id" :data-line-id="line.id" class="profile-line" :class="{ 'chat-highlighted': line.highlighted, 'chat-striped': stripes.get(line.id) }">
          <ChatLine :login="login" :line="line" timestamps
          :parts="chatParts(line, room.catalog, undefined, room.cheermotes)" :badges="room?.badges" :nickname="preferences.twitch ? chatColor(line.color, nicknameColor) : nicknameColor" />
          <div v-if="access?.delete && line.user === user && /^[a-zA-Z0-9-]{1,64}$/.test(line.id)" class="line-tools">
            <button :title="t('Pin settings')" :aria-label="t('Pin settings')" :aria-pressed="pinTarget === line.id" :disabled="busy" @click="togglePin(line.id)"><Pin :size="17" aria-hidden="true"/></button>
            <button v-if="deletable.has(line.id)" :title="t('Delete this message')" :aria-label="t('Delete this message')" :disabled="busy" @click="deleteMessage(line.id)"><Trash :size="16" aria-hidden="true"/></button>
          </div>
        </div>
        <p v-if="!rows.length">{{ t('No messages to show.') }}</p>
      </div>
      <button v-if="rows.length > 3" class="chat-history-toggle" type="button" :aria-controls="historyId"
        :aria-expanded="expanded" :aria-label="expanded ? t('Collapse messages') : t('Show more messages')"
        :title="expanded ? t('Collapse messages') : t('Show more messages')" @click="expanded = !expanded">
        <ChevronUp v-if="expanded" :size="18" aria-hidden="true" /><ChevronDown v-else :size="18" aria-hidden="true" />
      </button>
    </dialog>
</template>
