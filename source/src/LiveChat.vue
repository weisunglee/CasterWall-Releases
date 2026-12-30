<script setup lang="ts">
import ChatUsers from './ChatUsers.vue'
import { Users } from 'pulsoicon-vue/icons/users'
import RaidBanner, { type WatchedRaid } from './RaidBanner.vue'
import { playerAvailable, playerPreferences } from './player'
import { ExternalLink } from 'pulsoicon-vue/icons/external-link'
import { openWhisperPanel } from './whisperPanel'
import { Gift } from 'pulsoicon-vue/icons/gift'
import { RefreshCw } from 'pulsoicon-vue/icons/refresh-cw'
import { RotateCcw } from 'pulsoicon-vue/icons/rotate-ccw'
import { Pencil } from 'pulsoicon-vue/icons/pencil'
import { inputRecall, useDelivery, reason, pendingPost, retryable, type Entry, type Delivery, type Post } from './chatDelivery'
import EditAction from './EditAction.vue'
import { t } from './i18n'
import HistoryDivider from './HistoryDivider.vue'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, useId, watch } from 'vue'

import { needsUpgrade, permissionPending, upgrade, cancelUpgrade } from './oauth'
import PinnedMessage, { type Pinned } from './PinnedMessage.vue'
import { FaceSlightlySmiling } from 'pulsoicon-vue/icons/face-slightly-smiling'
import { X } from 'pulsoicon-vue/icons/x'
import { ChevronDown } from 'pulsoicon-vue/icons/chevron-down'
import { ChevronUp } from 'pulsoicon-vue/icons/chevron-up'
import { Clock } from 'pulsoicon-vue/icons/clock'
import EmotePreview from './EmotePreview.vue'
import { CircleX } from 'pulsoicon-vue/icons/circle-x'
import { Pin } from 'pulsoicon-vue/icons/pin'
import { Reply } from 'pulsoicon-vue/icons/reply'
import ChatThread from './ChatThread.vue'
import ChatReplyPreview from './ChatReplyPreview.vue'
import PinDialog from './PinDialog.vue'
import Conversation from './Conversation.vue'
import CommandPanel from './CommandPanel.vue'
import { useCommands, commands, availability, commandText, type Fields } from './chatCommands'
import { chatStripes } from './chatStripes'
import type { Cheermote } from './cheermotes'
import { chatParts, historyEmotes, twitchImage, type ProfileRoom } from './chatParts'
import { useMentions } from './chatMentions'
import { createChatDraft, messageLength, messageLimit } from './chatDraft'
import { useChatScroll, type ScrollAnchor } from './useChatScroll'
import { chatColor } from './chatColor'
import ChatBadge, { type BadgeRecord } from './ChatBadge.vue'
import type { Reward } from './ChatRedemption.vue'
import ChatLine, { type Line } from './ChatLine.vue'
import ChatMedia from './ChatMedia.vue'
import { useChatPreferences, type Preferences } from './chatPreferences'
interface Emote { id: string; name: string; owner_id: string; owner_name?: string; owner_avatar?: string; emote_type: string; hype_series?: boolean; emote_set_id?: string; category?: string; emote_set?: string | {name?: string}; provider?: string }

interface RecentEmote { name: string; image?: string }

type ChatRequest =
  | { action: 'about' }
  | { action: 'openwhisper'; actor: string; recipient: string; text: string }
  | { action: 'sendwhisper'; actor: string; recipient: string; text: string; nonce: string }
  | { action: 'chatters'; login:string; nonce:string }
  | { action: 'whisperavatars'; actor: string; ids: string[] }
  | { action: 'inbox'; actor: string; read?: string; delete?: string; retry?: boolean; reset?: boolean }
  | { action: 'conversation'; login:string; user:string; nonce:string; before?:[number,number] }
  | { action: 'preferences'; value: Preferences | null; shortcutRequest?:number }
  | { action: 'open' | 'refreshemotes' | 'retryhandshake' | 'close' | 'mounted' | 'return' | 'discard'; login: string }
  | { action: 'clips'; login: string; ids: string[] }
  | { action: 'link'; login: string; url: string; play_clip?: boolean; play_frame?: boolean; preview?: import('./chatLinks').ClipPreview }
  | { action: 'twitch'; login: string; page: 'channel' | 'drops' | 'chat' | 'browser' }
  | { action: 'draft'; actor?: string; parent?: string; login: string; value: string }
  | { action: 'anchor'; login: string; value: ScrollAnchor | null }
  | { action: 'profile'; nonce: string; login: string; user: string }
  | { action: 'slash' | 'reply'; actor?: string; raid_nonce?: string; editor?: boolean; reply_parent_message_id?: string; form?: Fields; pin_version?: string; login: string; broadcaster: string; nonce: string; text: string; user?: string }
  | Post
  | { action: 'recent'; item: RecentEmote | null }
  | { action: 'upgrade' | 'cancel' }
  | { action: 'grant'; feature: string; login: string; broadcaster: string }
declare global {
  interface Window { casterLiveChat?: (request: ChatRequest) => void }
}

interface Room {
  community?: ProfileRoom['community']
  actor?: string
  actor_name?: string
  draft_parent?: string
  draft?: string
  phase: string
  anchor?: ScrollAnchor | null
  history?: Record<string, Line[]>
  lines: Line[]
  rewards?: Record<string, Reward>
  points_icon?: string
  official_pins?: Pinned[] | null
  watched_raid?: WatchedRaid | null
  viewer_pins?: Omit<Pinned, 'editable'>[]
  backfill?: (Omit<Line, 'timestamp' | 'badges'> & { timestamp: number; badge_record?: BadgeRecord })[]
  emotes: Emote[]
  catalog?: Record<string, string>
  cheermotes?: Cheermote[]
  providers?: Record<string, string>[]
  own_badges?: string[]
  own_subscription?: Line['subscription']
  badges: Record<string, string>
  broadcaster: string
  error: string
  delivery?: Delivery
}

const usersOpen = ref(false)
const usersButton = ref<HTMLButtonElement>()
function closeUsers() {
  usersOpen.value = false
  usersButton.value?.focus()
}
const props = defineProps<{ login: string; detached?: boolean; stripes?: ReturnType<typeof chatStripes<string>> }>()

