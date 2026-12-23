import { computed, ref, shallowRef, watch, type ComputedRef } from 'vue'
import type { Channel } from './channels'
import type { Member } from './channelGroups'
import { guestRow } from './useGuest'
import { parseChannel } from './wall'

export type SearchRow = Member & Partial<Channel> & {is_live?:boolean; twitchId?:string}
type Owner = string | null
interface Reply { owner:Owner; nonce:string; rows:SearchRow[] | null }
declare global {
  interface Window { casterChannelSearch?: (owner:Owner, nonce:string, term:string) => void }
}

function searchResults(term:string, local:SearchRow[], remote:SearchRow[], guest:boolean) {
  const needle = term.toLowerCase()
  const ids = new Set<string>()
  const logins = new Set<string>()
  const rows:SearchRow[] = []
  function add(row:SearchRow) {
    const id = guest ? row.twitchId : row.broadcaster_id
    const login = row.login.toLowerCase()
    if (logins.has(login) || (id && ids.has(id))) return
    if (id && /^[1-9][0-9]{0,31}$/.test(id)) ids.add(id)
    logins.add(login)
    rows.push(row)
  }
  for (const row of local) {
    if (row.name.toLowerCase().includes(needle) || row.login.toLowerCase().includes(needle)) {
      add(row)
    }
  }
  for (const row of remote) add(row)
  return rows
}

export function useChannelSearch(owner:ComputedRef<Owner>, local:ComputedRef<SearchRow[]>, ready:ComputedRef<boolean>) {
  const query = ref('')
  const composing = ref(false)
  const term = computed(() => query.value.trim())
  const pending = computed(() => ready.value && !composing.value ? term.value : '')
  const remote = shallowRef<SearchRow[]>([])
  const matches = computed(() => term.value ? searchResults(term.value,local.value,remote.value,owner.value === null) : [])
  const status = ref<'loading' | 'empty' | 'failed' | 'ready'>('loading')
  const attempt = ref(0)
  const exact = computed(() => /^[a-z0-9_]{1,25}$/i.test(term.value) ? parseChannel('https://www.twitch.tv/' + term.value) : '')

  watch([pending,owner,attempt], ([text,account],_,cleanup) => {
    remote.value = []
    status.value = 'loading'
    if (!text) return
    const nonce = crypto.randomUUID()
    let timeout:number | undefined
    function finish(rows:SearchRow[] | null) {
      window.removeEventListener('cw-channel-search',receive)
      clearTimeout(timeout)
      remote.value = rows && account === null ? rows.map(guestRow) : rows ?? []
      status.value = !rows ? 'failed' : rows.length ? 'ready' : 'empty'
    }
    function receive(event:Event) {
      const reply = (event as CustomEvent<Reply>).detail
      if (reply.nonce === nonce && reply.owner === account) finish(reply.rows)
    }
    const timer = window.setTimeout(() => {
      if (!window.casterChannelSearch) return finish(null)
      window.addEventListener('cw-channel-search',receive)
      timeout = window.setTimeout(() => finish(null),10000)
      try { window.casterChannelSearch(account,nonce,text) }
      catch { finish(null) }
    },350)
    cleanup(() => {
      clearTimeout(timer)
      clearTimeout(timeout)
      window.removeEventListener('cw-channel-search',receive)
    })
  })
  return {query,composing,term,matches,status,exact,retry:() => attempt.value++}
}
