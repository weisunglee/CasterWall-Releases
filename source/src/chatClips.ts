import { shallowRef, type ShallowRef } from 'vue'

interface Clip {
  id: string
  title: string
  broadcaster_name: string
  broadcaster_id: string | null
  thumbnail_url: string
  duration?: number
  view_count?: number
}

interface Entry {
  slug: string
  login: string
  clip: ShallowRef<Clip | undefined>
  expires: number
  due: number
  attempts: number
  viewers: number
  waiting: boolean
}

interface Results {
  queued: string[]
  clips: Clip[]
  missing: string[]
  retry: string[]
}

const cache = new Map<string, Entry>()
const active = new Set<Entry>()
const maxAttempts = 5
let timer: number | undefined
let batchDue: number | undefined

function schedule() {
  window.clearTimeout(timer)
  timer = undefined
  if (!window.casterLiveChat) return
  let due = Infinity
  for (const entry of active) due = Math.min(due, entry.due)
  if (Number.isFinite(due)) timer = window.setTimeout(flush, Math.max(0, due - Date.now()))
}

function retry(entry: Entry, now: number) {
  entry.waiting = false
  entry.due = entry.viewers && entry.attempts < maxAttempts ? now + 500 * 2 ** (entry.attempts - 1) : Infinity
  if (!Number.isFinite(entry.due)) entry.expires = now + 60000
}

function flush() {
  const send = window.casterLiveChat
  if (!send) return
  const now = Date.now()
  if (batchDue !== undefined && batchDue <= now) batchDue = undefined
  const batches = new Map<string, string[]>()
  for (const entry of active) {
    if (entry.due > now) continue
    if (entry.waiting) {
      retry(entry, now)
      continue
    }
    entry.attempts++
    entry.waiting = true
    entry.due = now + 10000
    const ids = batches.get(entry.login) ?? []
    ids.push(entry.slug)
    batches.set(entry.login, ids)
  }
  for (const [login, ids] of batches) {
    for (let index = 0; index < ids.length; index += 50) {
      send({ action: 'clips', login, ids: ids.slice(index, index + 50) })
    }
  }
  schedule()
}

export function clipPreview(actor: string | undefined, slug: string | undefined) {
  if (!actor || !slug) return
  const clip = cache.get(actor + ':' + slug.toLowerCase())?.clip.value
  if (clip) return {title:clip.title, channel:clip.broadcaster_name, ...(clip.broadcaster_id ? {channelId:clip.broadcaster_id} : {}), duration:clip.duration}
}

export function watchClip(actor: string, login: string, slug: string) {
  const key = actor + ':' + slug.toLowerCase()
  let entry = cache.get(key)
  if (!entry) {
    entry = { slug, login, clip: shallowRef<Clip>(), expires: 0, due: Infinity, attempts: 0, viewers: 0, waiting: false }
  }
  cache.delete(key)
  cache.set(key, entry)
  entry.login = login
  entry.viewers++
  active.add(entry)
  if (cache.size > 2048) {
    for (const [key, candidate] of cache) {
      if (candidate.viewers) continue
      cache.delete(key)
      break
    }
  }
  if (entry.expires <= Date.now() && !Number.isFinite(entry.due)) {
    entry.attempts = 0
    const firstInBatch = batchDue === undefined
    batchDue ??= Date.now() + 60
    entry.due = batchDue
    if (firstInBatch || timer === undefined) schedule()
  }
  const watched = entry
  return {
    clip: watched.clip,
    release() {
      watched.viewers--
      if (watched.viewers) return
      active.delete(watched)
      watched.due = Infinity
      watched.waiting = false
      if (!active.size) {
        batchDue = undefined
        schedule()
      }
    },
  }
}

window.addEventListener('cw-chat-clips', event => {
  const { actor, results } = (event as CustomEvent<{ actor: string; results: Results }>).detail
  const now = Date.now()
  function update(id: string, clip?: Clip) {
    const entry = cache.get(actor + ':' + id.toLowerCase())
    if (!entry) return
    entry.expires = now + (clip ? 900000 : 60000)
    entry.due = Infinity
    entry.waiting = false
    entry.clip.value = clip
  }
  for (const id of results.queued) {
    const entry = cache.get(actor + ':' + id.toLowerCase())
    if (entry?.waiting) entry.due = now + 360000
  }
  for (const clip of results.clips) update(clip.id, clip)
  for (const id of results.missing) update(id)
  for (const id of results.retry) {
    const entry = cache.get(actor + ':' + id.toLowerCase())
    if (entry?.waiting) retry(entry, now)
  }
  schedule()
})

window.addEventListener('cw-ready', schedule)
window.addEventListener('cw-chat-logout', () => {
  window.clearTimeout(timer)
  timer = undefined
  batchDue = undefined
  active.clear()
  cache.clear()
})