const room = ref<Room | null>(null)
const pins = computed(() => room.value?.official_pins ?? room.value?.viewer_pins?.map(pin => ({...pin, editable:false})) ?? [])
const outbound = useDelivery(props.login,room)
const { cooldown } = outbound
const recall = inputRecall((editor,text) => draft.restore(editor,text,pickerImage))
const speaker = ref<Line>()
const timeline = computed(() => {
  const live = room.value?.lines ?? []
  const saved = room.value?.backfill ?? []
  const rows: {line:Line; saved:boolean; entry?:Entry; compact?:boolean}[] = live.map(line => ({line, saved:false}))
  if (saved.length) {
    const ids = new Set(live.map(line => line.id))
    for (const row of saved) {
      if (ids.has(row.id)) continue
      const date = new Date(row.timestamp)
      const timestamp = Number.isFinite(row.timestamp) && Number.isFinite(date.getTime()) ? date.toISOString() : undefined
      rows.push({line:{...row, timestamp, badges:row.badge_record?.keys ?? [], subscription:row.badge_record?.subscription}, saved:true})
    }
    rows.sort((a,b) => Date.parse(a.line.timestamp ?? '') - Date.parse(b.line.timestamp ?? '') || Number(b.saved) - Number(a.saved))
  }
  const state = room.value
  if (state && outbound.entries.value.length) {
    const candidates = new Set(state.delivery?.candidates)
    const own = live.filter(line => line.user === state.actor && candidates.has(line.id))
    const ids = new Set(rows.map(row => row.line.id))
    for (const entry of outbound.entries.value) {
      if (entry.id && ids.has(entry.id)) continue
      const candidate = !entry.id && (pendingPost(entry) || entry.status === 'unknown') ?
        own.findIndex(line => (line.reply?.parent_message_id ?? '') === (entry.parent ?? '') &&
          (line.text === entry.message || (entry.parent && line.text.endsWith(' '+entry.message)))) : -1
      if (candidate >= 0) own.splice(candidate,1)
      const line:Line = {
        id:'local-'+entry.nonce, user:state.actor ?? '', author:state.delivery?.author || t('You'),
        color:'', text:entry.message, badges:state.own_badges ?? [], subscription:state.own_subscription, timestamp:new Date(entry.timestamp).toISOString()
      }
      let index = rows.length
      while (index && Date.parse(rows[index-1].line.timestamp ?? '') > entry.timestamp) index--
      rows.splice(index,0,{line,saved:false,entry,compact:candidate>=0})
    }
  }
  return rows
})
const assignStripes = props.stripes ?? chatStripes<string>()
const stripes = computed(() => assignStripes(timeline.value.filter(row => !row.compact), row => row.line.id))
const linesById = computed(() => new Map(timeline.value.map(({line}) => [line.id, line])))
const lastSaved = computed(() => timeline.value.map(row => row.saved).lastIndexOf(true))
function clearBackfill(event:Event) {
  const channels = (event as CustomEvent<[string,string][]>).detail
  if (channels && !channels.some(([id]) => id === room.value?.broadcaster)) return
  if (!room.value?.backfill?.length) return
  const anchor = readAnchor()
  room.value.backfill = []
  nextTick(() => {
    if (anchor) restoreAnchor(anchor)
    else jumpToLatest()
  })
}
function changePin(pin: Pinned, seconds: number | null) {
  if (!pin.editable || !room.value?.official_pins?.includes(pin) || permissionPending.value) return
  const text = seconds === null ? '/unpin ' + pin.id : '/editpin ' + pin.id + (seconds ? ' ' + seconds : '')
  run(text, () => {}, pin.user, pin.updated)
}
const ownBadge = computed(() => {
  const state = room.value
  const key = state?.own_badges?.[0]
  if (!key || state?.phase !== 'ready' || !state.badges?.[key]) return
  return { key, image: state.badges[key] }
})
const linkError = ref('')
function openTwitch(page: 'channel' | 'drops' | 'chat' | 'browser') {
  linkError.value = window.casterLiveChat ? '' : t('Open this from the installed CasterWall app.')
  window.casterLiveChat?.({action: 'twitch', login: props.login, page})
}
function linkFailed(event: Event) {
  const {login, error} = (event as CustomEvent).detail
  if (login === props.login) linkError.value = error
}
const loggedOut = ref(false)
const bridgeMissing = ref(false)
let readyTimer: ReturnType<typeof setTimeout>
const { log, rows, following, updateFollowing, readAnchor, restoreAnchor, jumpToLatest } = useChatScroll()
const messageBox = ref<HTMLElement>()
const draft = createChatDraft()
const sendButton = ref<HTMLButtonElement>()
const emoteTrigger = ref<HTMLButtonElement>()
const emotePanel = ref<HTMLElement>()
const panelId = useId()
const searchInput = ref<HTMLInputElement>()
const search = ref('')
let categoryChosen = false
async function togglePicker() {
  showEmotes.value = !showEmotes.value
  if (showEmotes.value) {
    usersOpen.value = false
    loadRecent()
    pickerRecent.value = recent.value
    search.value = ''
    categoryChosen = false
    window.casterLiveChat?.({ action: 'refreshemotes', login: props.login })
    await nextTick()
    searchInput.value?.focus()
  }
}
async function clearSearch() {
  search.value = ''
  await nextTick()
  searchInput.value?.focus()
}
let composing = false
let mountedRoom = false
function acknowledgeMount() { mountedRoom = true }
function clearDraft() {
  mentions.close()
  recall.reset()
  message.value = ''
  composing = false
  draft.clear(messageBox.value)
}
function rememberSelection() {
  if (messageBox.value) draft.remember(messageBox.value)
  if (!composing && mentionEnabled.value) mentions.refresh()
}
function editorInput() {
  if (composing || !messageBox.value) return
  recall.reset()
  permissionMessage.value = ''
  const value = draft.update(messageBox.value)
  if (commandText(value).startsWith('/') && /[\p{Cc}\u2028\u2029]/u.test(value)) {
    discard()
    commandStatus.value = t('Commands cannot contain control characters or line breaks.')
    return
  }
  message.value = value
  if (mentionEnabled.value) mentions.refresh(true)
  else mentions.close()
}
function imageFailed(event: Event) {
  const image = event.target
  if (image instanceof HTMLImageElement && image.classList.contains('chat-media')) {
    image.classList.add('image-failed')
    image.removeAttribute('src')
  }
}
function composition(active: boolean) {
  composing = active
  draft.setComposing(active)
  if (active) mentions.close()
  else editorInput()
}
function editorKey(event: KeyboardEvent) {
  if (event.isComposing || event.keyCode === 229 || composing) {
    if (event.key === 'Escape') event.stopPropagation()
    return
  }
  if (mentions.handle(event)) return
  if (!slash.value && !showEmotes.value && !busy.value && !permissionPending.value && messageBox.value &&
      recall.move(event,messageBox.value,outbound.inputs.value)) {
    message.value = draft.update(messageBox.value)
    mentions.close()
    return
  }
  if (event.key === 'Escape' && slash.value && !showEmotes.value) {
    event.stopPropagation()
    discard()
    return
  }
  if (slash.value && hints.value.length > 1 && ['ArrowUp','ArrowDown'].includes(event.key)) {
    event.preventDefault()
    highlighted.value = (highlighted.value + hints.value.length + (event.key === 'ArrowDown' ? 1 : -1)) % hints.value.length
    nextTick(() => messageBox.value?.closest('.live-chat')?.querySelector('.highlighted')?.scrollIntoView({block:'nearest'}))
    return
  }
  if (event.key === 'Tab' && slash.value && hints.value.length && !event.shiftKey) {
    event.preventDefault()
    fillHint(hints.value[highlighted.value].key)
    return
  }
  if (event.ctrlKey && !event.metaKey && !event.altKey && event.key.toLowerCase() === 'z') {
    event.preventDefault()
    document.execCommand(event.shiftKey ? 'redo' : 'undo')
    return
  }
  if (event.key === ' ' && messageBox.value && draft.complete(messageBox.value, pickerImage)) {
    event.preventDefault()
    editorInput()
    return
  }
  if (event.key !== 'Enter') return
  event.preventDefault()
  if (!event.repeat) send()
}
function beforeEditorInput(event: InputEvent) {
  if (event.isComposing || composing) return
  if (event.inputType === 'insertText' && event.data === ' ' && event.cancelable && messageBox.value &&
      draft.complete(messageBox.value, pickerImage)) {
    event.preventDefault()
    editorInput()
    return
  }
  if (['insertParagraph', 'insertLineBreak', 'insertFromDrop', 'insertFromPaste'].includes(event.inputType)) event.preventDefault()
}
function paste(event: ClipboardEvent) {
  event.preventDefault()
  if (!messageBox.value || composing) return
  const text = event.clipboardData?.getData('text/plain') ?? ''
  const candidate = commandText(text)
  if (slash.value || candidate.startsWith('/')) {
    if (/[\p{Cc}\u2028\u2029]/u.test(text) || messageLength(text) > 1200 || (!slash.value && message.value.trim())) {
      commandStatus.value = t('Could not paste. Clear the input and check for line breaks, control characters and length.')
      return
    }
    if (candidate.startsWith('/')) {
      messageBox.value.textContent = text
      editorInput()
      return
    }
  }
  if (slash.value && messageLength(text + message.value) > 1200) {
    commandStatus.value = t('The command is too long and was not pasted.')
    return
  }
  if (!text) return
  const resolve = slash.value ? undefined : pickerImage
  message.value = draft.insert(messageBox.value, text.replace(/[\r\n]+/gu,' '), { resolve }) ?? message.value
}
function copyDraft(event: ClipboardEvent, cut = false) {
  if (!messageBox.value || composing || !event.clipboardData) return
  const text = draft.copy(messageBox.value, cut)
  if (text === null) return
  event.preventDefault()
  event.clipboardData.setData('text/plain', text)
  if (cut) editorInput()
}
function closePicker(event: KeyboardEvent) {
  if (!showEmotes.value && parent.value && !event.isComposing && event.keyCode !== 229 && !composing) {
    event.stopPropagation()
    replyTo()
    return
  }
  if (!showEmotes.value || event.isComposing || event.keyCode === 229 || composing) return
  event.stopPropagation()
  showEmotes.value = false
  if (emotePanel.value?.contains(document.activeElement)) emoteTrigger.value?.focus()
}
function outsidePicker(event: MouseEvent) {
  const target = event.target
  if (target instanceof Node && !emotePanel.value?.contains(target) && !messageBox.value?.contains(target) &&
      !emoteTrigger.value?.contains(target) && !sendButton.value?.contains(target)) showEmotes.value = false
}
const message = ref('')
const editorVersion = ref(0)

