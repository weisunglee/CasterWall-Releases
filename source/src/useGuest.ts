import { t } from './i18n'
import { computed, ref, shallowRef, watch, type ComputedRef } from 'vue'
import type { Channel } from './channels'
import type { Member } from './channelGroups'
import type { SearchRow } from './useChannelSearch'

type PublicRow = Channel & {is_live:boolean}
type Request = {action:'recent'|'popular'|'close'} | {action:'profiles'|'save';logins:string[]} | {action:'chat';login:string}
declare global {
  interface Window { casterGuest?: (nonce:string,request:Request) => void }
}

export function guestRow<T extends Member>(row:T) {
  return {...row,twitchId:row.broadcaster_id,broadcaster_id:row.login}
}

function useRequests(guest:ComputedRef<boolean>) {
  const pending = new Map<string, {nonce:string; timer:number; finish:(value:unknown)=>void}>()
  function request<T>(message:Request,callback:(data:T|null)=>void) {
    const key = message.action
    const nonce = crypto.randomUUID()
    function finish(data:unknown) {
      clearTimeout(pending.get(key)?.timer)
      pending.delete(key)
      callback(data as T|null)
    }
    clearTimeout(pending.get(key)?.timer)
    pending.set(key,{nonce,finish,timer:window.setTimeout(()=>finish(null),key === 'profiles' ? 42000 : 10000)})
    if (!window.casterGuest) return finish(null)
    try { window.casterGuest(nonce,message) } catch { finish(null) }
  }
  function receive(event:Event) {
    const {nonce,data} = (event as CustomEvent).detail
    for (const entry of pending.values()) if (entry.nonce === nonce) return entry.finish(data)
  }
  watch(guest,(active,_,cleanup)=>{
    if (!active) return
    window.addEventListener('cw-guest',receive)
    cleanup(()=>{
      window.removeEventListener('cw-guest',receive)
      pending.forEach(entry=>clearTimeout(entry.timer))
      pending.clear()
    })
  },{flush:'sync'})
  return {request,pending}
}

function useProfiles(guest:ComputedRef<boolean>,logins:ComputedRef<string[]>,{request,pending}:ReturnType<typeof useRequests>) {
  const profiles = shallowRef<PublicRow[]>([])
  function refreshProfiles() {
    if (!guest.value || !logins.value.length) return
    request<PublicRow[]>({action:'profiles',logins:logins.value},rows=>{
      profiles.value = rows?.map(guestRow) ?? []
    })
  }
  watch(()=>logins.value.join(','),(_,__,cleanup)=>{
    profiles.value = profiles.value.filter(row=>logins.value.includes(row.login))
    const previous = pending.get('profiles')
    clearTimeout(previous?.timer)
    pending.delete('profiles')
    const timer = window.setTimeout(refreshProfiles,250)
    cleanup(()=>clearTimeout(timer))
  })
  watch(guest,(active,_,cleanup)=>{
    if (!active) return
    const timer = window.setInterval(refreshProfiles,60000)
    cleanup(()=>{
      clearInterval(timer)
      profiles.value = []
    })
  },{flush:'sync'})
  return profiles
}

export function useGuestViewers(guest:ComputedRef<boolean>,visible:ComputedRef<string[]>) {
  const logins = computed(()=>guest.value ? [...new Set(visible.value)].filter(Boolean).slice(0,500) : [])
  const profiles = useProfiles(guest,logins,useRequests(guest))
  return computed(()=>new Map(profiles.value.map(row=>[row.login,row])))
}

export function useGuest(guest:ComputedRef<boolean>,members:ComputedRef<Member[]>,visible:ComputedRef<string[]>,notify:(message:string)=>void) {
  const popular = shallowRef<PublicRow[]>([])
  const recent = shallowRef<string[]>([])
  const loaded = ref(false)
  const state = ref<'loading'|'ready'|'failed'>('loading')
  const requests = useRequests(guest)
  const {request} = requests
  const logins = computed(()=>guest.value ? [...new Set([...visible.value,...recent.value,...members.value.map(m=>m.login)])].slice(0,500) : [])
  const profiles = useProfiles(guest,logins,requests)
  const known = computed(() => {
    const current = new Set(logins.value)
    const rows = new Map(popular.value.map(row=>[row.login,row]))
    for (const row of profiles.value) {
      if (current.has(row.login) && !rows.has(row.login)) rows.set(row.login,row)
    }
    return rows
  })
  const recentRows = computed<SearchRow[]>(()=>recent.value.map(login=>known.value.get(login) ?? {login,name:login,broadcaster_id:login}))
  function refresh() {
    if (!guest.value) return
    if (!popular.value.length) state.value = 'loading'
    request<PublicRow[]>({action:'popular'},rows=>{
      popular.value = rows?.map(guestRow) ?? []
      state.value = rows ? 'ready' : 'failed'
    })
  }
  let queued = false
  function save() {
    request<boolean>({action:'save',logins:recent.value},ok=>{
      if (!ok) notify(t('Could not save guest recents.'))
    })
  }
  function remember(login:string) {
    if (!guest.value || !login || recent.value[0] === login) return
    recent.value = [login,...recent.value.filter(v=>v!==login)].slice(0,20)
    if (loaded.value && !queued) {
      queued = true
      queueMicrotask(()=>{
        queued = false
        if (guest.value && loaded.value) save()
      })
    }
  }
  watch(guest,(active,_,cleanup)=>{
    if (!active) return
    request<string[]>({action:'recent'},rows=>{
      loaded.value = true
      if (!rows) return notify(t('Could not read guest recents.'))
      const changed = recent.value.length > 0
      recent.value = [...new Set([...recent.value,...rows])].slice(0,20)
      if (changed) save()
    })
    refresh()
    const timer = window.setInterval(refresh,60000)
    cleanup(()=>{
      clearInterval(timer)
      popular.value = []
      recent.value = []
      loaded.value = false
      state.value = 'loading'
    })
  },{flush:'sync'})
  return {popular,known,recentRows,loaded,state,remember,refresh}
}
