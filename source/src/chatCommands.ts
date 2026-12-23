import type { WatchedRaid } from './RaidBanner.vue'
import { t } from './i18n'
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import type { ProfileRoom } from './chatParts'
import catalog from './commands.json'

export interface Options {
  start?: number
  nonce?: string
  kind: 'poll' | 'prediction' | 'manage' | 'raid' | 'warn'
  id: string
  to: string
  title: string
  status: string
  choices: { id: string; title: string }[]
}
interface Access {
  role_pending?: boolean
  role_error?: string | null
  actor: string
  manager: boolean
  owner: boolean
  features: string[]
  ban: boolean
  delete: boolean
  message: string
  code?: string
  options?: Options
}
export type Fields = { title: string; choices: string[]; seconds: number } | { id: string; status: string; winner?: string }
interface Operation { raid_nonce?: string; editor?: boolean; actor?: string; reply_parent_message_id?: string; text: string; pin_version?: string; user?: string; form?: Fields }
interface Pending extends Operation { options: Options; actor: string }

export function requestId() {
  return Array.from(crypto.getRandomValues(new Uint32Array(4)), n => n.toString(16)).join('-')
}

export function commandText(value: string) {
  return value.replace(/^[\s\p{Cf}\p{Default_Ignorable_Code_Point}\u0085]+/u, '')
}

export const commands = catalog.flatMap(spec => spec.names.map(name => ({ ...spec, usage: t(spec.usage), label: t(spec.label), key: '/' + name })))
export function availability(spec: typeof commands[number], access?: Access) {
  if (spec.role === 'web' || spec.key === '/channel') return 'website'
  if (!spec.feature) return 'local'
  if (!access) return 'checking'
  if (spec.role === 'owner' && !access.owner) return 'website'
  if (spec.role === 'editor' && !access.owner && access.features.includes(spec.feature)) return 'editor'
  if (spec.role === 'manager' && access.role_pending) return 'checking'
  if (spec.role === 'manager' && access.role_error) return 'unknown'
  if (spec.role === 'manager' && !access.manager) return access.features.includes('check') ? 'denied' : 'check'
  return access.features.includes(spec.feature) ? 'ready' : 'grant'
}