const slash = computed(() => commandText(message.value).startsWith('/'))
const watched = computed(() => {
  if (playerAvailable.value && !playerPreferences.value.native) return
  const state = room.value
  const candidate = state?.watched_raid
  if (state?.phase === 'ready' && candidate?.source === state.broadcaster) return candidate
})
const { access, unavailable, lookupError, retryAccess, status: commandStatus, busy, run, runOnLine, pending, cancel, proceed, raid, cancelRaid, canceledWatch, goingRaid } = useCommands(props.login, () => room.value, () => slash.value || !!room.value?.actor, () => watched.value)
const parent = ref('')
const pinId = ref('')
const replyLine = computed(() => parent.value ? room.value?.lines.find(line => !line.deleted && !line.notice && line.id === parent.value) : undefined)
const pinLine = computed(() => pinId.value ? room.value?.lines.find(line => !line.deleted && !line.notice && line.id === pinId.value) : undefined)
const canPin = computed(() => access.value?.delete && access.value.actor === room.value?.actor)
const available = computed(() => room.value?.phase === 'ready' && room.value.actor && !permissionPending.value && !slash.value && !pending.value && !busy.value)
const mentionEnabled = computed(() => available.value && !showEmotes.value)
const mentions = useMentions(messageBox, () => room.value?.lines.filter(line=>!line.notice) ?? [], message)
const { options: mentionOptions, index: mentionIndex, id: mentionId } = mentions
watch(mentionEnabled, enabled => { if (!enabled) mentions.close() })
watch([canPin,pinLine,available], () => {
  if (!canPin.value || !pinLine.value || !available.value) pinId.value = ''
})
function positionActions(row: HTMLElement) {
  const actions = row.querySelector<HTMLElement>('.row-actions')
  const message = actions?.parentElement
  if (!actions || !message || !log.value) return

  const bounds = message.getBoundingClientRect()
  const logBounds = log.value.getBoundingClientRect()
  const logTop = logBounds.top + log.value.clientTop
  const logBottom = logTop + log.value.clientHeight
  const width = actions.offsetWidth
  const height = actions.offsetHeight
  const clampTop = (top: number) => Math.max(logTop, Math.min(top, logBottom - height))
  const overlayScrollbar = log.value.scrollHeight > log.value.clientHeight && log.value.offsetWidth === log.value.clientWidth
  const logRight = logBounds.left + log.value.clientLeft + log.value.clientWidth
  const rightEdge = Math.min(bounds.right + 2, logRight - (overlayScrollbar ? 16 : 0))
  const controls = Array.from(row.querySelectorAll('.chat-author,.chat-badge,.chat-source,.chat-link,.chat-mention-button,.chat-media-button,.chat-clip'))
    .flatMap(control => Array.from(control.getClientRects()))
    .sort((a, b) => b.right - a.right)
  const clearRight = (top: number) => {
    let right = rightEdge
    for (const rect of controls) {
      if (rect.bottom > top && rect.top < top + height && rect.left < right && rect.right > right - width) {
        right = rect.left - 3
      }
    }
    return right
  }

  const lastTop = clampTop(bounds.bottom - height)
  const lineHeight = parseFloat(getComputedStyle(message).lineHeight)
  const aboveTop = clampTop(bounds.bottom - lineHeight - height)
  const nearRight = (right: number) => right - width >= bounds.left + bounds.width / 2
  const lastRight = clearRight(lastTop)
  const onLastLine = nearRight(lastRight)
  const top = onLastLine ? lastTop : aboveTop
  const right = onLastLine ? lastRight : clearRight(top)
  const fits = nearRight(right)
  const rowBounds = row.getBoundingClientRect()
  const outsideTop = rowBounds.top - height >= logTop ? rowBounds.top - height : rowBounds.bottom
  actions.style.right = (bounds.right - (fits ? right : rightEdge)) + 'px'
  actions.style.bottom = bounds.bottom - (fits ? top : clampTop(outsideTop)) - height + 'px'
}

let actionResize: ResizeObserver | undefined
function watchActions(event: Event) {
  const row = event.currentTarget as HTMLElement
  if (!row.querySelector('.row-actions')) return
  positionActions(row)
  actionResize ??= new ResizeObserver(entries => {
    for (const {target} of entries) {
      const activeRow = target as HTMLElement
      if (activeRow.isConnected && activeRow.matches(':hover,:focus-within')) positionActions(activeRow)
      else actionResize?.unobserve(activeRow)
    }
  })
  actionResize.observe(row)
}
function unwatchActions(event: PointerEvent | FocusEvent) {
  const row = event.currentTarget as HTMLElement
  const stillActive = event.type === 'pointerleave'
    ? row.matches(':focus-within')
    : row.matches(':hover') || (event.relatedTarget instanceof Node && row.contains(event.relatedTarget))
  if (!stillActive) actionResize?.unobserve(row)
}
function submitPin(seconds:number) {
  const line = pinLine.value
  if (!line || !available.value || !canPin.value || !room.value?.actor) return
  pinId.value = ''
  runOnLine('/pinmessage ' + line.id + (seconds ? ' ' + seconds : ''), () => {}, line.user, room.value.actor)
}
function storeDraft() {
  if (!loggedOut.value && !slash.value) window.casterLiveChat?.({action:'draft', login:props.login, actor:room.value?.actor, value:message.value, parent:parent.value || undefined})
}
function replyTo(id = '') {
  if (busy.value || (id && !available.value)) return
  parent.value = id
  commandStatus.value = ''
  showEmotes.value = false
  storeDraft()
  nextTick(() => {
    const editor = messageBox.value
    if (!editor) return
    editor.focus()
    window.getSelection()?.selectAllChildren(editor)
    window.getSelection()?.collapseToEnd()
  })
}
function replyBody(text:string, line:Line) {
  const names = [line.author,line.author_login].filter(Boolean).map(name => '@' + name?.toLowerCase())
  while (names.includes(text.split(/\s/,1)[0].toLowerCase())) text = text.replace(/^\S+\s*/, '')
  return text
}
const key = computed(() => commandText(message.value).split(/\s/)[0].toLowerCase())
const selected = computed(() => commands.find(item => item.key === key.value && item.role !== 'card'))
const mode = computed(() => {
  const state = selected.value && availability(selected.value, access.value)
  return state === 'checking' && unavailable.value ? 'unknown' : state
})
const summaries: Record<string,string> = {
  prediction:t('Create prediction'), mods:t('Moderator list'), vips:t('VIP list'), gift:t('Gift subscriptions'), vote:t('Vote in poll'),
  pin:t('Send and pin'), unban:t('Unblock'), unmonitor:t('Stop monitoring or restricting'), requests:t('Channel points queue'),
  raidbrowser:t('Raid browser'), goal:t('Moderation target'), rules:t('Show rules'), sharedchat:t('Shared chat'),
}
const priority = ['/poll','/prediction','/mods','/vips','/raid','/unraid','/timeout','/ban']
const publicCommands = commands.filter(item => item.role !== 'card')
const hints = computed(() => {
  if (/\s/.test(commandText(message.value))) return []
  if (key.value === '/help') return publicCommands
  if (key.value === '/') return [...publicCommands].sort((a,b) =>
    (priority.indexOf(a.key) + 1 || 99) - (priority.indexOf(b.key) + 1 || 99))
  return publicCommands.filter(item => item.key.startsWith(key.value))
    .sort((a,b) => Number(b.key === key.value) - Number(a.key === key.value))
})
const highlighted = ref(0)
watch(message, () => { highlighted.value = 0 })
const badges = {
  unknown: t('Permission unknown'), checking: t('Checking'), check: t('Authorization needed'), denied: t('No permission'),
  website: 'Twitch ↗', grant: t('Authorization needed'), editor: t('Editor status'), ready: t('Runs directly'), local: t('Runs directly'),
}
function hintState(item: typeof commands[number]) {
  const state = availability(item, access.value)
  return state === 'checking' && unavailable.value ? 'unknown' : state
}
const instructions = computed(() => {
  const feature = selected.value?.feature
  if (feature === 'raid' || feature === 'commercial') return t('The website limits this to the broadcaster and eligible accounts such as channel editors. Moderators also need editor status.')
  if (feature === 'poll' || feature === 'prediction') return t('Broadcasters and moderators: type the command in the official chat to open its panel.')
  if (feature === 'mod' || feature === 'vip') return t('Check that you are the broadcaster or a lead moderator.')
  return t('Do this manually in the official chat.')
})
const reasons = {
  unknown: t('Could not confirm permissions'),
  checking: t('Checking permissions…'),
  check: t('The list of channels you moderate must be read before your role in this room can be confirmed.'),
  denied: t('You do not have permission'),
  editor: t('Only the broadcaster or an editor can create markers. Twitch checks editor status when it is sent.'),
  website: t('Check your Twitch account first. The window does not send anything for you.'),
  grant: t('All feature permissions will be granted in one step. Repeat the action afterward.'),
  ready: '',
  local: '',
}
const needsCheck = computed(() => mode.value === 'check' ||
  (['/', '/help'].includes(key.value) && access.value && !access.value.manager && !access.value.features.includes('check')))
