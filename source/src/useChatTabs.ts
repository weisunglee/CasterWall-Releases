import { computed, ref, type Ref } from 'vue'

export interface OpenRooms { tabs: string[]; selected: string; detached: string[] }
export interface ChatBridge {
  live: (request: { action: 'open' | 'close'; login: string }) => void
  window: (action: 'dock' | 'popout' | 'retire', login: string) => void
  detachable: () => boolean
  leaving: () => void
  report: (state: { tabs: string[]; selected: string }, selected: string, detached: string[], open: OpenRooms) => void
  restore: () => boolean
}
export type PopoutText = 'unavailable' | 'opening' | 'silent'

export function useChatTabs(guest: Readonly<Ref<boolean>>, bridge: ChatBridge, text: (kind: PopoutText) => string) {
  const tabs = ref<string[]>([])
  const chatLogin = ref('')
  const detachedRooms = ref(new Set<string>())
  const elsewhere = ref(new Set<string>())
  const popoutStatus = ref(new Map<string,string>())
  const popoutError = computed(() => popoutStatus.value.get(chatLogin.value))
  const popoutTimers = ref(new Map<string, ReturnType<typeof setTimeout>>())
  const closedBeforeRestore = new Set<string>()
  const originalRooms = new Map<string,string>()
  const mergedRooms = new Map<string,{index:number; selected:string}>()
  const restoringDetached = new Set<string>()
  let restored = false
  let requested = false

  function addTab(login: string, select: boolean) {
    if (!tabs.value.includes(login)) tabs.value.push(login)
    if (select || !chatLogin.value) chatLogin.value = login
  }
  function removeTab(login: string) {
    const index = tabs.value.indexOf(login)
    if (index < 0) return
    popoutStatus.value.delete(login)
    tabs.value.splice(index, 1)
    if (chatLogin.value === login) chatLogin.value = tabs.value[Math.min(index, tabs.value.length - 1)] ?? ''
  }
  function close(login: string) {
    if (popoutTimers.value.has(login) || detachedRooms.value.has(login)) return
    if (!guest.value && !restored) closedBeforeRestore.add(login)
    if (!tabs.value.includes(login)) return
    if (!guest.value) bridge.live({action: 'close', login})
    originalRooms.delete(login)
    removeTab(login)
  }
  function held(logins: string[]) {
    elsewhere.value = new Set(logins)
    for (const login of logins) {
      clearTimeout(popoutTimers.value.get(login))
      popoutTimers.value.delete(login)
      restoringDetached.delete(login)
      detachedRooms.value.delete(login)
      originalRooms.delete(login)
      removeTab(login)
    }
  }
  function original(login: string) { return originalRooms.get(login) ?? login }
  function follow(from: string, to: string) {
    const index = tabs.value.indexOf(from)
    const detached = detachedRooms.value.delete(from) || popoutTimers.value.has(from)
    if (!detached && index < 0) return
    const source = original(from)
    originalRooms.delete(from)
    const selected = chatLogin.value === from
    const existing = detachedRooms.value.has(to) || tabs.value.includes(to) || elsewhere.value.has(to)
    clearTimeout(popoutTimers.value.get(from))
    popoutTimers.value.delete(from)
    restoringDetached.delete(from)
    if (detached) bridge.window('retire', from)
    else bridge.live({action:'close',login:from})
    if (existing) {
      removeTab(from)
      if (selected && tabs.value.includes(to)) chatLogin.value = to
      mergedRooms.set(source, {index, selected:selected ? chatLogin.value : ''})
      return
    }
    originalRooms.set(to, source)
    if (detached) {
      removeTab(from)
      detachedRooms.value.add(to)
      restoringDetached.add(to)
      bridge.window('popout', to)
    } else {
      tabs.value[index] = to
      if (selected) chatLogin.value = to
      else bridge.live({action:'open',login:to})
    }
  }
  function open(logins: string[], keepSelection: boolean, last: boolean) {
    const rooms = new Set([...tabs.value, ...detachedRooms.value, ...elsewhere.value])
    const added: string[] = []
    let selected: string | undefined
    let full = false
    for (const login of new Set(logins)) {
      if (!login || detachedRooms.value.has(login) || popoutTimers.value.has(login) || elsewhere.value.has(login)) continue
      const existing = rooms.has(login)
      if (!existing && rooms.size >= 64) {
        full = true
        continue
      }
      rooms.add(login)
      mergedRooms.delete(login)
      if (!keepSelection && (!selected || last)) selected = login
      if (!existing) added.push(login)
    }
    tabs.value.push(...added)
    chatLogin.value = selected ?? (chatLogin.value || added[0] || '')
    if (!guest.value) {
      for (const login of added) {
        if (login !== chatLogin.value) bridge.live({action:'open',login})
      }
    }
    return {selected, full}
  }
  function dock(login: string) {
    const rooms = new Set([...tabs.value, ...detachedRooms.value, ...elsewhere.value])
    if (!rooms.has(login) && rooms.size >= 64) return false
    mergedRooms.delete(login)
    restoringDetached.delete(login)
    elsewhere.value.delete(login)
    const wasDetached = detachedRooms.value.delete(login)
    if (!guest.value || wasDetached) bridge.window('dock', login)
    return true
  }
  function show(login: string) {
    addTab(login, true)
  }
  function request() {
    if (requested) return
    requested = bridge.restore()
  }
  function clear() {
    restored = false
    closedBeforeRestore.clear()
    originalRooms.clear()
    mergedRooms.clear()
    restoringDetached.clear()
    detachedRooms.value.clear()
    tabs.value = []
    chatLogin.value = ''
    popoutTimers.value.forEach(clearTimeout)
    popoutTimers.value.clear()
    popoutStatus.value.clear()
  }
  function restore(state: OpenRooms) {
    if (guest.value || restored) return
    restored = true
    for (const login of state.detached) {
      restoringDetached.add(login)
      detachedRooms.value.add(login)
    }
    const current = new Set(tabs.value)
    const saved = state.tabs.filter(login => current.has(login) || !closedBeforeRestore.has(login))
    closedBeforeRestore.clear()
    const docked = [...new Set([...saved, ...current])].filter(login => !detachedRooms.value.has(login))
    tabs.value = docked.slice(0, 64 - detachedRooms.value.size)
    if (!tabs.value.includes(chatLogin.value)) chatLogin.value = tabs.value.includes(state.selected) ? state.selected : tabs.value[0] ?? ''
    for (const login of docked.slice(tabs.value.length)) bridge.live({action:'close',login})
    for (const login of tabs.value) {
      if (login !== chatLogin.value && !current.has(login)) bridge.live({action:'open', login})
    }
  }
  function report() {
    if (guest.value || !restored) return
    const current = new Set([...tabs.value, ...detachedRooms.value])
    const persisted = (login:string) => current.has(original(login)) ? login : original(login)
    const docked = tabs.value.map(persisted)
    const detached = [...detachedRooms.value].map(persisted)
    let selected = persisted(chatLogin.value)
    for (const [login, room] of mergedRooms) {
      if (docked.includes(login) || detached.includes(login) || docked.length + detached.length >= 64) continue
      if (room.index < 0) detached.push(login)
      else {
        docked.splice(room.index,0,login)
        if (!selected || room.selected === chatLogin.value) selected = login
      }
    }
    bridge.report({tabs:docked, selected},chatLogin.value,detached,{tabs:tabs.value, selected:chatLogin.value, detached:[...detachedRooms.value]})
  }
  function result({login, error, external}: {login: string; error?: string | null; external?: boolean}) {
    if (!tabs.value.includes(login) && !detachedRooms.value.has(login) && !restoringDetached.has(login)) return
    if (restoringDetached.delete(login) && error) {
      detachedRooms.value.delete(login)
      addTab(login, false)
    }
    clearTimeout(popoutTimers.value.get(login))
    popoutTimers.value.delete(login)
    if (error) {
      popoutStatus.value.set(login,error)
      return
    }
    popoutStatus.value.delete(login)
    if (external) {
      detachedRooms.value.add(login)
      removeTab(login)
    } else {
      detachedRooms.value.delete(login)
      addTab(login, false)
    }
  }
  function popOut() {
    const login = chatLogin.value
    if (!bridge.detachable() || !login) {
      popoutStatus.value.set(login,text('unavailable'))
      return
    }
    if (popoutTimers.value.has(login)) return
    popoutStatus.value.set(login,text('opening'))
    popoutTimers.value.set(login, setTimeout(() => {
      popoutTimers.value.delete(login)
      popoutStatus.value.set(login,text('silent'))
    }, 10000))
    bridge.leaving()
    bridge.window('popout', login)
  }
  return { tabs, chatLogin, detachedRooms, elsewhere, popoutTimers, popoutError, restored: () => restored,
    close, held, follow, open, dock, show, request, clear, restore, report, result, popOut }
}