export function useCommands(login: string, room: () => ProfileRoom | null, active: () => boolean, watched: () => WatchedRaid | undefined = () => undefined) {
  const access = ref<Access>()
  const lookupError = ref('')
  const unavailable = computed(() => !!lookupError.value)
  const pending = ref<Pending>()
  const raid = ref<Options>()
  const canceledWatch = ref('')
  const goingRaid = ref('')
  const status = ref('')
  const busy = ref(false)
  const target = computed(() => room()?.phase === 'ready' ? room()?.broadcaster : '')
  let disposed = false
  let check = ''
  let action = ''
  let success: (() => void) | undefined
  let request: Operation | undefined
  let dismiss: ReturnType<typeof setTimeout>
  let waiting: ReturnType<typeof setTimeout>
  let timer: ReturnType<typeof setTimeout>
  let refresh: ReturnType<typeof setTimeout>
  let expiredRaid: Options | undefined
  let completedRaid = ''
  let raidExpiry: ReturnType<typeof setTimeout>
  let checkTimeout: ReturnType<typeof setTimeout>
  function restoreRaid(options: Options) {
    if (!options.start || !options.nonce || options.nonce === completedRaid) return
    const remaining = options.start + 90000 - Date.now()
    if (remaining <= 0 || remaining > 95000) return
    expiredRaid = undefined
    raid.value = options
    clearTimeout(raidExpiry)
    raidExpiry = setTimeout(() => {
      expiredRaid = raid.value
      raid.value = undefined
      if (goingRaid.value !== options.nonce) status.value = t('Raid result unknown')
    }, remaining)
  }
  function cancelRaid(watched?: WatchedRaid) {
    if (watched && !raid.value && !busy.value && !pending.value && watched.outcome === 'pending' && watched.endsAt > Date.now()) {
      submit({ text: '/unraid', raid_nonce: 'watch-' + watched.id })
      return
    }
    const current = raid.value
    if (!current || busy.value || pending.value || !current.nonce || !current.start || current.start + 90000 <= Date.now()) return
    submit({ text: '/unraid', raid_nonce: current.nonce })
  }
  function query() {
    clearTimeout(checkTimeout)
    lookupError.value = ''
    clearTimeout(refresh)
    check = ''
    access.value = undefined
    if (disposed || !active() || !target.value || busy.value) return
    check = requestId()
    checkTimeout = setTimeout(() => {
      if (!check) return
      check = ''
      if (access.value?.role_pending) {
        access.value = { ...access.value, role_pending: false, role_error: t('Checking moderation status timed out. Try again.') }
      } else lookupError.value = t('Checking permissions timed out. Try again.')
    }, 24000)
    refresh = setTimeout(query, 60000)
    window.casterLiveChat?.({ action: 'slash', login, broadcaster: target.value, nonce: check, text: '/access' })
  }
  function reset(discard = true) {
    if (discard && (pending.value || action)) window.casterLiveChat?.({ action: 'discard', login })
    clearTimeout(timer)
    clearTimeout(waiting)
    clearTimeout(dismiss)
    busy.value = false
    action = ''
    success = request = pending.value = undefined
    status.value = ''
  }
  function cancel() {
    reset()
    query()
  }
  function submit(op: Operation) {
    if (busy.value || !target.value) return
    clearTimeout(refresh)
    clearTimeout(checkTimeout)
    check = ''
    busy.value = true
    action = requestId()
    request = op
    pending.value = undefined
    status.value = ''
    waiting = setTimeout(() => { status.value = t('Waiting for Twitch…') }, 800)
    timer = setTimeout(() => {
      cancel()
      status.value = t('Result unknown. Verify before retrying')
    }, 25000)
    const kind = op.reply_parent_message_id ? 'reply' : 'slash'
    window.casterLiveChat?.({ action: kind, login, broadcaster: target.value, nonce: action, ...op })
  }
  function runOnLine(text: string, done: () => void, user: string, actor: string, parent?: string) {
    if (busy.value || pending.value || !target.value) return
    success = done
    submit({text, user, actor, reply_parent_message_id: parent})
  }
  function run(text: string, done: () => void, user?: string, pinVersion?: string, editor = false) {
    if (busy.value || pending.value || !target.value) return
    success = done
    if (/^\/warn\s+@?\w+$/i.test(text)) {
      pending.value = { text, actor: access.value?.actor ?? '', options: {kind:'warn'} as Options }
      return
    }
    submit({ text, user, ...(editor ? { editor } : {}), ...(pinVersion ? { pin_version: pinVersion } : {}) })
  }
  function proceed(fields?: Fields, reason?: string) {
    const op = pending.value
    if (!op) return
    submit({ text: reason ? op.text + ' ' + reason : op.text, user: op.user, form: fields ?? op.form })
  }
  function result(event: Event) {
    const data = (event as CustomEvent<{login:string; nonce:string; access?:Access; error?:string}>).detail
    if (data.login !== login || !data.nonce) return
    const next = data.access
    if (data.nonce === check) {
      if (!data.error && next?.role_pending) {
        access.value = next
        return
      }
      clearTimeout(checkTimeout)
      check = ''
      if (!data.error && next?.owner && next.options?.kind === 'raid') restoreRaid(next.options)
      if (!data.error && next?.owner && next.options === null && raid.value) {
        const wasGoing = goingRaid.value === raid.value.nonce
        raid.value = undefined
        clearTimeout(raidExpiry)
        if (!status.value && !wasGoing) status.value = t('Raid result unknown')
      }
      access.value = data.error ? undefined : next
      lookupError.value = data.error || (next ? '' : t('No permission data received. Try again.'))
    } else if (data.nonce === action && request) {
      const op = request
      action = ''
      busy.value = false
      clearTimeout(timer)
      clearTimeout(waiting)
      if (!data.error && next?.options && next.options.kind !== 'raid') {
        status.value = ''
        pending.value = { ...op, actor: next.actor, options: next.options }
        return
      }
      const done = success
      reset(false)
      if (!data.error && next) {
        if (next.options?.kind === 'raid') {
          restoreRaid(next.options)
        }
        if (op.text.trim().toLowerCase() === '/unraid') {
          if (next.code === 'raid_canceled') canceledWatch.value = op.raid_nonce ?? ''
          expiredRaid = raid.value = undefined
          clearTimeout(raidExpiry)
        }
        done?.()
      }
      query()
      status.value = data.error || (next ? (canceledWatch.value.startsWith('watch-') && canceledWatch.value === op.raid_nonce ? '' : next.message) : t('Result unknown. Verify before retrying'))
      if (status.value === t('Done')) {
        dismiss = setTimeout(() => { if (status.value === t('Done')) status.value = '' }, 2500)
      }
    }
  }
  function raidEvent(event: Event) {
    const data = (event as CustomEvent).detail
    const current = raid.value ?? expiredRaid
    if (!current?.start || data.from !== login || data.sourceId !== target.value ||
      data.to !== current.to || data.targetId !== current.id) return
    const elapsed = Date.parse(data.timestamp) - current.start
    if (!(elapsed >= 0 && elapsed <= 120000)) return
    completedRaid = current.nonce ?? ''
    if (request?.text.trim().toLowerCase() === '/unraid') { reset(false); query() }
    expiredRaid = raid.value = undefined
    clearTimeout(raidExpiry)
    status.value = t('Raided {a}', { a: data.to })
  }
  function invalidate() {
    reset()
    access.value = undefined
    lookupError.value = check = ''
    clearTimeout(refresh)
    clearTimeout(checkTimeout)
  }
  function retryAccess() {
    if (!busy.value && !pending.value && !check) query()
  }
  watch([watched, raid], ([update, current]) => {
    if (!update || !current?.start || update.target !== current.id ||
      Math.abs(update.startedAt - current.start) >= 10000) return
    if (update.outcome === 'going') goingRaid.value = current.nonce ?? ''
    if (update.outcome !== 'canceled') return
    completedRaid = current.nonce ?? ''
    expiredRaid = raid.value = undefined
    clearTimeout(raidExpiry)
  })
  watch(target, () => { cancel(); expiredRaid = raid.value = undefined; clearTimeout(raidExpiry) })
  onMounted(() => queueMicrotask(() => { if (!check && !access.value) query() }))
  watch(active, () => { if (!check || !active()) query() })
  window.addEventListener('cw-chat-command', result)
  window.addEventListener('cw-command-raid', raidEvent)
  window.addEventListener('cw-chat-permissions', cancel)
  window.addEventListener('cw-scopes-changed', cancel)
  window.addEventListener('cw-grant-start', invalidate)
  onBeforeUnmount(() => {
    disposed = true
    invalidate()
    clearTimeout(raidExpiry)
    clearTimeout(checkTimeout)
    window.removeEventListener('cw-chat-command', result)
    window.removeEventListener('cw-command-raid', raidEvent)
    window.removeEventListener('cw-chat-permissions', cancel)
    window.removeEventListener('cw-scopes-changed', cancel)
    window.removeEventListener('cw-grant-start', invalidate)
  })
  return { access, unavailable, lookupError, retryAccess, status, run, runOnLine, busy, pending, cancel, proceed, raid, cancelRaid, canceledWatch, goingRaid }
}