function discard() {
  cancel()
  finishCommand()
  showEmotes.value = false
  nextTick(() => messageBox.value?.focus())
}
function finishCommand() {
  clearDraft()
  editorVersion.value++
}
const whisperBlocked = computed(() => busy.value || permissionPending.value || !!pending.value)
const whisperActor = computed(() => !loggedOut.value && room.value?.phase === 'ready' ? room.value.actor : undefined)
const forwardWhispers = props.detached || new URLSearchParams(location.search).has('wall')
function openWhisper(login: string, recipient: string, text = '') {
  const actor = whisperActor.value
  return !!actor && props.login === login && !whisperBlocked.value && openWhisperPanel(actor, recipient, text, forwardWhispers)
}
function isolate(text: string) {
  const [, recipient = '', body = ''] = text.match(/^\/(?:whisper|w)\s*(\S*)\s*([\s\S]*)$/i) ?? []
  if (openWhisper(props.login, recipient, body)) {
    showEmotes.value = false
    if (!forwardWhispers) finishCommand()
  }
}
defineExpose({ openWhisper, whisperBlocked })
let chatAnchor: ScrollAnchor | null = null
const logHidden = computed(() => usersOpen.value)
watch(usersOpen, open => {
  if (open) {
    showEmotes.value = false
    mentions.close()
  }
})
function mentionUser(login:string) {
  const editor = messageBox.value
  if (!editor || !available.value) return
  const next = draft.insert(editor, '@' + login, {pad:true})
  if (next === null) return
  message.value = next
  usersOpen.value = false
  nextTick(() => editor.focus())
}
watch(logHidden, open => {
  if (open) {
    chatAnchor = readAnchor()
    if (chatAnchor) following.value = false
  }
  else nextTick(() => { if (!logHidden.value) restoreAnchor(chatAnchor) })
}, { flush: 'sync' })
let commandDraft = false
watch(message, value => {
  if (loggedOut.value) return
  if (pending.value || busy.value) cancel()
  commandStatus.value = ''
  const text = commandText(value)
  if (text.startsWith('/')) {
    parent.value = ''
    if (!commandDraft) window.casterLiveChat?.({ action: 'draft', login: props.login, value: '' })
    commandDraft = true
    if (!forwardWhispers && /^\/(?:whisper|w)\s/i.test(text)) isolate(text)
    return
  }
  if (commandDraft && value) {
    discard()
    return
  }
  commandDraft = false
  storeDraft()
}, {flush:'sync'})
function fillHint(name: string) {
  if (busy.value || !messageBox.value) return
  clearDraft()
  const editor = messageBox.value
  editor.textContent = name + (commands.find(item => item.key === name)?.usage ? ' ' : '')
  editor.focus()
  window.getSelection()?.selectAllChildren(editor)
  window.getSelection()?.collapseToEnd()
  editorInput()
}
function execute(text: string, editor = false) {
  const [name, ...args] = commandText(text).split(/\s+/)
  const canonical = name.toLowerCase()
  if (canonical === '/help') return
  if (!selected.value || !mode.value) {
    commandStatus.value = t('This command is not supported')
    return
  }
  if (selected.value.feature === 'whisper') return isolate(text)
  if (editor && (mode.value !== 'editor' || canonical !== '/marker' || composing || permissionPending.value || busy.value)) return
  if (!editor && reasons[mode.value]) return
  if (canonical === '/user') {
    const login = args[0]?.replace(/^@/, '').toLowerCase()
    const line = room.value?.lines.slice().reverse().find(line => !line.notice && line.author_login === login && line.user)
    if (!line || !room.value || args.length !== 1 || !login) {
      commandStatus.value = t('Enter the Twitch login of a recent chatter in this channel.')
      return
    }
    showEmotes.value = false
    const rect = messageBox.value!.getBoundingClientRect()
    emit('profile', props.login, line.user, line.author, login, room.value, { x: rect.left, y: rect.top - 180 })
    clearDraft()
    return
  }
  showEmotes.value = false
  const target = canonical === '/unpin' ? room.value?.official_pins?.find(pin => pin.id === args[0]) : undefined
  if (canonical === '/unpin' && (!target?.editable || (target.ends !== null && target.ends <= Date.now()))) {
    commandStatus.value = t('Check the current pin status of this message.')
    return
  }
  run(commandText(text), finishCommand, target?.user, target?.updated, editor)
}
function authorize(feature: string) {
  if (permissionPending.value || !room.value?.broadcaster) return
  permissionPending.value = true
  permissionMessage.value = t('Complete authorization in the browser with the current Twitch account.')
  window.casterLiveChat?.({ action:'grant', feature, login:props.login, broadcaster:room.value.broadcaster })
}
function grantStart() {
  permissionPending.value = true
}
const permissionMessage = ref('')
const showEmotes = ref(false)
const emotesExpanded = ref(false)
try { emotesExpanded.value = sessionStorage.getItem('cw-emotes-expanded') === 'true' } catch {}
const emoteSizeLabel = computed(() => emotesExpanded.value ? t('Collapse emotes') : t('Expand emotes'))
watch(emotesExpanded, expanded => {
  try { sessionStorage.setItem('cw-emotes-expanded', String(expanded)) } catch {}
})
const { messageColor, nicknameColor, preferences, fontClass, fontFamily, fontStatus } = useChatPreferences()
const category = ref('recent')
const recentLimit = 30
const recentKey = 'casterwall.recent-emotes.v1'
const recent = ref<RecentEmote[]>([])
const pickerRecent = ref<RecentEmote[]>([])
function loadRecent() {
  if (window.casterLiveChat) { window.casterLiveChat({ action: 'recent', item: null }); return }
  try {
    const stored: unknown = JSON.parse(localStorage.getItem(recentKey) ?? '[]')
    recent.value = Array.isArray(stored) ? stored.filter((item): item is string => typeof item === 'string').slice(0, recentLimit).map(name => ({ name })) : []
  } catch { recent.value = [] }
}
function saveAnchor(login = props.login) {
  if (timeline.value.length) window.casterLiveChat?.({ action: 'anchor', login, value: logHidden.value ? chatAnchor : readAnchor() })
}
function transferAnchor() { saveAnchor(); if (slash.value) discard() }
const emoji = ['😀', '😂', '🥹', '😍', '🤔', '😮', '😢', '😎', '🙌', '👏', '👍', '👀', '❤️', '🔥', '✨', '🎉', '💯', '💜', '🍿', '🎮']
const groups = computed(() => {
  const categories = new Map<string, { label: string; avatar?: string; icon?: string; logo?: string; emotes: Emote[] }>()
  categories.set('recent', { label: t('Recently used'), emotes: [] })
  const global: Emote[] = []
  const hype: Emote[] = []
  const official = room.value?.emotes ?? []
  const alias = (s: unknown) => typeof s === 'string' && ['hypetrain', 'twitchhypetrain'].includes(s.replace(/\s+/gu, '').toLowerCase())
  const native = (e: Emote) => !['third-party', 'bttv', '7tv', 'ffz'].includes(e.emote_type?.toLowerCase()) && (!e.provider || e.provider.toLowerCase() === 'twitch')
  const hypeIds = new Set(official.filter(e => native(e) && (e.hype_series ||
    [e.emote_type, e.owner_id, e.owner_name, e.emote_set_id, e.category, typeof e.emote_set === 'string' ? e.emote_set : e.emote_set?.name].some(alias))).map(e => e.id))
  const seen = new Set<string>()
  for (const emote of official) {
    if (seen.has(emote.id)) continue
    seen.add(emote.id)
    if (native(emote) && hypeIds.has(emote.id)) { hype.push(emote); continue }
    if (emote.emote_type === 'globals' || !emote.owner_id || emote.owner_id === '0') { global.push(emote); continue }
    const key = emote.owner_id
    if (!categories.has(key)) categories.set(key, {
      label: emote.owner_name || (key === room.value?.broadcaster ? props.login : t('Channel {a}', { a: key })),
      avatar: emote.owner_avatar,
      emotes: [],
    })
    categories.get(key)!.emotes.push(emote)
  }
  categories.set('global', { label: t('Twitch global'), emotes: global })
  const providers = [
    { key: 'bttv', label: 'BetterTTV', icon: 'BTTV', host: 'cdn.betterttv.net' },
    { key: '7tv', label: '7TV', icon: '7TV', logo: 'https://7tv.app/favicon.svg', host: 'cdn.7tv.app' },
    { key: 'ffz', label: 'FrankerFaceZ', icon: 'FFZ', logo: 'https://www.frankerfacez.com/static/images/favicon-32.png', host: 'cdn.frankerfacez.com' },
  ]
  providers.forEach(({key, label, icon, logo, host}, index) => {
    const entries = Object.entries(room.value?.providers?.[index] ?? room.value?.catalog ?? {})
    const emotes = entries
      .filter(([, image]) => room.value?.providers || image.startsWith(`https://${host}/`))
      .map(([name, image]) => ({ id: image, name, owner_id: '', emote_type: 'third-party' }))
    categories.set(key, { label, icon, logo, emotes })
  })
  categories.set('hype', { label: 'Hype Train', emotes: hype })
  categories.set('emoji', { label: 'Unicode emoji', icon: emoji[0], emotes: [] })
  const priority = (key: string) => key === 'recent' ? 0 : key === room.value?.broadcaster ? 1 : 2
  return [...categories].sort(([a], [b]) => priority(a) - priority(b))
})
const pickerGroups = computed(() => {
  const query = search.value.trim().toLowerCase()
  return Array.from(groups.value, ([key, group]) => {
    const matches = (name: string) => !query || [name, key, group.label].some(value => value.toLowerCase().includes(query))
    const symbols = key === 'recent'
      ? pickerRecent.value.map(item => item.name).filter(name => matches(name) && (emoji.includes(name) || !!pickerImage(name)))
      : key === 'emoji' ? emoji.filter(matches) : []
    return [key, { ...group, symbols, emotes: group.emotes.filter(emote => matches(emote.name)) }] as const
  }).filter(([key, group]) => (!query && key !== 'recent') || group.symbols.length || group.emotes.length)
})
const emoteList = ref<HTMLElement>()
watch([search, showEmotes], () => {
  if (!showEmotes.value) return
  category.value = pickerGroups.value[0]?.[0] ?? ''
  if (emoteList.value) emoteList.value.scrollTop = 0
})
watch(pickerGroups, groups => {
  if (showEmotes.value && !groups.some(([key]) => key === category.value)) {
    category.value = groups[0]?.[0] ?? ''
  }
})
watch(() => showEmotes.value ? JSON.stringify(room.value?.emotes ?? []) : undefined, async (_, previous) => {
  const list = emoteList.value
  if (previous === undefined || !showEmotes.value || !list) return
  if (list.scrollTop === 0) {
    if (!categoryChosen && previous === '[]' && room.value?.emotes?.length) {
      category.value = pickerGroups.value[0]?.[0] ?? ''
    }
    return
  }
  const top = list.getBoundingClientRect().top
  const anchor = Array.from(list.querySelectorAll<HTMLButtonElement>('.emote-grid button'))
    .find(button => button.getBoundingClientRect().bottom > top)
  if (!anchor) return
  const offset = anchor.getBoundingClientRect().top - top
  await nextTick()
  if (anchor.isConnected) list.scrollTop += anchor.getBoundingClientRect().top - list.getBoundingClientRect().top - offset
})
function locateGroup(key: string) {
  categoryChosen = true
  category.value = key
  emoteList.value?.querySelectorAll('section').forEach(section => {
    if (section.dataset.group === key) section.scrollIntoView({ block: 'start', inline: 'nearest' })
  })
}
const preview = ref<InstanceType<typeof EmotePreview>>()
const knownEmotes = computed(() => historyEmotes(
  [...(room.value?.backfill ?? []), ...(room.value?.lines ?? [])], room.value?.emotes
))
const mentionProfiles = computed(() => {
  const profiles = new Map<string, Line>()
  const lines = room.value?.lines.filter(line => line.user && !line.notice && !line.deleted) ?? []
  for (const line of lines) if (line.author) profiles.set(line.author.toLowerCase(), line)
  for (const line of lines) if (line.author_login) profiles.set(line.author_login.toLowerCase(), line)
  return profiles
})
const ownMentionNames = computed<string[]>(previous => {
  const names = room.value?.actor
    ? [room.value.delivery?.author, room.value.actor_name].flatMap(name => name ? [name.toLowerCase()] : [])
    : []
  return previous?.length === names.length && previous.every((name, index) => name === names[index]) ? previous : names
})
const mentionNames = computed(() => new Set([...mentionProfiles.value.keys(), ...ownMentionNames.value]))
function mediaParts(line: Line, saved: boolean) {
  if (line.deleted) return []
  const parts = chatParts(line, room.value?.catalog, saved && !line.fragments?.length ? knownEmotes.value : undefined, room.value?.cheermotes, mentionNames.value)
  return saved ? parts : parts.map(part => {
    if (!part.mention) return part
    const profile = part.mention_user ?? mentionProfiles.value.get(part.text.slice(1).toLowerCase())
    return profile ? { ...part, profile } : part
  })
}
function pickerImage(name: string) {
  const items = showEmotes.value ? pickerRecent.value : recent.value
  const stored = items.find(item => item.name === name)?.image
  if (stored && room.value?.providers?.some(provider => provider[name] === stored)) return stored
  const native = emotesByName.value.get(name)
  if (native) return twitchImage(native.id)
  const catalog = room.value?.catalog ?? {}
  return Object.hasOwn(catalog, name) ? catalog[name] : undefined
}

