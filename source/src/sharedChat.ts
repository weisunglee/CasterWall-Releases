import { computed, onBeforeUnmount, onMounted, shallowReactive, watch } from 'vue'

interface Partner { login: string; name: string; avatar: string; live: boolean | null }
interface Session { session: string; partners: Partner[] }
interface Update { sequence: number; login: string; room: { shared_chat?: Session | null } }
export interface WallPartner extends Partner { present: boolean }
export interface Roster { color: string; partners: WallPartner[] }

const colors = ['--accent', '--highlight-border', '--tile-focus', '--text', '--muted']

function sessionColor(index: number) {
  const base = 'var(' + colors[index % colors.length] + ')'
  if (index < colors.length) return base
  const weight = Math.floor(index / colors.length) * 5
  return `color-mix(in srgb, ${base}, var(--surface) ${weight}%)`
}

export function sharedRosters(tabs: () => string[], present: () => string[]) {
  const sessions = shallowReactive(new Map<string, Session>())
  const sequences = new Map<string, number>()
  const palette = new Map<string,number>()
  function forget(login: string) {
    const previous = sessions.get(login)
    if (!previous) return
    sessions.delete(login)
    if (![...sessions.values()].some(entry => entry.session === previous.session)) palette.delete(previous.session)
  }
  const rosters = computed(() => {
    const result = new Map<string,Roster>()
    for (const login of tabs()) {
      const entry = sessions.get(login)
      if (!entry) continue
      const color = sessionColor(palette.get(entry.session)!)
      const partners = entry.partners.map(partner => ({...partner, present:present().includes(partner.login)}))
      result.set(login,{ color, partners })
    }
    return result
  })
  function update({login,sequence,room}: Update) {
    if (!tabs().includes(login) || sequence <= (sequences.get(login) ?? -1)) return
    sequences.set(login, sequence)
    const next = room.shared_chat
    if (!next?.partners.length) return forget(login)
    const current = sessions.get(login)
    if (JSON.stringify(current) === JSON.stringify(next)) return
    if (current?.session !== next.session) forget(login)
    if (!palette.has(next.session)) {
      const used = new Set(palette.values())
      let index = 0
      while (used.has(index)) index++
      palette.set(next.session,index)
    }
    sessions.set(login, next)
  }
  watch(() => tabs().slice(), current => {
    for (const login of sequences.keys()) {
      if (current.includes(login)) continue
      sequences.delete(login)
      forget(login)
    }
  })
  return {rosters,update}
}

export function useSharedChat(tabs: () => string[], present: () => string[]) {
  const { rosters, update } = sharedRosters(tabs, present)
  const receive = (event: Event) => update((event as CustomEvent<Update>).detail)
  onMounted(() => window.addEventListener('cw-live-chat', receive))
  onBeforeUnmount(() => window.removeEventListener('cw-live-chat', receive))
  return rosters
}
