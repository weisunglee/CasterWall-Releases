import { shallowRef, watch, type ShallowRef } from 'vue'

type Role = 'broadcasters' | 'moderators' | 'vips' | 'staff' | 'chatbots' | 'viewers'
type Person = { login:string; name?:string }
export type ChatUserList = Record<Role, Person[]> & { count:number }

type Response = { list: ChatUserList | null; badges?: Record<string, string> | null }
type Profiles = Record<string, {id:string; displayName:string}>
type Update = { nonce:string } & (Response | {profiles:Profiles})
type Request = { response:ShallowRef<Response | undefined>; profiles:ShallowRef<Profiles> }
const requests = new Map<string, Request>()
const knownProfiles = new Map<string, Profiles>()
const cooldown = 3000

export type CommunityMembers = { ids: Record<string, boolean>; protected_logins: string[]; expires_at: number }

export function useCommunityMembers(source: () => CommunityMembers | undefined) {
  const active = shallowRef<CommunityMembers>()
  watch(source, (members, _, cleanup) => {
    const remaining = (members?.expires_at ?? 0) - Date.now()
    active.value = remaining > 0 ? members : undefined
    if (remaining > 0) {
      const timer = window.setTimeout(() => { active.value = undefined }, remaining)
      cleanup(() => window.clearTimeout(timer))
    }
  }, {immediate:true})
  return active
}

export function requestChatUsers(login: string, roomOpened = false): Request {
  const guest = window.casterGuestChatters
  const key = (guest ? 'guest:' : 'live:') + login.toLowerCase()
  const existing = requests.get(key)
  if (existing && !roomOpened) return existing

  const request: Request = { response:shallowRef(), profiles:shallowRef(knownProfiles.get(key) ?? {}) }
  requests.set(key, request)
  const nonce = crypto.randomUUID()
  const unsubscribe = () => window.removeEventListener('cw-chatters', receive)
  const finish = (response: Response) => {
    clearTimeout(timeout)
    request.response.value = response
    if (!response.list) unsubscribe()
    else {
      const {count, ...groups} = response.list
      const profiles = request.profiles.value
      request.profiles.value = Object.fromEntries(Object.values(groups).flatMap(group =>
        group.map(({login}) => login.toLowerCase())
          .filter(login => Object.hasOwn(profiles, login))
          .map(login => [login, profiles[login]])))
    }
    window.setTimeout(() => {
      unsubscribe()
      if (requests.get(key) === request) requests.delete(key)
    }, cooldown)
  }
  function receive(event: Event) {
    const detail = (event as CustomEvent<Update>).detail
    if (detail.nonce !== nonce) return
    if ('profiles' in detail) {
      request.profiles.value = {...request.profiles.value, ...detail.profiles}
      if (requests.get(key) !== request) return
      knownProfiles.delete(key)
      knownProfiles.set(key, request.profiles.value)
      const oldest = knownProfiles.keys().next().value
      if (knownProfiles.size > 64 && oldest) knownProfiles.delete(oldest)
      if (request.response.value) unsubscribe()
    } else if (!request.response.value) finish(detail)
  }
  const timeout = window.setTimeout(() => finish({list:null}), 10000)
  window.addEventListener('cw-chatters', receive)
  try {
    if (guest) guest(nonce)
    else if (window.casterLiveChat) window.casterLiveChat({action:'chatters', login, nonce})
    else finish({list:null})
  } catch {
    if (!request.response.value) finish({list:null})
  }
  return request
}