const emotesByName = computed(() => new Map((room.value?.emotes ?? []).map(emote => [emote.name, emote])))
const status: Record<string, string> = {
  connecting: t('Queued to connect to Twitch chat…'),
  preparing: t('Preparing Twitch chat…'),
  subscribing: t('Subscribing to Twitch chat…'),
  subscriptionlimit: t('Twitch chat subscription limit reached.'),
  busy: t('Chat is busy. Try again later.'),
  signedout: t('Sign in to Twitch from the stream wall.'),
  authorization: t('Twitch authorization has expired. Sign in again.'),
  permission: t('Chat and emote authorization is needed.'),
  unavailable: t('Could not connect to Twitch chat.'),
  handshake: t('Could not reach Twitch. Retrying…'),
  retrying: t('Retrying the chat subscription…'),
  limited: t('Twitch is limiting requests. Waiting to retry…'),
  paused: t('This room\'s connection is paused.'),
  failed: t('Connecting or subscribing failed 3 times in a row. Retries have stopped.'),
  disconnected: t('The chat connection dropped. Reconnecting…'),
  limit: t('Up to 64 channels can be connected at once. Close other chats and try again.'),
}

function open() {
  clearTimeout(busyTimer)
  if (loggedOut.value) return
  if (!window.casterLiveChat) return
  clearTimeout(readyTimer)
  bridgeMissing.value = false
  loadRecent()
  clearTimeout(subscriptionTimer)
  subscriptionTimer = undefined
  subscriptionTimedOut.value = false
  window.casterLiveChat({ action: 'open', login: props.login })
}
function retryHandshake() {
  if (!document.hidden && !loggedOut.value) {
    window.casterLiveChat?.({ action: 'retryhandshake', login: props.login })
  }
}
function retry() {
  if (room.value?.phase === 'handshake') {
    retryHandshake()
    return
  }
  window.casterLiveChat?.({ action: 'close', login: props.login })
  open()
}
let signedOut = false
let sequence = 0
const subscriptionTimedOut = ref(false)
let subscriptionTimer: ReturnType<typeof setTimeout> | undefined
let wakeTimer: ReturnType<typeof setInterval>
let busyTimer: ReturnType<typeof setTimeout>
let busyDelay = 500
function receive(event: Event) {
  if (signedOut) return
  const update = (event as CustomEvent<{ sequence: number; login: string; room: Room }>).detail
  if (update.login !== props.login || update.sequence <= sequence) return
  sequence = update.sequence
  clearTimeout(busyTimer)
  if (update.room.phase === 'busy') {
    busyTimer = setTimeout(open, busyDelay)
    busyDelay = Math.min(busyDelay * 2, 10000)
  } else {
    busyDelay = 500
  }
  if (update.room.phase !== 'subscribing' || !subscriptionTimer) {
    clearTimeout(subscriptionTimer)
    subscriptionTimer = undefined
    subscriptionTimedOut.value = false
    if (update.room.phase === 'subscribing') {
      subscriptionTimer = setTimeout(() => { subscriptionTimedOut.value = true }, 45000)
    }
  }
  if (update.room.phase !== "ready" && slash.value) discard()
  if (room.value?.actor && update.room.actor && (room.value?.actor !== update.room.actor || (room.value?.broadcaster && room.value.broadcaster !== update.room.broadcaster))) {
    showEmotes.value = false
    if (room.value?.actor !== update.room.actor) {
      recent.value = pickerRecent.value = []
      loadRecent()
    }
    parent.value = pinId.value = ''
    outbound.reset()
    clearDraft()
    cancel()
  }
  if (room.value?.actor && !update.room.actor) {
    showEmotes.value = false
    parent.value = pinId.value = ''
    outbound.reset()
    clearDraft()
    window.casterLiveChat?.({ action: 'draft', login: props.login, value: '' })
    cancel()
  }
  if (!room.value) parent.value = update.room.draft_parent ?? ''
  if (!room.value && messageBox.value && update.room.draft) {
    messageBox.value.textContent = update.room.draft
    message.value = draft.update(messageBox.value)
  }
  const anchor = logHidden.value ? chatAnchor : room.value ? readAnchor() : update.room.anchor
  if (!logHidden.value) following.value = !anchor
  outbound.reconcile(update.room)
  room.value = update.room
  nextTick(() => {
    if (!logHidden.value) restoreAnchor(anchor)
    if (props.detached && !mountedRoom && log.value?.isConnected) {
      window.casterLiveChat?.({ action: 'mounted', login: props.login })
    }
  })
}
function send() {
  if (busy.value || pending.value || permissionPending.value || room.value?.phase !== 'ready') return
  const text = message.value.trim()
  if (composing || !text || room.value?.phase !== 'ready') return
  if (slash.value) {
    if (/[\p{Cc}\u2028\u2029]/u.test(message.value)) { commandStatus.value = t('Commands cannot contain control characters or line breaks.'); return }
    return execute(text)
  }
  commandStatus.value = ''
  if (parent.value) {
    const line = replyLine.value
    if (!line || !room.value.actor) return
    const body = replyBody(text,line)
    if (!body || commandText(body).startsWith('/') || /[\p{Cc}\u2028\u2029]/u.test(body)) {
      commandStatus.value = t('Enter a reply. Replies cannot contain commands or line breaks.')
      return
    }
    if (!outbound.post(body,line)) return
  } else {
    if (messageLength(text)>messageLimit || /[\p{Cc}\u2028\u2029]/u.test(text)) {
      commandStatus.value = t('Messages cannot contain control characters or line breaks.')
      return
    }
    if (!outbound.post(text)) return
  }
  showEmotes.value = false
  parent.value = ''
  clearDraft()
  nextTick(() => messageBox.value?.focus())
}

