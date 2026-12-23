import { shallowRef, type ShallowRef } from 'vue'

export interface Source { id: string; name?: string }
interface Profile { broadcaster_id: string; name: string; avatar: string }
interface Entry { profile: ShallowRef<Profile | undefined>; retryAt: number }
declare global {
  interface Window { casterChatSources?: (ids: string[]) => void }
}

const cache = new Map<string, Entry>()
const pending = new Set<string>()
let timer: number | undefined

function flush() {
  timer = undefined
  const ids = Array.from(pending)
  pending.clear()
  for (let i = 0; i < ids.length; i += 100) window.casterChatSources?.(ids.slice(i, i + 100))
}

export function sourceProfile(id: string) {
  const entry = cache.get(id) ?? { profile: shallowRef<Profile>(), retryAt: 0 }
  cache.delete(id)
  cache.set(id, entry)
  if (cache.size > 2048) cache.delete(cache.keys().next().value!)
  if (window.casterChatSources && entry.retryAt <= Date.now()) {
    entry.retryAt = Date.now() + 60000
    pending.add(id)
    timer ??= window.setTimeout(flush, 60)
  }
  return entry.profile
}

export function missingAvatar(id: string, url: string) {
  const profile = cache.get(id)?.profile
  if (profile?.value?.avatar === url) profile.value = { ...profile.value, avatar: '' }
}

window.addEventListener('cw-chat-sources', event => {
  for (const row of (event as CustomEvent<Profile[]>).detail) {
    const entry = cache.get(row.broadcaster_id)
    if (!entry) continue
    entry.retryAt = Date.now() + 900000
    entry.profile.value = { ...row, avatar: /^https:\/\/static-cdn\.jtvnw\.net\//.test(row.avatar) ? row.avatar : '' }
  }
})
