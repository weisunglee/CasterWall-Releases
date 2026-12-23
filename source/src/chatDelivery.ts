import { computed, ref, watch, type Ref } from 'vue'
import { t } from './i18n'
import { requestId } from './chatCommands'
import type { Line } from './ChatLine.vue'

export interface Post {
  action:'send'
  login:string
  actor:string
  broadcaster:string
  nonce:string
  message:string
  retry?:string
  reply_parent_message_id?:string
  user?:string
}

export interface Entry {
  nonce:string
  message:string
  timestamp:number
  status:string
  parent?:string
  user?:string
  id?:string
  reason?:string
  retry?:string
}

export interface Delivery {
  entries:Entry[]
  receipts:string[]
  candidates?:string[]
  inputs:string[]
  author?:string
  manager?:boolean
  slow?:number
  slow_until?:number
  limited_until?:number
}

interface Channel {
  actor?:string
  broadcaster:string
  phase:string
  own_badges?:string[]
  lines:Line[]
  delivery?:Delivery
}

export function reason(entry:Entry) {
  const labels:Record<string,string> = {
    queued:t('Sending…'), sending:t('Sending…'),
    duplicate:t('Twitch rejected a duplicate message. Edit it before trying again.'),
    review:t('Held for moderation. Check chat before sending again.'),
    unknown:t('Delivery unconfirmed. Check chat before sending again.'),
    permission:t('Check chat access and your Twitch permissions.'),
    target:t('The original message is no longer available.'),
    busy:t('Chat is busy. Try again later.'),
    rate:t('You are sending messages too quickly. Try again later.'),
    rejected:t('Twitch did not accept this message.'),
  }
  return [labels[entry.status],entry.reason].filter(Boolean).join(' ')
}

export function pendingPost(entry:Entry) {
  return entry.status === 'queued' || entry.status === 'sending'
}

export function retryable(entry:Entry) {
  return !pendingPost(entry) && !['accepted','unknown','review'].includes(entry.status)
}

export function useDelivery(login:string, room:Ref<Channel|null>) {
  const local = ref<Entry[]>([])
  const time = ref(Date.now())
  const until = ref(0)
  const privileged = computed(() => {
    const state = room.value
    return state && (state.actor === state.broadcaster || state.delivery?.manager ||
      state.own_badges?.some(key => /^(vip|moderator|lead_moderator|broadcaster)\//.test(key)))
  })
  const deadline = computed(() => Math.max(room.value?.delivery?.limited_until ?? 0,
    privileged.value ? 0 : Math.max(until.value,room.value?.delivery?.slow_until ?? 0)))
  const cooldown = computed(() => Math.max(0,Math.ceil((deadline.value-time.value)/1000)))
  const attempts = computed(() => {
    const replaced = new Set(local.value.map(e => e.retry))
    const remote = room.value?.delivery?.entries.filter(e => !replaced.has(e.nonce)) ?? []
    return [...remote,...local.value]
  })
  const expiredThrough = ref(0)
  const entries = computed(() => attempts.value.map(entry =>
    pendingPost(entry) && entry.timestamp <= expiredThrough.value ? {...entry,status:'unknown'} : entry))
  const nextExpiry = computed(() => Math.min(...entries.value.filter(pendingPost).map(entry => entry.timestamp+24000)))
  watch(nextExpiry,(at,_,cleanup) => {
    if (!Number.isFinite(at)) return
    const timer = setTimeout(() => { expiredThrough.value = at-24000 },Math.max(0,at-Date.now()))
    cleanup(() => clearTimeout(timer))
  })
  watch(deadline, (end,_,cleanup) => {
    time.value = Date.now()
    if (end <= time.value) return
    const timer = setInterval(() => {
      time.value = Date.now()
      if (time.value >= end) clearInterval(timer)
    },200)
    cleanup(() => clearInterval(timer))
  })
  function reconcile(next:Channel) {
    const receipts = new Set([...(next.delivery?.receipts ?? []),...(next.delivery?.entries.map(e => e.nonce) ?? [])])
    if (local.value.length) local.value = local.value.filter(e => !receipts.has(e.nonce))
    if (!local.value.length && next.delivery) until.value = 0
  }
  function reset() {
    local.value = []
    expiredThrough.value = 0
    until.value = 0
  }
  const inputs = computed(() => {
    const values = [...(room.value?.delivery?.inputs ?? [])]
    for (const item of local.value) if (values[values.length-1] !== item.message) values.push(item.message)
    return values.slice(-50)
  })
  function post(message:string,parent?:Line,retry?:Entry) {
    const state = room.value
    if (!state?.actor || !state.broadcaster || state.phase !== 'ready' || !window.casterLiveChat ||
        deadline.value > Date.now() || (retry && (!retryable(retry) || !entries.value.includes(retry)))) return false
    const nonce = requestId()
    const timestamp = Date.now()
    if (!privileged.value) until.value = timestamp + Math.max(1,state.delivery?.slow ?? 0)*1000
    local.value.push({nonce,message,timestamp,status:'queued',parent:parent?.id,user:parent?.user,retry:retry?.nonce})
    window.casterLiveChat({action:'send',login,actor:state.actor,broadcaster:state.broadcaster,nonce,message,
      reply_parent_message_id:parent?.id,user:parent?.user,retry:retry?.nonce})
    return true
  }
  return {entries,inputs,cooldown,post,reconcile,reset}
}

export function inputRecall(restore:(editor:HTMLElement,text:string) => void) {
  let original:Node[] | undefined
  let position = 0
  let values:string[] = []
  function reset() {
    original = undefined
    values = []
    position = 0
  }
  function move(event:KeyboardEvent,editor:HTMLElement,inputs:string[]) {
    const up = event.key === 'ArrowUp'
    if ((!up && event.key !== 'ArrowDown') || event.ctrlKey || event.metaKey || event.altKey || event.shiftKey ||
        (!original && (!up || !inputs.length))) return false
    const selection = window.getSelection()
    if (!selection?.rangeCount || !selection.isCollapsed || !editor.contains(selection.anchorNode)) return false
    const range = selection.getRangeAt(0)
    const contents = document.createRange()
    contents.selectNodeContents(editor)
    const rects = Array.from(contents.getClientRects()).filter(rect => rect.height)
    if (rects.length) {
      const caret = range.getBoundingClientRect()
      const edge = up ? rects[0] : rects[rects.length-1]
      if (caret.height && (up ? caret.top >= edge.bottom : caret.bottom <= edge.top)) return false
      if (!caret.height && rects.some(rect => rect.top >= rects[0].bottom)) return false
    }
    if (!original) {
      original = Array.from(editor.childNodes,node => node.cloneNode(true))
      values = inputs
      position = values.length
    }
    event.preventDefault()
    position = Math.max(0,position + (up ? -1 : 1))
    if (position === values.length) {
      editor.replaceChildren(...original)
      reset()
    } else restore(editor,values[position])
    selection.selectAllChildren(editor)
    selection.collapseToEnd()
    return true
  }
  return {move,reset}
}