function original(entry:Entry) {
  return room.value?.lines.find(line => !line.deleted && !line.notice && line.id === entry.parent && line.user === entry.user)
}
function resend(entry:Entry) {
  if (!available.value || composing || (entry.parent && !original(entry))) return
  outbound.post(entry.message,original(entry),entry)
}
function editPost(entry:Entry) {
  const editor = messageBox.value
  if (!available.value || composing || !editor || message.value || parent.value || (entry.parent && !original(entry))) return
  recall.reset()
  draft.restore(editor,entry.message,pickerImage)
  message.value = draft.update(editor)
  replyTo(original(entry)?.id)
}
function permissionResult(event: Event) {
  const { success, message } = (event as CustomEvent<{ success: boolean; message: string }>).detail
  permissionPending.value = false
  permissionMessage.value = message
  if (success) open()
}
function login() {
  signedOut = false
  loggedOut.value = false
  open()
}
function logout() {
  clearTimeout(subscriptionTimer)
  subscriptionTimer = undefined
  subscriptionTimedOut.value = false
  signedOut = true
  recent.value = pickerRecent.value = []
  loggedOut.value = true
  parent.value = pinId.value = ''
  speaker.value = undefined
  room.value = null
  outbound.reset()
  clearDraft()
  showEmotes.value = false
  permissionPending.value = false
  permissionMessage.value = ''
}
const emit = defineEmits<{ profile: [login: string, user: string, author: string, authorLogin: string, room: ProfileRoom, anchor: {x:number; y:number}] }>()
const finishedWatch = ref('')
const canceledBanner = ref<WatchedRaid>()
watch(canceledWatch, nonce => {
  const current = watched.value
  if (!current || nonce !== 'watch-' + current.id) return
  finishedWatch.value = current.id
  canceledBanner.value = {...current, outcome: 'canceled', endsAt: Date.now() + 3000}
})
const raidRole = computed(() => access.value?.owner || (!!room.value?.actor && room.value.actor === room.value.broadcaster)
  ? 'owner' : access.value?.manager ? 'moderator' : undefined)
const banner = computed<WatchedRaid | undefined>(() => {
  const extra = watched.value?.id === finishedWatch.value ? undefined : watched.value
  const local = raid.value
  if (!local?.start) return extra ?? canceledBanner.value
  const match = extra?.target === local.id && Math.abs(extra.startedAt - local.start) < 10000 ? extra : undefined
  if (match && match.outcome !== 'pending') return match
  if (local.nonce === goingRaid.value) return
  return {
    id: match?.id ?? local.nonce ?? '', source: room.value?.broadcaster ?? '', target: local.id,
    login: local.to, name: match?.name ?? local.to, avatar: match?.avatar ?? '',
    viewers: match?.viewers ?? null, startedAt: local.start, endsAt: local.start + 90000,
    outcome: 'pending', raidNowAt: match?.raidNowAt ?? 0
  }
})
function cancelBanner() {
  if (raid.value) cancelRaid()
  else if (watched.value && raidRole.value === 'owner') cancelRaid(watched.value)
}
function finishWatched(event: Event) {
  const data = (event as CustomEvent).detail
  const current = watched.value
  if (current && data.sourceId === current.source && data.targetId === current.target &&
      Math.abs(Date.parse(data.timestamp) - current.startedAt - 60000) <= 60000) finishedWatch.value = current.id
}
window.addEventListener('cw-command-raid', finishWatched)
onBeforeUnmount(() => window.removeEventListener('cw-command-raid', finishWatched))
function openProfile(user: string, author: string, authorLogin: string | undefined, event: MouseEvent) {
  const rect = (event.currentTarget as HTMLElement).getBoundingClientRect()
  const anchor = event.detail ? {x:event.clientX, y:event.clientY} : {x:rect.left, y:rect.bottom}
  openProfileAt(user, author, authorLogin ?? '', anchor)
}
function openProfileAt(user: string, author: string, authorLogin: string, anchor: {x:number; y:number}) {
  if (room.value) emit('profile', props.login, user, author, authorLogin, room.value, anchor)
}
function nickname(line: Line) {
  return preferences.value.twitch ? chatColor(line.color, nicknameColor.value) : nicknameColor.value
}
function addEmote(emote: string, image = pickerImage(emote)) {
  if (!messageBox.value || composing || busy.value) return
  const pickerFocus = document.activeElement instanceof HTMLElement && emotePanel.value?.contains(document.activeElement) ? document.activeElement : null
  const next = draft.insert(messageBox.value, emote, { image, pad: true })
  if (next === null) return
  pickerFocus?.focus()
  message.value = next
  if (slash.value) return
  recent.value = [{name: emote, image}, ...recent.value.filter(item => item.name !== emote)].slice(0, recentLimit)
  if (window.casterLiveChat) window.casterLiveChat({ action: 'recent', item: {name: emote, image} })
  else try { localStorage.setItem(recentKey, JSON.stringify(recent.value.map(item => item.name))) } catch {}
}
function receiveRecent(event: Event) {
  if (signedOut) return
  const items = (event as CustomEvent<RecentEmote[]>).detail
  recent.value = items.slice(0, recentLimit)
}
onMounted(() => {
  document.addEventListener('selectionchange', rememberSelection)
  document.addEventListener('click', outsidePicker, true)
  window.addEventListener('cw-detached-mounted', acknowledgeMount)
  window.addEventListener('cw-recent-emotes', receiveRecent)
  readyTimer = setTimeout(() => { bridgeMissing.value = !window.casterLiveChat }, 5000)
  window.addEventListener('cw-chat-link-error', linkFailed)
  window.addEventListener('cw-chat-transfer', transferAnchor)
  window.addEventListener('pagehide', transferAnchor)
  window.addEventListener('cw-ready', open)
  window.addEventListener('online', retryHandshake)
  document.addEventListener('visibilitychange', retryHandshake)
  let lastTick = Date.now()
  wakeTimer = setInterval(() => {
    const now = Date.now()
    if (now - lastTick > 20000) retryHandshake()
    lastTick = now
  }, 5000)
  window.addEventListener('cw-archive-cleared', clearBackfill)
  window.addEventListener('cw-live-chat', receive)
  window.addEventListener('cw-grant-start', grantStart)
  window.addEventListener('cw-chat-permissions', permissionResult)
  window.addEventListener('cw-chat-logout', logout)
  window.addEventListener('cw-chat-login', login)
  open()
})
onBeforeUnmount(() => {
  actionResize?.disconnect()
  clearTimeout(subscriptionTimer)
  document.removeEventListener('selectionchange', rememberSelection)
  document.removeEventListener('click', outsidePicker, true)
  window.removeEventListener('cw-detached-mounted', acknowledgeMount)
  window.removeEventListener('cw-recent-emotes', receiveRecent)
  clearTimeout(readyTimer)
  saveAnchor()
  window.removeEventListener('cw-chat-link-error', linkFailed)
  window.removeEventListener('cw-chat-transfer', transferAnchor)
  window.removeEventListener('pagehide', transferAnchor)
  window.removeEventListener('cw-ready', open)
  window.removeEventListener('online', retryHandshake)
  document.removeEventListener('visibilitychange', retryHandshake)
  clearInterval(wakeTimer)
  clearTimeout(busyTimer)
  window.removeEventListener('cw-archive-cleared', clearBackfill)
  window.removeEventListener('cw-live-chat', receive)
  window.removeEventListener('cw-grant-start', grantStart)
  window.removeEventListener('cw-chat-permissions', permissionResult)
  window.removeEventListener('cw-chat-logout', logout)
  window.removeEventListener('cw-chat-login', login)
})
</script>

<template>
  <div class="live-chat" @keydown.esc="closePicker">
    <div class="chat-log-content" :hidden="logHidden">
    <RaidBanner v-if="banner" :raid="banner" :login="props.login" :role="raidRole"
      :cancelable="!!raid || raidRole === 'owner'" :busy="busy || !!pending || permissionPending"
      :open-twitch="() => openTwitch('chat')" @cancel="cancelBanner"/>
    <PinnedMessage v-if="room?.phase === 'ready' && pins.length" :key="[room.broadcaster, room.actor, !!room.official_pins].join('/')"
      :pins="pins" :busy="busy || !!pending || permissionPending" @change="changePin" />
    <p v-if="bridgeMissing" role="status">{{ t('Could not connect to the desktop chat. Close the window and open it again.') }}</p>
    <p v-else-if="subscriptionTimedOut" role="status">{{ t('No connection result yet') }}</p>
    <p v-else-if="room?.phase === 'ready' && !timeline.length && !pins.length" role="status">{{ t('Connected') }}</p>
    <p v-else-if="room?.phase === 'permission' && !needsUpgrade" role="status">{{ t('The chat subscription was interrupted. Reconnect.') }}</p>
    <p v-else-if="!loggedOut && room?.phase === 'subscriptionlimit'" role="status"><CircleX :size="16" aria-hidden="true"/> {{ status.subscriptionlimit }}</p>
    <p v-else-if="room?.phase !== 'ready'" role="status">{{ status[loggedOut ? 'signedout' : (room?.phase ?? 'connecting')] }}</p>
    <p v-if="permissionPending" role="status">{{ t('Complete authorization in the browser with the current Twitch account.') }}</p>
    <p v-else-if="permissionMessage" role="status">{{ permissionMessage }}</p>
    <button v-if="permissionPending && room?.phase !== 'permission'" type="button" @click="cancelUpgrade">{{ t('Cancel authorization') }}</button>
    <template v-if="room?.phase === 'permission'">
      <button v-if="!permissionPending && !needsUpgrade" type="button" :aria-label="t('Reconnect')" :title="t('Reconnect')" @click="retry"><RefreshCw :size="16" aria-hidden="true"/></button>
      <button v-else-if="!permissionPending" type="button" @click="upgrade">{{ t('Grant missing Twitch permissions') }}</button>
      <button v-else type="button" @click="cancelUpgrade">{{ t('Cancel authorization') }}</button>
    </template>
    <button v-else-if="room?.phase !== 'subscriptionlimit' && (subscriptionTimedOut || ['paused','failed','unavailable','limit','limited','busy','authorization','handshake'].includes(room?.phase ?? ''))" type="button" :aria-label="t('Reconnect')" :title="t('Reconnect')" @click="retry"><RefreshCw :size="16" aria-hidden="true"/></button>
    <p v-if="fontStatus && fontStatus !== t('The selected font is applied. Missing characters use the system font.')" role="status">{{ fontStatus }}</p>
    <div ref="log" class="chat-log" :class="fontClass" :style="{ color: messageColor, fontFamily }" role="log" :aria-label="t('Twitch chat messages')" tabindex="0" @scroll.passive="!logHidden && (updateFollowing(), saveAnchor())">
      <div ref="rows" class="chat-lines">
        <template v-for="({line, saved, entry, compact}, index) in timeline" :key="line.id">
          <small v-if="compact && entry" :data-line-id="line.id" :data-delivery="entry.status" role="status">{{ reason(entry) }}</small>
          <ChatLine v-else-if="entry" :login="props.login" :line="line" :badges="room?.badges" :nickname="nickname(line)"
            :data-line-id="line.id" :data-delivery="entry.status" :class="{sending:pendingPost(entry), 'chat-striped': stripes.get(line.id)}"
            :timestamps="preferences.timestamps" :parts="mediaParts(line,true)">
            <ChatReplyPreview v-if="original(entry)" :author="original(entry)!.author" :body="original(entry)!.text"
              :parent="original(entry)" :catalog="room?.catalog" :known="knownEmotes"/>
            <div v-else-if="entry.parent" class="reply-preview"><Reply :size="13"/> {{ t('Reply') }}</div>
            <template #tail>
              <small v-if="pendingPost(entry)" role="status">{{ t('Sending…') }}</small>
              <span v-else-if="entry.status !== 'accepted'" class="delivery-actions">
                <small v-if="!retryable(entry)">{{ reason(entry) }}</small>
                <button type="button" :title="message || parent ? t('Finish your draft before editing this message.') : t('Edit message')"
                  :aria-label="t('Edit message')" :disabled="!available || !!message || !!parent || !!(entry.parent && !original(entry))" @click="editPost(entry)"><Pencil :size="14"/></button>
                <span v-if="retryable(entry)" :title="reason(entry)">
                  <button type="button" class="retry-post" :aria-label="t('Resend. {a}',{a:reason(entry)})" :title="reason(entry)"
                    :disabled="!available || !!cooldown || !!(entry.parent && !original(entry))" @click="resend(entry)"><RotateCcw :size="16"/></button>
                </span>
              </span>
            </template>
          </ChatLine>
          <ChatLine v-else :class="stripes.get(line.id) ? 'chat-striped' : ''" @pointerenter="watchActions" @pointerleave="unwatchActions" @focusin="watchActions" @focusout="unwatchActions" @conversation="speaker = line" :login="props.login" :data-line-id="line.id" :line="line" :badges="room?.badges"
            :rewards="room?.rewards" :points-icon="room?.points_icon" :clip-actor="!saved ? room?.actor : undefined" :aria-live="saved ? 'off' : undefined" :timestamps="preferences.timestamps && !line.received_only && !!line.timestamp && Number.isFinite(Date.parse(line.timestamp))" :parts="mediaParts(line, saved)" :nickname="nickname(line)" :openable="!saved" :own-mention-names="ownMentionNames" :actor="room?.actor" @profile="openProfile" @enlarge="preview?.open($event)">
            <template v-if="!saved && !line.deleted">
              <ChatReplyPreview v-if="line.reply" :author="line.reply.parent_user_name" :body="line.reply.parent_message_body"
                :parent="linesById.get(line.reply.parent_message_id)" :catalog="room?.catalog" :known="knownEmotes"/>
            </template>
            <template v-if="!saved && !line.deleted" #actions>
              <span v-if="available && line.user && /^[a-zA-Z0-9-]{1,64}$/.test(line.id)" class="row-actions">
                <button v-if="canPin && !room?.official_pins?.some(pin => pin.id === line.id)" :aria-label="t('Pinned message')" :title="t('Pinned message')" @click="pinId = line.id"><Pin :size="15"/></button>
                <button :aria-label="t('Reply')" :title="t('Reply')" @click="replyTo(line.id)"><Reply :size="15"/></button>
              </span>
            </template>
          </ChatLine>
          <HistoryDivider v-if="index === lastSaved" :timestamp="line.timestamp" />
        </template>
      </div>
    </div>
    <PinDialog v-if="pinLine && canPin && available" :login="props.login" :line="pinLine" @close="pinId = ''" @submit="submitPin"/>
    <Conversation v-if="speaker && room" :speaker="speaker" :room="room" :login="props.login" @close="speaker = undefined"/>
    <EmotePreview ref="preview" />
    <button v-if="!following" type="button" @click="jumpToLatest">{{ t('Jump to latest messages') }}</button>
    <p v-if="room?.error" role="status">{{ room.error }}</p>
    </div>
    <ChatUsers v-if="usersOpen" :class="fontClass" :style="{ fontFamily }" :login="props.login" :lines="room?.lines ?? []" :badges="room?.badges"
      :profiles="!!room?.actor" :community="room?.community" :mention="!!available" :whisper="!!whisperActor && !whisperBlocked && !!access?.features.includes('whisper')"
      @profile="openProfileAt" @mention="mentionUser" @whisper="openWhisper(props.login, $event)" @close="closeUsers"/>
    <CommandPanel v-if="pending" :pending="pending" :login="props.login" @cancel="cancel()" @proceed="proceed" />
    <div v-if="slash && room?.phase === 'ready'" class="chat-hints" :key="key">
      <div v-if="lookupError || access?.role_error">
        {{ lookupError || access?.role_error }}
        <button :disabled="busy || !!pending || permissionPending" @click="retryAccess">{{ t('Check permissions again') }}</button>
      </div>
      <small v-if="access?.message">{{ access.message }}</small>
      <div v-if="selected && mode && key !== '/help'">
        <strong>{{ selected.label }}</strong> {{ selected.usage }}
        <small :class="mode" class="command-mode">{{ badges[mode] }}</small>
        <div v-if="reasons[mode] && commandStatus !== reasons[mode] && !(commandStatus && mode === 'checking')">{{ reasons[mode] }}</div>
        <button v-if="mode === 'grant' && !permissionPending" @click="authorize(selected.feature)">{{ t('Grant missing permissions') }}</button>
        <button v-if="mode === 'editor'" :disabled="busy || permissionPending" @click="$event.isTrusted && execute(message.trim(), true)">{{ t('Send marker as channel editor') }}</button>
        <template v-if="['website','editor','denied','check','unknown'].includes(mode)">
          <div>{{ instructions }}</div>
          <button class="website" @click="$event.isTrusted && openTwitch(selected.key === '/channel' ? 'channel' : 'chat')">{{ t('Open #{a} on Twitch', { a: props.login }) }}</button>
          <button v-if="selected.key !== '/channel'" @click="$event.isTrusted && openTwitch('browser')">{{ t('System browser ↗') }}</button>
        </template>
      </div>
      <button v-if="needsCheck && !permissionPending" @click="authorize('check')">{{ t('Grant permissions and check moderation status') }}</button>
      <template v-if="!selected || key === '/help' || hints.length > 1">
        <div class="hint-heading" v-if="hints.length"><strong>{{ t('Chat commands') }}</strong><small>{{ t('Tab to fill in') }}</small></div>
        <button v-for="(item,index) in hints" :key="item.key" class="command-hint" :class="{highlighted:index===highlighted}" @pointermove="highlighted = index"
          :title="[item.key,item.usage,item.label].join(' ')" @click="fillHint(item.key)">
          <b>{{ item.key }}</b><span>{{ summaries[item.names[0]] ?? item.label.split(/[，·,]/)[0] }}</span>
          <small :class="hintState(item)">{{ badges[hintState(item)] }}</small>
        </button>
        <div v-if="!hints.length">{{ t('No matching commands. Type /help for usage.') }}</div>
      </template>
    </div>
    <p v-if="commandStatus" class="command-status" role="status">{{ commandStatus }}</p>
    <small v-if="cooldown" class="chat-cooldown" role="status">{{ t('Send again in {a}s',{a:cooldown}) }}</small>
    <ChatThread v-if="!logHidden && parent && room" :key="parent" :class="fontClass" :style="{ fontFamily }" :room="room" :login="props.login" :nickname="nickname" :target="replyLine" :parent-line="replyLine?.reply && linesById.get(replyLine.reply.parent_message_id)" :known="knownEmotes" :busy="busy" @cancel="replyTo()"/>
    <div v-if="showEmotes && room?.phase === 'ready'" :id="panelId" ref="emotePanel" class="chat-emotes" :class="{ expanded: emotesExpanded }" :aria-label="t('Choose emote')">
      <div class="emote-search">
        <input ref="searchInput" v-model="search" type="search" autocomplete="off" :aria-label="t('Search emotes')" :placeholder="t('Search emotes')">
        <button class="emote-clear" type="button" :aria-label="t('Clear')" :title="t('Clear')" :disabled="!search" @click="clearSearch">
          <X :size="16" aria-hidden="true"/>
        </button>
        <button class="emote-resize" type="button" :aria-expanded="emotesExpanded" :aria-controls="panelId+'-options'"
          :aria-label="emoteSizeLabel" :title="emoteSizeLabel" @click="emotesExpanded = !emotesExpanded">
          <ChevronDown v-if="emotesExpanded" :size="18" aria-hidden="true"/><ChevronUp v-else :size="18" aria-hidden="true"/>
        </button>
      </div>
      <nav :aria-label="t('Emote categories')">
        <button v-for="[key, group] in pickerGroups" :key="key" type="button" :aria-label="group.label" :title="group.label" :aria-pressed="category === key" @click="locateGroup(key)"><img v-if="group.avatar" :src="group.avatar" alt="" width="20" height="20" referrerpolicy="no-referrer"><Clock v-else-if="key === 'recent'" :size="22" aria-hidden="true"/><svg v-else-if="key === 'global'" aria-hidden="true" width="20" height="20" viewBox="0 0 2400 2800"><polygon fill="#fff" points="2200,1300 1800,1700 1400,1700 1050,2050 1050,1700 600,1700 600,200 2200,200"/><path fill="#9146ff" d="M500,0L0,500v1800h600v500l500-500h400l900-900V0H500z M2200,1300l-400,400h-400l-350,350v-350H600V200h1600V1300z"/><rect fill="#9146ff" x="1700" y="550" width="200" height="600"/><rect fill="#9146ff" x="1150" y="550" width="200" height="600"/></svg><svg v-else-if="key === 'hype'" class="emote-hype-icon" width="20" height="20" viewBox="0 0 20 20" aria-hidden="true"><path fill="currentColor" fill-rule="evenodd" d="M3 2h3v5h2V4h2v3h6V4h-4V2h6v13h-1a2.5 2.5 0 0 1-5 0H9a2.5 2.5 0 0 1-5 0H2V7h1V2Zm1 7v3h12V9H4Z"/></svg><template v-else>
          <img v-if="group.logo" :src="group.logo" class="emote-provider-logo" alt="" width="20" height="20" :crossorigin="key === 'ffz' ? 'anonymous' : undefined" referrerpolicy="no-referrer" hidden @load="($event.currentTarget as HTMLImageElement).hidden = false">
          <span aria-hidden="true">{{ group.icon || group.label.slice(0, 1) }}</span>
        </template></button>
      </nav>
      <div :id="panelId+'-options'" ref="emoteList" class="emote-options" :aria-label="t('Emotes')">
        <p v-if="!pickerGroups.length" role="status">{{ t('No matching emotes.') }}</p>
        <section v-for="[key, group] in pickerGroups" :key="key" :data-group="key">
          <h3><img v-if="group.avatar" :src="group.avatar" alt="" width="20" height="20" loading="lazy" referrerpolicy="no-referrer">{{ group.label }}</h3>
          <div class="emote-grid">
          <button v-for="name in group.symbols" :key="name" type="button" :aria-label="name" :title="name" @click="addEmote(name)">
            <ChatMedia v-if="pickerImage(name)" :image="pickerImage(name)!" :text="name" />
            <template v-else>{{ name }}</template>
          </button>
        <button v-for="emote in group.emotes" :key="emote.id + '/' + emote.name" type="button"
          :aria-label="emote.name" :title="emote.name" @click="addEmote(emote.name, emote.emote_type === 'third-party' ? emote.id : twitchImage(emote.id))">
          <ChatMedia :image="emote.emote_type === 'third-party' ? emote.id : twitchImage(emote.id)"  :text="emote.name" />
        </button>
          </div>
        </section>
      </div>
    </div>
    <form class="chat-compose" @submit.prevent="send">
      <div v-if="mentionOptions.length" class="chat-mentions" @mousedown.prevent>
        <div class="mention-heading">{{ t('↑ ↓ Select · Tab or Enter to fill · Esc to close') }}</div>
        <div :id="mentionId" role="listbox" :aria-label="t('Recent chatters')">
          <div v-for="(item,i) in mentionOptions" :key="item.login" :id="mentionId+'-'+i" role="option"
            :aria-selected="i === mentionIndex" @pointermove="mentionIndex = i" @click="mentions.choose(item.login)">
            <strong>{{ item.name }}</strong><span>@{{ item.login }}</span>
          </div>
        </div>
      </div>
      <ChatBadge v-if="ownBadge" own :badge="ownBadge.key" :image="ownBadge.image" :subscription="room?.own_subscription"/>
      <div :key="editorVersion" ref="messageBox" class="chat-editor" :class="fontClass" :style="{ fontFamily }" :data-prompt="replyLine ? '@' + replyLine.author : t('Type a message')" spellcheck="false" role="combobox" :aria-label="t('Chat message')"
        aria-autocomplete="list" :aria-expanded="!!mentionOptions.length" :aria-controls="mentionOptions.length ? mentionId : undefined"
        :aria-activedescendant="mentionOptions.length ? mentionId+'-'+mentionIndex : undefined" @blur="mentions.close"
        :aria-placeholder="t('Type a message')" :aria-disabled="room?.phase !== 'ready'"
        :contenteditable="room?.phase === 'ready' && !busy && !permissionPending" @error.capture="imageFailed" @input="editorInput" @keydown="editorKey"
        @beforeinput="beforeEditorInput" @paste="paste" @copy="copyDraft($event)" @cut="copyDraft($event, true)" @drop.prevent
        @compositionstart="composition(true)" @compositionend="composition(false)"></div>
      <button ref="emoteTrigger" class="emote-trigger" type="button" :aria-label="t('Choose emote')" :title="t('Choose emote')" :disabled="busy || room?.phase !== 'ready'" :aria-expanded="showEmotes" :aria-controls="panelId" @pointerdown="rememberSelection" @click="togglePicker">
        <FaceSlightlySmiling :size="20" aria-hidden="true"/>
      </button>
      <button ref="sendButton" type="submit" :disabled="room?.phase !== 'ready' || !!(parent && !replyLine) || !message.trim() || (!slash && !!cooldown) || busy || permissionPending || !!(mode && reasons[mode] && selected?.feature !== 'whisper')">{{ slash ? t('Run') : parent ? t('Reply') : t('Send') }}</button>
    </form>
    <div class="twitch-links"><button type="button" :aria-label="raid ? t('System browser') : t('Open channel on Twitch')" :title="raid ? t('System browser') : t('Open channel on Twitch')" @click="$event.isTrusted && openTwitch(raid ? 'browser' : 'channel')"><ExternalLink :size="16" aria-hidden="true"/></button><button type="button" :aria-label="t('Drops inventory')" :title="t('Drops inventory')" @click="$event.isTrusted && openTwitch('drops')"><Gift :size="16" aria-hidden="true"/></button>
      <button ref="usersButton" class="users-entry" type="button" :title="t('Community')" :aria-label="t('Community')" :aria-pressed="usersOpen" @click="usersOpen = !usersOpen"><Users :size="16" aria-hidden="true"/></button>
    </div>
    <p v-if="linkError" role="status">{{ linkError }}</p>
    <small v-if="!slash && messageLength(message) >= messageLimit" role="status">{{ t('Reached the 500 character limit') }}</small>
  </div>
</template>
